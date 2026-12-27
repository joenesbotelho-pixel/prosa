//! Estado e regras. Toda operação confere no banco se o usuário tem acesso.
use crate::media::Media;
use crate::Res;
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension, Row, ToSql};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Notify};

const MAX_ROOM: usize = 25;
/// O texto chega cifrado, com uma chave selada para cada pessoa do canal.
const MAX_ENVELOPE: usize = 200_000;
const DENIED: &str = "Você não tem acesso a isso.";

pub struct Tx {
    pub tx: mpsc::Sender<String>,
    pub kill: Arc<Notify>,
}

struct Peer {
    conn: u64,
    user: i64,
    flags: [bool; 4],
}
const FLAGS: [&str; 4] = ["muted", "deaf", "cam", "screen"];

struct Channel {
    id: i64,
    kind: String,
    server: Option<i64>,
    a: i64,
    b: i64,
}

pub struct Core {
    db: Connection,
    conns: HashMap<u64, (i64, Tx)>,
    rooms: BTreeMap<i64, Vec<Peer>>,
    next_conn: u64,
    pub media: Arc<Mutex<Media>>,
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn digest(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|x| format!("{x:02x}")).collect()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn db_err(e: rusqlite::Error) -> String {
    eprintln!("banco: {e}");
    "Erro interno no servidor.".into()
}

fn int(v: &Value, k: &str) -> Result<i64, String> {
    v[k].as_i64().ok_or_else(|| "Pedido inválido.".to_string())
}

fn label(v: &Value, k: &str) -> Result<String, String> {
    let s = v[k].as_str().unwrap_or("").trim();
    if s.is_empty() || s.chars().count() > 40 || s.chars().any(char::is_control) {
        return Err("Use um nome de 1 a 40 caracteres.".into());
    }
    Ok(s.to_string())
}

impl Core {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
            CREATE TABLE IF NOT EXISTS users(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, key TEXT NOT NULL UNIQUE, pass TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS sessions(token TEXT PRIMARY KEY, user INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, created INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS friends(a INTEGER NOT NULL REFERENCES users(id), b INTEGER NOT NULL REFERENCES users(id), ok INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(a,b));
            CREATE TABLE IF NOT EXISTS servers(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, owner INTEGER NOT NULL REFERENCES users(id), invite TEXT NOT NULL UNIQUE);
            CREATE TABLE IF NOT EXISTS members(server INTEGER NOT NULL REFERENCES servers(id) ON DELETE CASCADE, user INTEGER NOT NULL REFERENCES users(id), PRIMARY KEY(server,user));
            CREATE INDEX IF NOT EXISTS members_user ON members(user);
            CREATE TABLE IF NOT EXISTS channels(id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, name TEXT NOT NULL DEFAULT '', server INTEGER REFERENCES servers(id) ON DELETE CASCADE, a INTEGER, b INTEGER, UNIQUE(a,b));
            CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY AUTOINCREMENT, channel INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE, user INTEGER NOT NULL REFERENCES users(id), text TEXT NOT NULL, ts INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS messages_channel ON messages(channel,id);
            CREATE TABLE IF NOT EXISTS cleared(channel INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE, user INTEGER NOT NULL REFERENCES users(id), upto INTEGER NOT NULL, closed INTEGER NOT NULL DEFAULT 1, PRIMARY KEY(channel,user));",
        )?;
        // Bancos de antes da cifra de ponta a ponta não têm a coluna; nos outros, isto falha à toa.
        let _ = db.execute("ALTER TABLE users ADD COLUMN card TEXT", []);
        Ok(Core { db, conns: HashMap::new(), rooms: BTreeMap::new(), next_conn: 1, media: Default::default() })
    }

    // ---- contas ----

    /// Cria a conta com esse nome, ou devolve a que já existe se ninguém tem sessão nela.
    pub fn claim_user(&self, name: &str) -> Result<i64, String> {
        if let Some(user) = self.user_named(name) {
            let taken: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM sessions WHERE user=?)", [user], |r| r.get(0)).map_err(db_err)?;
            return if taken { Err("Esse nome já está em uso nesta rede. Escolha outro.".into()) } else { Ok(user) };
        }
        // A coluna pass ficou das versões com senha.
        self.exec("INSERT INTO users(name,key,pass) VALUES(?,?,'')", params![name, name.to_lowercase()])?;
        Ok(self.db.last_insert_rowid())
    }

    /// Guarda o cartão público de quem entrou e avisa quem o conhece, se mudou.
    pub fn set_card(&self, user: i64, card: &str) -> Result<(), String> {
        if self.exec("UPDATE users SET card=?1 WHERE id=?2 AND card IS NOT ?1", params![card, user])? > 0 {
            self.sync(&self.related(user));
        }
        Ok(())
    }

    fn user_named(&self, name: &str) -> Option<i64> {
        self.db.query_row("SELECT id FROM users WHERE key=?", [name.to_lowercase()], |r| r.get(0)).ok()
    }

    pub fn new_session(&self, user: i64) -> Result<String, String> {
        let token = random_hex(32);
        self.exec("INSERT INTO sessions VALUES(?,?,?)", params![digest(&token), user, now()])?;
        Ok(token)
    }

    pub fn session_user(&self, token: &str) -> Option<i64> {
        self.db.query_row("SELECT user FROM sessions WHERE token=?", [digest(token)], |r| r.get(0)).ok()
    }

    // ---- utilidades de banco ----

    fn exec(&self, sql: &str, p: &[&dyn ToSql]) -> Result<usize, String> {
        self.db.execute(sql, p).map_err(db_err)
    }

    fn list<T>(&self, sql: &str, p: &[&dyn ToSql], f: impl FnMut(&Row) -> rusqlite::Result<T>) -> Vec<T> {
        let run = || -> rusqlite::Result<Vec<T>> { self.db.prepare_cached(sql)?.query_map(p, f)?.collect() };
        run().unwrap_or_else(|e| {
            eprintln!("banco: {e}");
            vec![]
        })
    }

    fn exists(&self, sql: &str, p: &[&dyn ToSql]) -> bool {
        self.db.query_row(sql, p, |_| Ok(())).is_ok()
    }

    fn friends(&self, a: i64, b: i64) -> bool {
        self.exists("SELECT 1 FROM friends WHERE ok=1 AND ((a=?1 AND b=?2) OR (a=?2 AND b=?1))", params![a, b])
    }

    fn members(&self, server: i64) -> Vec<i64> {
        self.list("SELECT user FROM members WHERE server=?", params![server], |r| r.get(0))
    }

    fn audience(&self, c: &Channel) -> Vec<i64> {
        match c.server {
            Some(s) => self.members(s),
            None => vec![c.a, c.b],
        }
    }

    /// Canal, se o usuário puder ler.
    fn channel(&self, user: i64, id: i64) -> Result<Channel, String> {
        let c = self
            .db
            .query_row("SELECT id,kind,server,a,b FROM channels WHERE id=?", [id], |r| {
                Ok(Channel {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    server: r.get(2)?,
                    a: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    b: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                })
            })
            .optional()
            .map_err(db_err)?
            .ok_or(DENIED)?;
        let ok = match c.server {
            Some(s) => self.exists("SELECT 1 FROM members WHERE server=? AND user=?", params![s, user]),
            None => user == c.a || user == c.b,
        };
        if ok { Ok(c) } else { Err(DENIED.into()) }
    }

    /// Como `channel`, mas conversa direta exige amizade ainda ativa.
    fn writable(&self, user: i64, id: i64) -> Result<Channel, String> {
        let c = self.channel(user, id)?;
        if c.server.is_none() && !self.friends(c.a, c.b) {
            return Err("Vocês não são mais amigos.".into());
        }
        Ok(c)
    }

    fn require_owner(&self, user: i64, server: i64) -> Result<(), String> {
        if self.exists("SELECT 1 FROM servers WHERE id=? AND owner=?", params![server, user]) {
            Ok(())
        } else {
            Err("Só quem criou o servidor pode fazer isso.".into())
        }
    }

    // ---- conexões e eventos ----

    pub fn connect(&mut self, user: i64, tx: Tx) -> u64 {
        let was_online = self.online(user);
        let conn = self.next_conn;
        self.next_conn += 1;
        self.conns.insert(conn, (user, tx));
        if !was_online {
            self.presence(user, true);
        }
        conn
    }

    pub fn disconnect(&mut self, conn: u64) {
        self.leave_room(conn);
        if let Some((user, _)) = self.conns.remove(&conn) {
            if !self.online(user) {
                self.presence(user, false);
            }
        }
    }

    fn online(&self, user: i64) -> bool {
        self.conns.values().any(|(u, _)| *u == user)
    }

    /// Amigos (ou quase) e colegas de servidor.
    fn related(&self, user: i64) -> Vec<i64> {
        self.list(
            "SELECT b FROM friends WHERE a=?1 UNION SELECT a FROM friends WHERE b=?1
             UNION SELECT o.user FROM members m JOIN members o ON o.server=m.server WHERE m.user=?1",
            params![user],
            |r| r.get(0),
        )
    }

    fn presence(&self, user: i64, on: bool) {
        self.emit(&self.related(user), json!({ "ev": "presence", "user": user, "on": on }));
    }

    fn push(&self, conn: u64, text: String) {
        if let Some((_, t)) = self.conns.get(&conn) {
            // Cliente que não acompanha é derrubado; ao reconectar recebe o estado inteiro.
            if t.tx.try_send(text).is_err() {
                t.kill.notify_one();
            }
        }
    }

    fn emit(&self, users: &[i64], ev: Value) {
        let (set, text) = (users.iter().collect::<HashSet<_>>(), ev.to_string());
        for (conn, (u, _)) in &self.conns {
            if set.contains(u) {
                self.push(*conn, text.clone());
            }
        }
    }

    fn sync(&self, users: &[i64]) {
        for u in users.iter().collect::<HashSet<_>>() {
            if self.online(*u) {
                self.emit(&[*u], json!({ "ev": "sync", "state": self.snapshot(*u) }));
            }
        }
    }

    pub fn snapshot(&self, user: i64) -> Value {
        let person = |r: &Row| -> rusqlite::Result<Value> {
            let id: i64 = r.get(0)?;
            Ok(json!({ "id": id, "name": r.get::<_, String>(1)?, "on": self.online(id), "card": r.get::<_, Option<String>>("card")? }))
        };
        let friends = self.list(
            "SELECT u.id,u.name,f.ok,f.a,u.card FROM friends f JOIN users u ON u.id=CASE WHEN f.a=?1 THEN f.b ELSE f.a END
             WHERE f.a=?1 OR f.b=?1 ORDER BY u.key",
            params![user],
            |r| {
                let mut p = person(r)?;
                let status = match (r.get::<_, bool>(2)?, r.get::<_, i64>(3)? == user) {
                    (true, _) => "friend",
                    (_, true) => "sent",
                    _ => "received",
                };
                p["status"] = json!(status);
                Ok(p)
            },
        );
        let servers: Vec<Value> = self
            .list(
                "SELECT s.id,s.name,s.owner,s.invite FROM servers s JOIN members m ON m.server=s.id WHERE m.user=? ORDER BY s.id",
                params![user],
                |r| Ok((r.get::<_, i64>(0)?, json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "owner": r.get::<_, i64>(2)?, "invite": r.get::<_, String>(3)? }))),
            )
            .into_iter()
            .map(|(id, mut s)| {
                s["channels"] = json!(self.list("SELECT id,name,kind FROM channels WHERE server=? ORDER BY id", params![id], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)? }))
                }));
                s["members"] = json!(self.list("SELECT u.id,u.name,u.card FROM members m JOIN users u ON u.id=m.user WHERE m.server=? ORDER BY u.key", params![id], person));
                s
            })
            .collect();
        let dms = self.list(
            "SELECT u.id,u.name,c.id,u.card FROM channels c JOIN users u ON u.id=CASE WHEN c.a=?1 THEN c.b ELSE c.a END
             WHERE c.kind='dm' AND (c.a=?1 OR c.b=?1)
             AND NOT EXISTS(SELECT 1 FROM cleared x WHERE x.channel=c.id AND x.user=?1 AND x.closed=1) ORDER BY u.key",
            params![user],
            |r| Ok(json!({ "id": r.get::<_, i64>(2)?, "user": person(r)? })),
        );
        let voice: serde_json::Map<String, Value> = self
            .rooms
            .keys()
            .filter(|c| self.channel(user, **c).is_ok())
            .map(|c| (c.to_string(), self.peers(*c)))
            .collect();
        let name: String = self.db.query_row("SELECT name FROM users WHERE id=?", [user], |r| r.get(0)).unwrap_or_default();
        json!({ "me": { "id": user, "name": name }, "friends": friends, "servers": servers, "dms": dms, "voice": voice })
    }

    // ---- chamadas ----

    fn peers(&self, channel: i64) -> Value {
        let list = self.rooms.get(&channel).map(Vec::as_slice).unwrap_or(&[]);
        json!(list
            .iter()
            .map(|p| {
                let name: String = self.db.query_row("SELECT name FROM users WHERE id=?", [p.user], |r| r.get(0)).unwrap_or_default();
                let mut v = json!({ "conn": p.conn, "user": p.user, "name": name });
                for (k, f) in FLAGS.iter().zip(p.flags) {
                    v[*k] = json!(f);
                }
                v
            })
            .collect::<Vec<_>>())
    }

    fn room_of(&self, conn: u64) -> Option<i64> {
        self.rooms.iter().find(|(_, ps)| ps.iter().any(|p| p.conn == conn)).map(|(c, _)| *c)
    }

    fn announce(&self, channel: i64, extra: &[i64]) {
        let c = self.db.query_row("SELECT server,a,b FROM channels WHERE id=?", [channel], |r| {
            Ok(Channel { id: channel, kind: String::new(), server: r.get(0)?, a: r.get::<_, Option<i64>>(1)?.unwrap_or(0), b: r.get::<_, Option<i64>>(2)?.unwrap_or(0) })
        });
        let mut who = c.map(|c| self.audience(&c)).unwrap_or_default();
        who.extend(extra);
        self.emit(&who, json!({ "ev": "voice", "channel": channel, "peers": self.peers(channel) }));
    }

    fn leave_room(&mut self, conn: u64) {
        let Some(ch) = self.room_of(conn) else { return };
        self.media.lock().unwrap_or_else(|e| e.into_inner()).leave(conn);
        let list = self.rooms.get_mut(&ch).expect("sala existe");
        let gone: Vec<i64> = list.iter().filter(|p| p.conn == conn).map(|p| p.user).collect();
        list.retain(|p| p.conn != conn);
        if list.is_empty() {
            self.rooms.remove(&ch);
        }
        self.announce(ch, &gone);
    }

    /// Tira das chamadas quem perdeu o acesso (expulso, canal apagado, amizade desfeita).
    fn recheck_rooms(&mut self) {
        let out: Vec<u64> = self
            .rooms
            .iter()
            .flat_map(|(c, ps)| ps.iter().filter(|p| self.writable(p.user, *c).is_err()).map(|p| p.conn))
            .collect();
        for conn in out {
            self.push(conn, json!({ "ev": "voice_out", "why": "Você saiu da chamada porque perdeu o acesso a ela." }).to_string());
            self.leave_room(conn);
        }
    }

    /// Uma conversa excluída volta à lista, sem as mensagens antigas, quando há algo novo nela.
    fn reopen(&self, c: &Channel) -> Result<(), String> {
        if self.exec("UPDATE cleared SET closed=0 WHERE channel=? AND closed=1", params![c.id])? > 0 {
            self.sync(&self.audience(c));
        }
        Ok(())
    }

    // ---- operações ----

    pub fn op(&mut self, conn: u64, user: i64, op: &str, v: &Value) -> Res {
        match op {
            "logout" => {
                self.exec("DELETE FROM sessions WHERE token=? AND user=?", params![digest(v["token"].as_str().unwrap_or("")), user])?;
            }

            // amigos
            "friend_add" => {
                let other = self.user_named(v["name"].as_str().unwrap_or("").trim()).ok_or("Ninguém com esse nome por aqui.")?;
                if other == user {
                    return Err("Esse é você.".into());
                }
                // Se o outro já tinha pedido, adicionar de volta aceita.
                if self.exec("UPDATE friends SET ok=1 WHERE a=? AND b=?", params![other, user])? == 0 {
                    self.exec("INSERT OR IGNORE INTO friends(a,b) VALUES(?,?)", params![user, other])?;
                }
                self.sync(&[user, other]);
            }
            "friend_accept" => {
                let other = int(v, "user")?;
                if self.exec("UPDATE friends SET ok=1 WHERE a=? AND b=?", params![other, user])? == 0 {
                    return Err("Esse pedido não existe mais.".into());
                }
                self.sync(&[user, other]);
            }
            "friend_remove" => {
                let other = int(v, "user")?;
                self.exec("DELETE FROM friends WHERE (a=?1 AND b=?2) OR (a=?2 AND b=?1)", params![user, other])?;
                self.recheck_rooms();
                self.sync(&[user, other]);
            }
            "dm_open" => {
                let other = int(v, "user")?;
                if !self.friends(user, other) {
                    return Err("Adicione essa pessoa como amiga primeiro.".into());
                }
                let (a, b) = (user.min(other), user.max(other));
                if self.exec("INSERT OR IGNORE INTO channels(kind,a,b) VALUES('dm',?,?)", params![a, b])? > 0 {
                    self.sync(&[user, other]);
                }
                let id: i64 = self.db.query_row("SELECT id FROM channels WHERE a=? AND b=?", [a, b], |r| r.get(0)).map_err(db_err)?;
                if self.exec("UPDATE cleared SET closed=0 WHERE channel=? AND user=? AND closed=1", params![id, user])? > 0 {
                    self.sync(&[user]);
                }
                return Ok(json!(id));
            }
            // Some só para quem pediu; quando os dois excluem, as mensagens são apagadas de vez.
            "dm_delete" => {
                let c = self.channel(user, int(v, "channel")?)?;
                if c.server.is_some() {
                    return Err(DENIED.into());
                }
                if self.rooms.get(&c.id).is_some_and(|r| r.iter().any(|p| p.user == user)) {
                    return Err("Saia da chamada antes de excluir a conversa.".into());
                }
                self.exec(
                    "INSERT INTO cleared(channel,user,upto) VALUES(?1,?2,(SELECT COALESCE(MAX(id),0) FROM messages WHERE channel=?1))
                     ON CONFLICT(channel,user) DO UPDATE SET upto=MAX(upto,excluded.upto),closed=1",
                    params![c.id, user],
                )?;
                self.exec(
                    "DELETE FROM messages WHERE channel=?1 AND id<=(SELECT MIN(upto) FROM cleared WHERE channel=?1) AND (SELECT COUNT(*) FROM cleared WHERE channel=?1)=2",
                    params![c.id],
                )?;
                self.sync(&[user]);
            }

            // servidores
            "server_create" => {
                let name = label(v, "name")?;
                let t = self.db.unchecked_transaction().map_err(db_err)?;
                self.exec("INSERT INTO servers(name,owner,invite) VALUES(?,?,?)", params![name, user, random_hex(8)])?;
                let id = self.db.last_insert_rowid();
                self.exec("INSERT INTO members VALUES(?,?)", params![id, user])?;
                self.exec("INSERT INTO channels(kind,name,server) VALUES('text','geral',?1),('voice','Sala de voz',?1)", params![id])?;
                t.commit().map_err(db_err)?;
                self.sync(&[user]);
                return Ok(json!(id));
            }
            "server_join" => {
                let id: i64 = self
                    .db
                    .query_row("SELECT id FROM servers WHERE invite=?", [v["invite"].as_str().unwrap_or("").trim()], |r| r.get(0))
                    .map_err(|_| "Convite inválido ou trocado.")?;
                self.exec("INSERT OR IGNORE INTO members VALUES(?,?)", params![id, user])?;
                self.sync(&self.members(id));
                return Ok(json!(id));
            }
            "server_leave" => {
                let id = int(v, "server")?;
                if self.require_owner(user, id).is_ok() {
                    return Err("Você criou este servidor. Para sair, apague-o.".into());
                }
                self.exec("DELETE FROM members WHERE server=? AND user=?", params![id, user])?;
                self.recheck_rooms();
                self.sync(&[self.members(id), vec![user]].concat());
            }
            "server_delete" => {
                let id = int(v, "server")?;
                self.require_owner(user, id)?;
                let who = self.members(id);
                self.exec("DELETE FROM servers WHERE id=?", params![id])?;
                self.recheck_rooms();
                self.sync(&who);
            }
            "member_kick" => {
                let (id, other) = (int(v, "server")?, int(v, "user")?);
                self.require_owner(user, id)?;
                if other == user {
                    return Err("Você não pode se expulsar.".into());
                }
                self.exec("DELETE FROM members WHERE server=? AND user=?", params![id, other])?;
                // Troca o convite para a pessoa não voltar com o antigo.
                self.exec("UPDATE servers SET invite=? WHERE id=?", params![random_hex(8), id])?;
                self.recheck_rooms();
                self.sync(&[self.members(id), vec![other]].concat());
            }
            "channel_create" => {
                let (id, name) = (int(v, "server")?, label(v, "name")?);
                self.require_owner(user, id)?;
                let kind = if v["kind"] == "voice" { "voice" } else { "text" };
                self.exec("INSERT INTO channels(kind,name,server) VALUES(?,?,?)", params![kind, name, id])?;
                self.sync(&self.members(id));
            }
            "channel_delete" => {
                let c = self.channel(user, int(v, "channel")?)?;
                let server = c.server.ok_or(DENIED)?;
                self.require_owner(user, server)?;
                self.exec("DELETE FROM channels WHERE id=?", params![c.id])?;
                self.recheck_rooms();
                self.sync(&self.members(server));
            }

            // mensagens
            "history" => {
                let c = self.channel(user, int(v, "channel")?)?;
                let before = v["before"].as_i64().unwrap_or(i64::MAX);
                let mut m = self.list(
                    "SELECT m.id,m.channel,m.user,u.name,m.text,m.ts FROM messages m JOIN users u ON u.id=m.user
                     WHERE m.channel=?1 AND m.id<?2 AND m.id>COALESCE((SELECT upto FROM cleared WHERE channel=?1 AND user=?3),0)
                     ORDER BY m.id DESC LIMIT 50",
                    params![c.id, before, user],
                    |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "channel": r.get::<_, i64>(1)?, "user": r.get::<_, i64>(2)?, "name": r.get::<_, String>(3)?, "text": r.get::<_, String>(4)?, "ts": r.get::<_, i64>(5)? })),
                );
                m.reverse();
                return Ok(json!(m));
            }
            "send" => {
                let c = self.writable(user, int(v, "channel")?)?;
                let text = v["text"].as_str().unwrap_or("").trim();
                if c.kind == "voice" || text.is_empty() || text.len() > MAX_ENVELOPE {
                    return Err("Mensagem grande demais.".into());
                }
                self.reopen(&c)?;
                let ts = now();
                self.exec("INSERT INTO messages(channel,user,text,ts) VALUES(?,?,?,?)", params![c.id, user, text, ts])?;
                let id = self.db.last_insert_rowid();
                let name: String = self.db.query_row("SELECT name FROM users WHERE id=?", [user], |r| r.get(0)).map_err(db_err)?;
                self.emit(&self.audience(&c), json!({ "ev": "msg", "msg": { "id": id, "channel": c.id, "user": user, "name": name, "text": text, "ts": ts } }));
            }
            "msg_delete" => {
                let id = int(v, "msg")?;
                let (ch, author): (i64, i64) =
                    self.db.query_row("SELECT channel,user FROM messages WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|_| DENIED)?;
                let c = self.channel(user, ch)?;
                if author != user {
                    self.require_owner(user, c.server.ok_or(DENIED)?)?;
                }
                self.exec("DELETE FROM messages WHERE id=?", params![id])?;
                self.emit(&self.audience(&c), json!({ "ev": "msg_gone", "channel": ch, "id": id }));
            }

            // chamadas
            "voice_join" => {
                let c = self.writable(user, int(v, "channel")?)?;
                if c.kind == "text" {
                    return Err("Esse canal não é de voz.".into());
                }
                // Uma chamada por conta: entrar aqui tira dos outros aparelhos.
                let mine: Vec<u64> = self.rooms.values().flatten().filter(|p| p.user == user).map(|p| p.conn).collect();
                for m in mine {
                    if m != conn {
                        self.push(m, json!({ "ev": "voice_out", "why": "Você entrou em uma chamada por outro lugar." }).to_string());
                    }
                    self.leave_room(m);
                }
                let room = self.rooms.entry(c.id).or_default();
                if room.len() >= MAX_ROOM {
                    return Err(format!("A chamada está cheia ({MAX_ROOM} pessoas)."));
                }
                let first = room.is_empty();
                room.push(Peer { conn, user, flags: FLAGS.map(|k| v[k] == true) });
                self.reopen(&c)?;
                let ticket = random_hex(16);
                self.media.lock().unwrap_or_else(|e| e.into_inner()).join(conn, c.id, ticket.clone());
                self.announce(c.id, &[]);
                if first && c.kind == "dm" {
                    let other = if c.a == user { c.b } else { c.a };
                    self.emit(&[other], json!({ "ev": "ring", "channel": c.id, "from": user }));
                }
                return Ok(json!(ticket));
            }
            "voice_leave" => self.leave_room(conn),
            // Chave da chamada, selada para os outros: só passa adiante.
            "voice_key" => {
                let ch = self.room_of(conn).ok_or("Você não está em chamada.")?;
                let env = v["env"].as_str().filter(|e| e.len() <= MAX_ENVELOPE).ok_or("Pedido inválido.")?;
                let text = json!({ "ev": "voice_key", "channel": ch, "from": conn, "user": user, "env": env }).to_string();
                self.rooms[&ch].iter().filter(|p| p.conn != conn).for_each(|p| self.push(p.conn, text.clone()));
            }
            "voice_state" => {
                let ch = self.room_of(conn).ok_or("Você não está em chamada.")?;
                if let Some(p) = self.rooms.get_mut(&ch).and_then(|r| r.iter_mut().find(|p| p.conn == conn)) {
                    p.flags = FLAGS.map(|k| v[k] == true);
                }
                self.announce(ch, &[]);
            }
            "call_decline" => {
                let c = self.channel(user, int(v, "channel")?)?;
                if c.kind == "dm" {
                    let other = if c.a == user { c.b } else { c.a };
                    self.emit(&[other], json!({ "ev": "declined", "channel": c.id }));
                }
            }
            _ => return Err("Operação desconhecida.".into()),
        }
        Ok(Value::Null)
    }
}
