//! Cifra de ponta a ponta. Quem hospeda a rede repassa e guarda, mas não abre.
//!
//! Cada aparelho tem uma semente secreta; dela sai, para cada rede, uma identidade
//! (Ed25519 para assinar, X25519 para receber). A parte pública é o "cartão". O
//! cartão de alguém fica fixado na primeira vez que aparece, ou vem conferido pela
//! marca que está no link de amigo; se mudar depois, nada mais é cifrado para ele
//! até a pessoa confirmar.
//!
//! Um envelope tem o conteúdo cifrado com uma chave de uso único, essa chave selada
//! para cada destinatário e a assinatura de quem escreveu sobre tudo isso. Voz e
//! vídeo usam uma chave por participante, trocada quando a sala muda e entregue
//! dentro de envelopes.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use crypto_box::{PublicKey, SecretKey};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_TEXT: usize = 4000;
/// Tempo para a chave nova da chamada chegar a todos antes de passar a valer.
const SWITCH: Duration = Duration::from_millis(700);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return None;
    }
    let v: Option<Vec<u8>> = (0..N).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect();
    v?.try_into().ok()
}

fn random() -> [u8; 32] {
    let mut b = [0; 32];
    OsRng.fill_bytes(&mut b);
    b
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

// ---- identidade e envelope ----

struct Identity {
    sign: SigningKey,
    open: SecretKey,
    card: String,
}

impl Identity {
    fn new(seed: &[u8; 32], rede: &str) -> Identity {
        let kdf = Hkdf::<Sha256>::new(Some(rede.as_bytes()), seed);
        let derive = |info: &[u8]| {
            let mut k = [0u8; 32];
            kdf.expand(info, &mut k).expect("32 bytes cabem no HKDF");
            k
        };
        let (sign, open) = (SigningKey::from_bytes(&derive(b"prosa/assinar/1")), SecretKey::from(derive(b"prosa/receber/1")));
        let card = hex(sign.verifying_key().as_bytes()) + &hex(open.public_key().as_bytes());
        Identity { sign, open, card }
    }
}

fn card_keys(card: &str) -> Option<(VerifyingKey, PublicKey)> {
    let b: [u8; 64] = unhex(card)?;
    let (a, x) = b.split_at(32);
    Some((VerifyingKey::from_bytes(a.try_into().ok()?).ok()?, PublicKey::from(<[u8; 32]>::try_from(x).ok()?)))
}

/// Marca curta de um cartão, a que vai no link de amigo.
pub fn mark(card: &str) -> String {
    hex(&Sha256::digest(format!("prosa/cartao/1:{card}"))[..16])
}

/// O que a assinatura cobre: onde vale, de quem é, o conteúdo e a lista de destinatários.
fn signed(place: &str, card: &str, body: &str, keys: &BTreeMap<String, String>) -> Vec<u8> {
    let mut h = Sha256::new();
    for part in [place, card, body].into_iter().chain(keys.iter().flat_map(|(k, v)| [k.as_str(), v.as_str()])) {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    [b"prosa/envelope/1:".as_slice(), h.finalize().as_slice()].concat()
}

/// A chave só é usada uma vez, então o nonce pode ser fixo.
fn once(key: &[u8; 32]) -> (ChaCha20Poly1305, Nonce) {
    (ChaCha20Poly1305::new(key.into()), Nonce::default())
}

fn seal(me: &Identity, place: &str, to: &BTreeMap<i64, String>, data: &Value) -> Option<String> {
    let key = random();
    let (cipher, nonce) = once(&key);
    let body = B64.encode(cipher.encrypt(&nonce, data.to_string().as_bytes()).ok()?);
    let mut keys = BTreeMap::new();
    for (id, card) in to {
        keys.insert(id.to_string(), B64.encode(card_keys(card)?.1.seal(&mut OsRng, &key).ok()?));
    }
    let sig = me.sign.sign(&signed(place, &me.card, &body, &keys));
    Some(json!({ "v": 1, "a": me.card, "c": body, "k": keys, "s": B64.encode(sig.to_bytes()) }).to_string())
}

#[derive(Debug, PartialEq)]
enum Fail {
    /// Não é um envelope: texto de versões sem cifra.
    Plain,
    /// Assinatura que não confere ou de um cartão que não é o da pessoa.
    Forged,
    /// Legítimo, mas não foi cifrado para este aparelho.
    NotForMe,
}

fn unseal(me: &Identity, my_id: i64, place: &str, env: &str, known: impl Fn(&str) -> bool) -> Result<Value, Fail> {
    let v: Value = serde_json::from_str(env).map_err(|_| Fail::Plain)?;
    if v["v"] != 1 {
        return Err(Fail::Plain);
    }
    let field = |k: &str| v[k].as_str().ok_or(Fail::Forged);
    let (card, body, sig) = (field("a")?, field("c")?, field("s")?);
    let keys: BTreeMap<String, String> = serde_json::from_value(v["k"].clone()).map_err(|_| Fail::Forged)?;
    let sig = B64.decode(sig).ok().and_then(|b| Signature::from_slice(&b).ok()).ok_or(Fail::Forged)?;
    let (author, _) = card_keys(card).ok_or(Fail::Forged)?;
    if !known(card) || author.verify_strict(&signed(place, card, body, &keys), &sig).is_err() {
        return Err(Fail::Forged);
    }
    let key = keys.get(&my_id.to_string()).and_then(|k| me.open.unseal(&B64.decode(k).ok()?).ok()).ok_or(Fail::NotForMe)?;
    let (cipher, nonce) = once(&key.try_into().map_err(|_| Fail::Forged)?);
    let data = B64.decode(body).ok().and_then(|b| cipher.decrypt(&nonce, b.as_slice()).ok()).ok_or(Fail::Forged)?;
    serde_json::from_slice(&data).map_err(|_| Fail::Forged)
}

// ---- voz e vídeo ----

struct Mine {
    gen: u8,
    cipher: ChaCha20Poly1305,
    sent: [u64; 4],
}

#[derive(Default)]
struct Keys {
    mine: Option<Mine>,
    next: Option<(Instant, Mine)>,
    theirs: HashMap<(u32, u8), (ChaCha20Poly1305, [u8; 32])>,
    /// Último número recebido de cada (origem, geração, tipo): pacote repetido é descartado.
    seen: HashMap<(u32, u8, u8), u64>,
}

/// Chaves de uma chamada. O começo de cada pacote (tipo, quadro-chave e tempo) segue
/// à vista, porque quem repassa precisa dele, mas a cifra não deixa alterá-lo.
#[derive(Default)]
pub struct MediaKeys(Mutex<Keys>);

fn media_nonce(kind: u8, n: u64) -> Nonce {
    let mut b = [0u8; 12];
    b[..8].copy_from_slice(&n.to_le_bytes());
    b[8] = kind;
    b.into()
}

impl MediaKeys {
    fn rotate(&self) -> (u8, [u8; 32]) {
        let mut k = lock(&self.0);
        let last = k.next.as_ref().map(|n| n.1.gen).or(k.mine.as_ref().map(|m| m.gen));
        let (gen, key) = (last.map_or(0, |g| g.wrapping_add(1)), random());
        let mine = Mine { gen, cipher: ChaCha20Poly1305::new((&key).into()), sent: [0; 4] };
        if k.mine.is_none() {
            k.mine = Some(mine);
        } else {
            k.next = Some((Instant::now() + SWITCH, mine));
        }
        (gen, key)
    }

    fn put(&self, from: u32, gen: u8, key: [u8; 32]) {
        let mut k = lock(&self.0);
        if k.theirs.get(&(from, gen)).is_some_and(|(_, old)| *old == key) {
            return;
        }
        // Bastam a geração atual e a anterior, que ainda pode ter pacotes a caminho.
        k.theirs.retain(|(c, g), _| *c != from || *g == gen.wrapping_sub(1));
        k.seen.retain(|(c, g, _), _| *c != from || *g == gen.wrapping_sub(1));
        k.theirs.insert((from, gen), (ChaCha20Poly1305::new((&key).into()), key));
    }

    /// Cifra um pacote feito por `net::frame`. Sem chave, nada sai.
    pub fn seal(&self, frame: &[u8]) -> Option<Vec<u8>> {
        let (head, data) = frame.split_at_checked(6)?;
        let mut k = lock(&self.0);
        if k.next.as_ref().is_some_and(|(at, _)| Instant::now() >= *at) {
            k.mine = k.next.take().map(|n| n.1);
        }
        let m = k.mine.as_mut()?;
        let n = m.sent.get_mut(head[0] as usize)?;
        *n += 1;
        let c = m.cipher.encrypt(&media_nonce(head[0], *n), Payload { msg: data, aad: head }).ok()?;
        Some([head, &[m.gen], &n.to_le_bytes(), &c].concat())
    }

    /// Abre o que veio de `from`; `head` são os 6 primeiros bytes do pacote.
    pub fn open(&self, from: u32, head: &[u8], body: &[u8]) -> Option<Vec<u8>> {
        let (tag, c) = body.split_at_checked(9)?;
        let (kind, gen, n) = (*head.first()?, tag[0], u64::from_le_bytes(tag[1..].try_into().ok()?));
        let mut k = lock(&self.0);
        if k.seen.get(&(from, gen, kind)).is_some_and(|last| n <= *last) {
            return None;
        }
        let data = k.theirs.get(&(from, gen))?.0.decrypt(&media_nonce(kind, n), Payload { msg: c, aad: head }).ok()?;
        k.seen.insert((from, gen, kind), n);
        Some(data)
    }
}

struct Call {
    channel: i64,
    keys: Arc<MediaKeys>,
    /// Quem estava na sala quando a chave atual foi feita.
    room: Option<BTreeSet<(u32, i64)>>,
}

// ---- cofre ----

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
struct Pin {
    card: String,
    /// Cartões que já foram confiáveis: valem para ler o que é antigo.
    #[serde(default)]
    old: Vec<String>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Book {
    pins: HashMap<i64, Pin>,
    /// Marcas que vieram em links de amigo, pelo nome, à espera de a pessoa aparecer.
    marks: HashMap<String, String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct File {
    semente: String,
    #[serde(default)]
    redes: HashMap<String, Book>,
}

struct Inner {
    path: PathBuf,
    file: File,
    rede: String,
    me: Identity,
    my_id: i64,
    conn: u32,
    /// Cartão que a rede informa agora para cada pessoa.
    cards: HashMap<i64, String>,
    channels: HashMap<i64, Vec<i64>>,
    call: Option<Call>,
    /// Hora da última chave de chamada de cada pessoa, para uma antiga não ser reapresentada.
    heard: HashMap<(i64, u32), u64>,
}

/// O cofre do aparelho. Fica entre o app e a rede: cifra o que sai e abre o que chega.
#[derive(Clone)]
pub struct Safe(Arc<Mutex<Inner>>);

fn load(path: &Path) -> Result<File, String> {
    let fail = |e: &dyn std::fmt::Display| format!("Não consegui ler suas chaves em {}: {e}", path.display());
    match std::fs::read(path) {
        Ok(b) => {
            let f: File = serde_json::from_slice(&b).map_err(|e| fail(&e))?;
            unhex::<32>(&f.semente).ok_or_else(|| fail(&"semente inválida"))?;
            Ok(f)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(File { semente: hex(&random()), redes: HashMap::new() }),
        Err(e) => Err(fail(&e)),
    }
}

impl Safe {
    /// Abre as chaves do aparelho, ou cria na primeira vez.
    pub fn open(path: PathBuf) -> Result<Safe, String> {
        let file = load(&path)?;
        let me = Identity::new(&unhex(&file.semente).ok_or("semente inválida")?, "");
        let inner = Inner { path, file, rede: String::new(), me, my_id: 0, conn: 0, cards: HashMap::new(), channels: HashMap::new(), call: None, heard: HashMap::new() };
        inner.save()?;
        Ok(Safe(Arc::new(Mutex::new(inner))))
    }

    /// Passa a valer para esta rede. `friend` é o nome e a marca que vieram no link.
    pub fn enter(&self, rede: &str, friend: Option<(&str, &str)>) {
        let mut s = lock(&self.0);
        let seed = unhex(&s.file.semente).expect("conferida ao abrir");
        s.me = Identity::new(&seed, rede);
        s.rede = rede.to_string();
        (s.my_id, s.conn, s.call) = (0, 0, None);
        s.cards.clear();
        s.channels.clear();
        s.heard.clear();
        if let Some((name, mark)) = friend {
            s.book().marks.insert(name.to_string(), mark.to_string());
            let _ = s.save();
        }
    }

    /// Marca do meu cartão, para pôr no link de amigo.
    pub fn my_mark(&self) -> String {
        mark(&lock(&self.0).me.card)
    }

    /// Código igual nos dois aparelhos, para as pessoas compararem por fora da rede.
    pub fn code(&self, user: i64) -> Option<String> {
        let s = lock(&self.0);
        let (mine, other) = (&s.me.card, s.cards.get(&user)?);
        let d = Sha256::digest(format!("prosa/codigo/1:{}:{}", mine.min(other), mine.max(other)));
        let groups = d.chunks_exact(4).map(|c| format!("{:05}", u32::from_le_bytes([c[0], c[1], c[2], c[3]]) % 100_000));
        Some(groups.collect::<Vec<_>>().join(" "))
    }

    /// Chaves da chamada em que estamos.
    pub fn media(&self) -> Arc<MediaKeys> {
        lock(&self.0).call.as_ref().map(|c| c.keys.clone()).unwrap_or_default()
    }

    /// Prepara um pedido para sair. `Err` é o motivo para não mandar. Os pedidos que
    /// começam com `_` são só para o cofre; veja `Out`.
    pub fn outgoing(&self, v: &mut Value) -> Result<Out, String> {
        let mut s = lock(&self.0);
        match v["op"].as_str().unwrap_or("") {
            "enter" | "resume" => v["card"] = json!(s.me.card),
            "send" => {
                let text = v["text"].as_str().unwrap_or("").trim().to_string();
                if text.is_empty() || text.chars().count() > MAX_TEXT {
                    return Err(format!("A mensagem precisa ter de 1 a {MAX_TEXT} caracteres."));
                }
                let ch = v["channel"].as_i64().unwrap_or(0);
                let to = s.readers(ch);
                // Em uma conversa a dois, não cifrar para a outra pessoa é falar sozinho.
                if to.len() < 2 && s.channels.get(&ch).is_none_or(|c| c.len() > 1) {
                    return Err("Mensagem não enviada: a chave de segurança da outra pessoa mudou ou ela ainda não atualizou o Prosa.".into());
                }
                let env = seal(&s.me, &s.place(ch), &to, &json!({ "t": text, "ts": now() })).ok_or("Não consegui cifrar a mensagem.")?;
                v["text"] = json!(env);
            }
            "voice_join" => {
                let channel = v["channel"].as_i64().unwrap_or(0);
                s.call = Some(Call { channel, keys: Default::default(), room: None });
            }
            "voice_leave" => s.call = None,
            "_trust" => {
                let user = v["user"].as_i64().unwrap_or(0);
                if let Some(card) = s.cards.get(&user).cloned() {
                    let p = s.book().pins.entry(user).or_default();
                    let old = std::mem::replace(&mut p.card, card);
                    if !old.is_empty() && old != p.card && !p.old.contains(&old) {
                        p.old.push(old);
                    }
                    s.save()?;
                }
                let room = s.call.as_mut().and_then(|c| c.room.take());
                let more = room.and_then(|r| s.rekey(r));
                return Ok(Out::Local { back: json!({ "ev": "trusted", "user": user }), more });
            }
            _ => {}
        }
        Ok(Out::Send)
    }

    /// Abre o que chegou, no lugar. Pode devolver um pedido a mandar em seguida.
    pub fn incoming(&self, v: &mut Value) -> Option<Value> {
        let mut s = lock(&self.0);
        if let Some(c) = v["data"]["conn"].as_u64() {
            s.conn = c as u32;
        }
        for state in ["/data/state", "/state"] {
            if let Some(st) = v.pointer_mut(state).filter(|s| s.is_object()) {
                s.learn(st);
            }
        }
        if let Some(list) = v["data"].as_array_mut() {
            list.iter_mut().filter(|m| m["text"].is_string()).for_each(|m| s.read(m));
        }
        match v["ev"].as_str().unwrap_or("") {
            "msg" => s.read(&mut v["msg"]),
            "voice_out" => s.call = None,
            "voice" => {
                let room = v["peers"].as_array().into_iter().flatten().filter_map(|p| Some((p["conn"].as_u64()? as u32, p["user"].as_i64()?)));
                let room: BTreeSet<_> = room.collect();
                if s.call.as_ref().is_some_and(|c| Some(c.channel) == v["channel"].as_i64()) && room.iter().any(|p| p.0 == s.conn) {
                    return s.rekey(room);
                }
            }
            "voice_key" => s.take_key(v),
            _ => {}
        }
        None
    }
}

pub enum Out {
    Send,
    /// Resolvido aqui: `back` volta ao app como se viesse da rede, e `more` segue para ela.
    Local { back: Value, more: Option<Value> },
}

impl Inner {
    fn save(&self) -> Result<(), String> {
        let tmp = self.path.with_extension("tmp");
        let go = || std::fs::write(&tmp, serde_json::to_vec_pretty(&self.file)?).and_then(|_| std::fs::rename(&tmp, &self.path));
        go().map_err(|e| format!("Não consegui guardar suas chaves: {e}"))
    }

    fn book(&mut self) -> &mut Book {
        self.file.redes.entry(self.rede.clone()).or_default()
    }

    fn pin(&self, user: i64) -> Option<&Pin> {
        self.file.redes.get(&self.rede)?.pins.get(&user)
    }

    fn place(&self, channel: i64) -> String {
        format!("msg:{}:{channel}", self.rede)
    }

    /// Para quem cifrar neste canal: eu e quem tem o cartão que conheço.
    fn readers(&self, channel: i64) -> BTreeMap<i64, String> {
        let list = self.channels.get(&channel).into_iter().flatten();
        let ok = list.filter_map(|u| Some((*u, self.cards.get(u).filter(|c| self.pin(*u).is_some_and(|p| p.card == **c))?.clone())));
        ok.chain([(self.my_id, self.me.card.clone())]).collect()
    }

    /// Aprende com o estado da rede quem existe e onde, e marca nele quem trocou de cartão.
    fn learn(&mut self, st: &mut Value) {
        self.my_id = st["me"]["id"].as_i64().unwrap_or(0);
        let mut people: Vec<&mut Value> = vec![];
        let mut channels = HashMap::new();
        let Value::Object(o) = st else { return };
        let ids = |l: &Value| l.as_array().into_iter().flatten().filter_map(|x| x["id"].as_i64()).collect::<Vec<_>>();
        for (k, list) in o.iter_mut() {
            let Some(list) = list.as_array_mut() else { continue };
            for x in list {
                match k.as_str() {
                    "friends" => people.push(x),
                    "dms" => {
                        channels.insert(x["id"].as_i64().unwrap_or(0), vec![self.my_id, x["user"]["id"].as_i64().unwrap_or(0)]);
                        people.push(&mut x["user"]);
                    }
                    "servers" => {
                        let members = ids(&x["members"]);
                        ids(&x["channels"]).into_iter().for_each(|c| drop(channels.insert(c, members.clone())));
                        people.extend(x["members"].as_array_mut().into_iter().flatten());
                    }
                    _ => {}
                }
            }
        }
        self.channels = channels;
        let mut news = false;
        for p in people {
            let (id, name) = (p["id"].as_i64().unwrap_or(0), p["name"].as_str().unwrap_or("").to_string());
            let Some(card) = p["card"].as_str().filter(|c| card_keys(c).is_some()).map(str::to_string) else { continue };
            if id == self.my_id {
                continue;
            }
            self.cards.insert(id, card.clone());
            let book = self.file.redes.entry(self.rede.clone()).or_default();
            // A marca do link manda: se não bate, o cartão entra como trocado.
            let link = book.marks.remove(&name);
            news |= link.is_some();
            let known = book.pins.get(&id).cloned();
            let same = match (&link, &known) {
                (Some(m), _) => *m == mark(&card),
                (None, Some(k)) => k.card == card,
                (None, None) => true,
            };
            if same && known.as_ref().is_none_or(|k| k.card != card) {
                let old = known.map(|k| [k.old, vec![k.card]].concat()).unwrap_or_default();
                book.pins.insert(id, Pin { card, old: old.into_iter().filter(|c| !c.is_empty()).collect() });
                news = true;
            } else if !same && (link.is_some() || known.is_none()) {
                let old = known.map(|k| [k.old, vec![k.card]].concat()).unwrap_or_default();
                book.pins.insert(id, Pin { card: String::new(), old });
                news = true;
            }
            p["changed"] = json!(!same);
        }
        if news {
            if let Err(e) = self.save() {
                eprintln!("{e}");
            }
        }
    }

    fn known(&self, user: i64, card: &str) -> bool {
        (user == self.my_id && card == self.me.card) || self.pin(user).is_some_and(|p| p.card == card || p.old.iter().any(|o| o == card))
    }

    /// Troca o envelope pelo texto e diz em `seal` o que foi conferido.
    fn read(&self, m: &mut Value) {
        let (ch, user) = (m["channel"].as_i64().unwrap_or(0), m["user"].as_i64().unwrap_or(0));
        let env = m["text"].as_str().unwrap_or("").to_string();
        let (text, seal) = match unseal(&self.me, self.my_id, &self.place(ch), &env, |c| self.known(user, c)) {
            Ok(d) => (d["t"].as_str().unwrap_or("").to_string(), "ok"),
            Err(Fail::Plain) => (env, "plain"),
            Err(Fail::NotForMe) => ("Mensagem cifrada para outro aparelho ou de antes de você entrar.".into(), "closed"),
            Err(Fail::Forged) => ("Não deu para confirmar quem mandou esta mensagem, então ela não foi aberta.".into(), "closed"),
        };
        (m["text"], m["seal"]) = (json!(text), json!(seal));
    }

    /// Chave nova para a chamada, entregue a quem está na sala e pode estar nela.
    fn rekey(&mut self, room: BTreeSet<(u32, i64)>) -> Option<Value> {
        let conn = self.conn;
        let call = self.call.as_mut()?;
        let ch = call.channel;
        if call.room.as_ref() == Some(&room) {
            return None;
        }
        let (gen, key) = call.keys.rotate();
        let inside: HashSet<i64> = room.iter().map(|p| p.1).collect();
        call.room = Some(room);
        let to: BTreeMap<_, _> = self.readers(ch).into_iter().filter(|(u, _)| inside.contains(u) && *u != self.my_id).collect();
        if to.is_empty() {
            return None;
        }
        let place = format!("call:{}:{ch}:{conn}", self.rede);
        let env = seal(&self.me, &place, &to, &json!({ "g": gen, "k": hex(&key), "ts": now() }))?;
        Some(Value::Object(Map::from_iter([("op".into(), json!("voice_key")), ("env".into(), json!(env))])))
    }

    fn take_key(&mut self, v: &Value) {
        let (from, user) = (v["from"].as_u64().unwrap_or(0) as u32, v["user"].as_i64().unwrap_or(0));
        let Some(call) = &self.call else { return };
        if !self.channels.get(&call.channel).is_some_and(|l| l.contains(&user)) {
            return;
        }
        let place = format!("call:{}:{}:{from}", self.rede, call.channel);
        // Só vale o cartão atual: um antigo pode estar com outra pessoa.
        let known = |c: &str| self.pin(user).is_some_and(|p| p.card == c);
        let Ok(d) = unseal(&self.me, self.my_id, &place, v["env"].as_str().unwrap_or(""), known) else { return };
        let (Some(gen), Some(key), Some(ts)) = (d["g"].as_u64(), d["k"].as_str().and_then(unhex), d["ts"].as_u64()) else { return };
        if self.heard.get(&(user, from)).is_some_and(|last| ts < *last) {
            return;
        }
        call.keys.put(from, gen as u8, key);
        self.heard.insert((user, from), ts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe(name: &str) -> Safe {
        let p = std::env::temp_dir().join(format!("prosa-chaves-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        Safe::open(p).unwrap()
    }
    fn card(s: &Safe) -> String {
        lock(&s.0).me.card.clone()
    }
    /// Estado como a rede manda para `me`, com uma conversa (canal 1) e um servidor (canal 2).
    fn state(me: i64, all: &[(i64, &str, String)]) -> Value {
        let p: Vec<Value> = all.iter().map(|(id, n, c)| json!({ "id": id, "name": n, "card": c })).collect();
        let other = p.iter().find(|x| x["id"] != me).cloned();
        json!({ "ev": "sync", "state": { "me": { "id": me }, "friends": [other], "dms": [{ "id": 1, "user": other }],
            "servers": [{ "channels": [{ "id": 2 }], "members": p }] } })
    }
    fn send(s: &Safe, ch: i64, t: &str) -> Result<String, String> {
        let mut v = json!({ "op": "send", "channel": ch, "text": t });
        s.outgoing(&mut v)?;
        Ok(v["text"].as_str().unwrap().to_string())
    }
    fn read(s: &Safe, ch: i64, user: i64, env: &str) -> (String, String) {
        let mut v = json!({ "ev": "msg", "msg": { "channel": ch, "user": user, "text": env } });
        s.incoming(&mut v);
        (v["msg"]["text"].as_str().unwrap().into(), v["msg"]["seal"].as_str().unwrap().into())
    }
    fn trio() -> [Safe; 3] {
        let n = std::thread::current().name().unwrap_or("x").replace("::", "-");
        let all = ["a", "b", "c"].map(|x| safe(&format!("{n}-{x}")));
        all.iter().for_each(|s| s.enter("rede", None));
        let people = [(1, "Ana", card(&all[0])), (2, "Beto", card(&all[1]))];
        all[0].incoming(&mut state(1, &people));
        all[1].incoming(&mut state(2, &people));
        all
    }

    #[test]
    fn messages() {
        let [a, b, c] = trio();
        let env = send(&a, 1, "segredo").unwrap();
        assert!(!env.contains("segredo"));
        assert_eq!(read(&b, 1, 1, &env), ("segredo".into(), "ok".into()));
        assert_eq!(read(&a, 1, 1, &env).1, "ok"); // quem mandou também relê
        // De outra pessoa, de outro canal ou mexida: não abre.
        assert_eq!(read(&b, 1, 2, &env).1, "closed");
        assert_eq!(read(&b, 2, 1, &env).1, "closed");
        let mut v: Value = serde_json::from_str(&env).unwrap();
        v["k"]["9"] = v["k"]["2"].clone();
        assert_eq!(read(&b, 1, 1, &v.to_string()).1, "closed");
        // Quem não é destinatário não abre, mesmo conhecendo o autor.
        c.incoming(&mut state(3, &[(1, "Ana", card(&a)), (3, "Caio", card(&c))]));
        assert_eq!(read(&c, 1, 1, &env).1, "closed");
        assert_eq!(read(&b, 1, 1, "oi"), ("oi".into(), "plain".into()));
    }

    #[test]
    fn swapped_card_is_refused_until_trusted() {
        let [a, b, evil] = trio();
        let old = send(&b, 1, "antes").unwrap();
        let mut st = state(1, &[(1, "Ana", card(&a)), (2, "Beto", card(&evil))]);
        a.incoming(&mut st);
        assert_eq!(st["state"]["friends"][0]["changed"], true);
        assert!(send(&a, 1, "x").is_err());
        let group = send(&a, 2, "x").unwrap_or_default(); // no servidor sobra só a Ana
        assert!(!group.contains("\"2\":"));
        evil.incoming(&mut state(2, &[(1, "Ana", card(&a)), (2, "Beto", card(&evil))]));
        let fake = send(&evil, 1, "sou o Beto").unwrap();
        assert_eq!(read(&a, 1, 2, &fake).1, "closed");
        a.outgoing(&mut json!({ "op": "_trust", "user": 2 })).unwrap();
        assert_eq!(read(&a, 1, 2, &fake).1, "ok");
        assert_eq!(read(&a, 1, 2, &old).0, "antes");
        assert!(send(&a, 1, "x").is_ok());
    }

    #[test]
    fn link_mark_catches_a_lying_host() {
        let [a, b, evil] = trio();
        let c = safe("marca");
        c.enter("rede", Some(("Ana", &a.my_mark())));
        let mut st = state(3, &[(1, "Ana", card(&evil)), (3, "Caio", card(&c))]);
        c.incoming(&mut st);
        assert_eq!(st["state"]["friends"][0]["changed"], true);
        // O cartão verdadeiro ainda não basta sozinho depois disso: a pessoa confirma.
        c.enter("rede", Some(("Ana", &a.my_mark())));
        let mut st = state(3, &[(1, "Ana", card(&a)), (3, "Caio", card(&c))]);
        c.incoming(&mut st);
        assert_eq!(st["state"]["friends"][0]["changed"], false);
        assert_eq!(a.code(2), b.code(1));
        assert_ne!(a.code(2), c.code(1));
    }

    #[test]
    fn calls() {
        let [a, b, _] = trio();
        lock(&a.0).conn = 10;
        lock(&b.0).conn = 20;
        a.outgoing(&mut json!({ "op": "voice_join", "channel": 1 })).unwrap();
        b.outgoing(&mut json!({ "op": "voice_join", "channel": 1 })).unwrap();
        let room = json!({ "ev": "voice", "channel": 1, "peers": [{ "conn": 10, "user": 1 }, { "conn": 20, "user": 2 }] });
        let key = a.incoming(&mut room.clone()).unwrap();
        assert!(a.incoming(&mut room.clone()).is_none()); // mudo e câmera não trocam a chave
        let give = |env: &Value, from: u32| b.incoming(&mut json!({ "ev": "voice_key", "from": from, "user": 1, "env": env }));
        let (ka, kb) = (a.media(), b.media());
        let f = crate::net::frame(0, true, 7, b"voz");
        let p = ka.seal(&f).unwrap();
        assert!(kb.open(10, &p[..6], &p[6..]).is_none()); // ainda sem a chave
        give(&key["env"], 11); // chave apresentada como de outra conexão
        assert!(kb.open(11, &p[..6], &p[6..]).is_none());
        give(&key["env"], 10);
        assert!(kb.open(10, &[0, 0, 7, 0, 0, 0], &p[6..]).is_none()); // cabeçalho mexido
        assert_eq!(kb.open(10, &p[..6], &p[6..]).unwrap(), b"voz");
        assert!(kb.open(10, &p[..6], &p[6..]).is_none()); // repetido
        // Alguém entra: chave nova, que passa a valer depois de um instante.
        let mut more = room.clone();
        more["peers"].as_array_mut().unwrap().push(json!({ "conn": 21, "user": 2 }));
        let key = a.incoming(&mut more).unwrap();
        give(&key["env"], 10);
        for wait in [0, SWITCH.as_millis() as u64 + 50] {
            std::thread::sleep(Duration::from_millis(wait));
            let p = ka.seal(&f).unwrap();
            assert_eq!(p[6], (wait > 0) as u8);
            assert_eq!(kb.open(10, &p[..6], &p[6..]).unwrap(), b"voz");
        }
        assert!(Safe::media(&safe("vazio")).seal(&f).is_none()); // sem chave, nada sai
    }
}
