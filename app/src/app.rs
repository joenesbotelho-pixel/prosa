//! Estado do aplicativo e reação aos eventos. O desenho fica em `ui.rs`.
use crate::model::*;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use prosa::audio::{self, Audio, Shared};
use prosa::capture::{self, Capture, Packet};
use prosa::net::{frame, MediaLink, Net, NetEvent};
use prosa::p2p;
use prosa::safe::Safe;
use prosa::sandbox::{Decoded, Sandbox};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const CAMERA: u8 = 1;
pub const SCREEN: u8 = 2;
const PREVIEW: u32 = 0;
type Key = (u32, u8);

pub enum Ev {
    Net(u64, NetEvent),
    Hosted(Result<(iroh::Endpoint, SocketAddr), String>),
    Joined(u64, Result<(Option<iroh::Endpoint>, String), String>),
    Sources(Result<Value, String>),
    Cap(u8, u64, Value),
    CapEnd(u8, u64),
    MediaDown(u64),
}

/// O que fazer com a resposta de um pedido.
enum Then {
    Nothing,
    Auth,
    OpenServer,
    OpenChannel { call: bool },
    History(i64, bool),
    Ticket,
    /// Guarda o texto para devolver ao campo se não der para mandar.
    Sent(i64, String),
}

#[derive(PartialEq, Clone, Copy)]
pub enum View {
    Friends,
    Server(i64),
}

#[derive(PartialEq, Clone)]
pub enum Dialog {
    Settings,
    Share,
    Add,
    NewChannel(i64),
    Confirm { text: String, op: Value },
    /// Tirar uma rede salva da tela de entrada, pelo destino.
    Forget(String),
    /// Código de segurança de uma pessoa.
    Code(i64),
}

#[derive(Default)]
pub struct Call {
    pub channel: i64,
    pub link: Option<MediaLink>,
    pub epoch: u64,
    watching: HashSet<Key>,
    /// Telas que a pessoa escolheu não ver.
    pub hidden: HashSet<Key>,
    pub focus: Option<Key>,
    /// A pessoa preferiu ver todos do mesmo tamanho.
    pub grid: bool,
}

pub struct Share {
    _cap: Capture,
    id: u64,
    pub info: String,
}

pub struct App {
    pub cfg: Config,
    pub rt: tokio::runtime::Runtime,
    pub ctx: egui::Context,
    tx: Sender<Ev>,
    rx: Receiver<Ev>,
    counter: u64,

    pub audio: Audio,
    pub devices: (Vec<String>, Vec<String>),
    pub sources: Option<Value>,
    pub loading_sources: bool,
    pub sandbox: Option<Arc<Sandbox>>,
    frames: Arc<Mutex<HashMap<Key, ColorImage>>>,
    pub textures: HashMap<Key, TextureHandle>,
    pub volumes: HashMap<i64, f32>,

    hosting: Option<(iroh::Endpoint, SocketAddr)>,
    host_wanted: bool,
    tunnel: Option<iroh::Endpoint>,
    net: Option<Net>,
    epoch: u64,
    pub base: String,
    pub target: String,
    pub creds: Value,
    pub safe: Result<Safe, String>,
    /// Nome e marca da chave de quem mandou o link.
    friend_mark: Option<(String, String)>,
    pub online: bool,
    pub busy: Option<String>,
    /// Rede salva que não respondeu na última tentativa.
    pub dead: Option<String>,
    pending: HashMap<u64, Then>,
    add_friend: Option<String>,

    pub conn: u32,
    pub state: Option<State>,
    pub view: View,
    pub channel: Option<i64>,
    pub messages: HashMap<i64, Vec<Msg>>,
    pub complete: HashSet<i64>,
    pub unread: HashSet<i64>,
    pub ringing: Option<(i64, i64)>,

    pub call: Option<Call>,
    outgoing: Arc<Mutex<Option<tokio::sync::mpsc::Sender<Vec<u8>>>>>,
    pub shares: HashMap<u8, Share>,
    pub preview: Option<Share>,
    pub toast: Option<(String, Instant)>,
    pub dialog: Option<Dialog>,
    pub form: Form,
}

#[derive(Default)]
pub struct Form {
    pub link: String,
    pub name: String,
    pub own: bool,
    pub draft: String,
    pub friend: String,
    pub text: String,
    pub voice: bool,
    pub share_kind: String,
    pub share_id: String,
    pub share_audio: bool,
    pub fullscreen: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> App {
        crate::theme::install(&cc.egui_ctx);
        let cfg = Config::load();
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let rt = tokio::runtime::Runtime::new().expect("runtime");
        let mut app = App {
            audio: Audio::open(shared, &cfg.input, &cfg.output),
            cfg,
            rt,
            ctx: cc.egui_ctx.clone(),
            tx,
            rx,
            counter: 0,
            devices: audio::devices(),
            sources: None,
            loading_sources: false,
            sandbox: None,
            frames: Default::default(),
            textures: HashMap::new(),
            volumes: HashMap::new(),
            hosting: None,
            host_wanted: false,
            tunnel: None,
            net: None,
            epoch: 0,
            base: String::new(),
            target: String::new(),
            creds: Value::Null,
            safe: Safe::open(data_dir().join("chaves.json")),
            friend_mark: None,
            online: false,
            busy: None,
            dead: None,
            pending: HashMap::new(),
            add_friend: None,
            conn: 0,
            state: None,
            view: View::Friends,
            channel: None,
            messages: HashMap::new(),
            complete: HashSet::new(),
            unread: HashSet::new(),
            ringing: None,
            call: None,
            outgoing: Default::default(),
            shares: HashMap::new(),
            preview: None,
            toast: None,
            dialog: None,
            // `prosa.exe "prosa:?rede=…"` já abre com o link preenchido.
            form: Form { share_kind: "monitor".into(), link: std::env::args().nth(1).unwrap_or_default(), ..Default::default() },
        };
        app.apply_audio();
        // Quem já criou uma rede continua com ela no ar para os amigos.
        if !app.cfg.key.is_empty() {
            app.start_host();
        }
        app
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    fn tick(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    fn sender(&self) -> impl Fn(Ev) + Send + Clone + 'static {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        move |e| {
            let _ = tx.send(e);
            ctx.request_repaint();
        }
    }

    // ---- entrar em uma rede ----

    pub fn my_network(&self) -> Option<String> {
        p2p::public_id(&self.cfg.key)
    }

    fn start_host(&mut self) {
        if self.hosting.is_some() || self.host_wanted {
            return;
        }
        self.host_wanted = true;
        if self.cfg.key.is_empty() {
            self.cfg.key = p2p::new_key();
            self.cfg.save();
        }
        let (key, db, send) = (self.cfg.key.clone(), data_dir().join("rede.db"), self.sender());
        self.rt.spawn(async move {
            let go = async {
                // Só escuta neste computador; de fora, chega pelo túnel cifrado.
                let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
                let addr = l.local_addr().map_err(|e| e.to_string())?;
                tokio::spawn(async move {
                    if let Err(e) = prosa_server::serve(l, &db.to_string_lossy()).await {
                        eprintln!("rede: {e}");
                    }
                });
                Ok((p2p::host(&key, addr).await?, addr))
            };
            send(Ev::Hosted(go.await));
        });
    }

    /// `target` vazio é a rede deste computador; senão, um link ou um endereço ws://.
    pub fn enter(&mut self, target: &str, creds: Value) {
        self.leave_network();
        self.dead = None;
        if let Err(e) = &self.safe {
            return self.say(e.clone());
        }
        self.creds = creds;
        self.epoch = self.tick();
        self.target = target.trim().to_string();
        if self.target.is_empty() {
            self.busy = Some("Abrindo sua rede…".into());
            self.start_host();
            self.enter_own_if_ready();
            return;
        }
        let (epoch, send) = (self.epoch, self.sender());
        if let Some(link) = p2p::Link::parse(&self.target) {
            self.add_friend = link.amigo.clone();
            self.friend_mark = link.amigo.clone().zip(link.chave.clone());
            self.target = p2p::Link { amigo: None, chave: None, ..link.clone() }.to_string();
            if Some(&link.rede) == self.my_network().as_ref() {
                self.target.clear();
                self.busy = Some("Abrindo sua rede…".into());
                return self.enter_own_if_ready();
            }
            self.busy = Some("Procurando a rede…".into());
            self.rt.spawn(async move {
                send(Ev::Joined(epoch, p2p::join(&link.rede).await.map(|(ep, a)| (Some(ep), format!("ws://{a}")))));
            });
        } else if self.target.starts_with("ws://") || self.target.starts_with("wss://") {
            let base = self.target.trim_end_matches('/').to_string();
            self.busy = Some("Conectando…".into());
            send(Ev::Joined(epoch, Ok((None, base))));
        } else {
            self.target.clear();
            self.say("Esse link não é válido. Ele começa com prosa:?rede=");
        }
    }

    fn enter_own_if_ready(&mut self) {
        if let Some((_, addr)) = &self.hosting {
            let base = format!("ws://{addr}");
            self.connect(base);
        }
    }

    fn connect(&mut self, base: String) {
        let Ok(safe) = self.safe.clone() else { return };
        let friend = self.friend_mark.take();
        safe.enter(&self.rede().unwrap_or(self.target.clone()), friend.as_ref().map(|(n, m)| (n.as_str(), m.as_str())));
        let (epoch, send) = (self.epoch, self.sender());
        self.base = base.clone();
        self.net = Some(Net::start(self.rt.handle(), base, safe, move |e| send(Ev::Net(epoch, e))));
    }

    pub fn leave_network(&mut self) {
        self.end_call_local();
        self.net = None;
        self.tunnel = None;
        self.state = None;
        self.online = false;
        self.busy = None;
        self.pending.clear();
        self.messages.clear();
        self.complete.clear();
        self.unread.clear();
        self.channel = None;
        self.view = View::Friends;
        self.set_ring(None);
        self.add_friend = None;
        self.friend_mark = None;
    }

    pub fn forget(&mut self, target: &str) {
        self.cfg.networks.retain(|n| n.target != target);
        self.cfg.save();
    }

    pub fn logout(&mut self) {
        let token = self.creds["token"].clone();
        self.request(json!({ "op": "logout", "token": token }));
        self.cfg.networks.retain(|n| n.target != self.target);
        self.cfg.save();
        let net = self.net.take();
        // Dá tempo do pedido sair antes de derrubar a conexão.
        self.rt.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            drop(net);
        });
        self.leave_network();
    }

    /// Link que dá para mandar a um amigo; já leva o pedido de amizade.
    pub fn invite_link(&self) -> Option<String> {
        let chave = self.safe.as_ref().ok().map(Safe::my_mark);
        Some(p2p::Link { rede: self.rede()?, amigo: Some(self.state.as_ref()?.me.name.clone()), chave }.to_string())
    }

    /// Chave pública da rede em que estamos; um endereço ws:// não tem.
    fn rede(&self) -> Option<String> {
        if self.target.is_empty() { self.my_network() } else { p2p::Link::parse(&self.target).map(|l| l.rede) }
    }

    // ---- pedidos ----

    pub fn request(&mut self, v: Value) {
        self.ask(v, Then::Nothing);
    }

    pub fn send_text(&mut self, channel: i64, text: String) {
        self.ask(json!({ "op": "send", "channel": channel, "text": text }), Then::Sent(channel, text));
    }

    fn ask(&mut self, mut v: Value, then: Then) {
        let id = self.tick();
        v["id"] = json!(id);
        if let Some(n) = &self.net {
            n.send(&v);
            self.pending.insert(id, then);
        }
    }

    pub fn create_server(&mut self, name: &str) {
        self.ask(json!({ "op": "server_create", "name": name }), Then::OpenServer);
    }
    pub fn join_server(&mut self, invite: &str) {
        self.ask(json!({ "op": "server_join", "invite": invite }), Then::OpenServer);
    }
    pub fn open_dm(&mut self, user: i64, call: bool) {
        self.ask(json!({ "op": "dm_open", "user": user }), Then::OpenChannel { call });
    }
    pub fn open_channel(&mut self, id: i64) {
        self.channel = Some(id);
        self.unread.remove(&id);
        if !self.messages.contains_key(&id) {
            self.load_history(id, None);
        }
    }
    pub fn load_history(&mut self, id: i64, before: Option<i64>) {
        self.ask(json!({ "op": "history", "channel": id, "before": before }), Then::History(id, before.is_some()));
    }

    // ---- eventos ----

    pub fn pump(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Ev::Hosted(Ok(h)) => {
                    self.hosting = Some(h);
                    if self.busy.is_some() && self.target.is_empty() && self.net.is_none() {
                        self.enter_own_if_ready();
                    }
                }
                Ev::Hosted(Err(e)) => {
                    self.host_wanted = false;
                    self.busy = None;
                    self.say(e);
                }
                Ev::Joined(ep, r) if ep == self.epoch => match r {
                    Ok((tunnel, base)) => {
                        self.tunnel = tunnel;
                        self.connect(base);
                    }
                    Err(e) => {
                        self.busy = None;
                        self.dead = Some(self.target.clone());
                        self.say(e);
                    }
                },
                Ev::Net(ep, n) if ep == self.epoch => self.on_net(n),
                Ev::Sources(r) => {
                    self.loading_sources = false;
                    match r {
                        Ok(v) => self.sources = Some(v),
                        Err(e) => self.say(e),
                    }
                }
                Ev::Cap(kind, id, info) => {
                    if let Some(e) = info["error"].as_str() {
                        self.say(format!("Não deu para transmitir: {e}."));
                    } else if let Some(s) = self.share_mut(kind, id) {
                        s.info = format!("{}×{} a {} fps, {}", info["w"], info["h"], info["fps"], info["encoder"].as_str().unwrap_or(""));
                    }
                }
                Ev::CapEnd(kind, id) => {
                    if self.share_mut(kind, id).is_some() {
                        if kind == 0 { self.stop_preview() } else { self.stop_share(kind) }
                    }
                }
                Ev::MediaDown(ep) if self.call.as_ref().is_some_and(|c| c.epoch == ep) => {
                    let ch = self.call.as_ref().map(|c| c.channel).unwrap_or_default();
                    if self.online {
                        self.say("A chamada caiu. Reconectando…");
                        self.join_call(ch);
                    }
                }
                _ => {}
            }
        }
        self.sync_call();
        let new: Vec<_> = self.frames.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
        for (k, img) in new {
            match self.textures.get_mut(&k) {
                Some(t) => t.set(img, TextureOptions::LINEAR),
                None => drop(self.textures.insert(k, self.ctx.load_texture(format!("{k:?}"), img, TextureOptions::LINEAR))),
            }
        }
    }

    fn on_net(&mut self, e: NetEvent) {
        match e {
            NetEvent::Up => {
                let c = self.creds.clone();
                self.ask(c, Then::Auth);
            }
            NetEvent::Down(why) => {
                self.online = false;
                self.pending.clear();
                if self.state.is_none() && self.busy.is_some() {
                    self.leave_network();
                    self.dead = Some(self.target.clone());
                    self.say(format!("Não consegui conectar: {why}."));
                } else if let Some(c) = &mut self.call {
                    c.link = None; // volta sozinha ao reconectar
                }
            }
            NetEvent::Msg(v) if v["re"].is_u64() => {
                let Some(then) = self.pending.remove(&v["re"].as_u64().unwrap_or(0)) else { return };
                match v["error"].as_str() {
                    Some(e) => self.on_error(then, e),
                    None => self.on_reply(then, &v["data"]),
                }
            }
            NetEvent::Msg(v) => self.on_event(v),
        }
    }

    fn on_error(&mut self, then: Then, e: &str) {
        match then {
            Then::Auth => {
                if self.creds["op"] == "resume" {
                    let t = self.target.clone();
                    self.cfg.networks.retain(|n| n.target != t);
                    self.cfg.save();
                    self.form.link = t.clone();
                    self.form.own = t.is_empty();
                }
                self.leave_network();
            }
            Then::Ticket => self.end_call_local(),
            Then::Sent(ch, text) if self.channel == Some(ch) && self.form.draft.is_empty() => self.form.draft = text,
            _ => {}
        }
        self.say(e);
    }

    fn on_reply(&mut self, then: Then, d: &Value) {
        match then {
            Then::Auth => {
                self.conn = d["conn"].as_u64().unwrap_or(0) as u32;
                self.state = serde_json::from_value(d["state"].clone()).ok();
                let name = self.state.as_ref().map(|s| s.me.name.clone()).unwrap_or_default();
                self.creds = json!({ "op": "resume", "token": d["token"] });
                self.cfg.networks.retain(|n| n.target != self.target);
                self.cfg.networks.insert(0, Saved { target: self.target.clone(), name, token: d["token"].as_str().unwrap_or("").into() });
                self.cfg.save();
                self.online = true;
                self.busy = None;
                self.messages.clear(); // pode ter chegado coisa enquanto estava fora
                self.complete.clear();
                if let Some(c) = self.channel {
                    self.open_channel(c);
                }
                if let Some(ch) = self.call.as_ref().map(|c| c.channel) {
                    self.join_call(ch);
                }
                if let Some(f) = self.add_friend.take() {
                    let known = self.state.as_ref().is_some_and(|s| s.me.name == f || s.friends.iter().any(|x| x.name == f));
                    if !known {
                        self.say(format!("Pedido de amizade enviado para {f}."));
                        self.request(json!({ "op": "friend_add", "name": f }));
                    }
                }
            }
            Then::OpenServer => {
                self.dialog = None;
                self.view = View::Server(d.as_i64().unwrap_or(0));
                self.channel = None;
            }
            Then::OpenChannel { call } => {
                let id = d.as_i64().unwrap_or(0);
                self.view = View::Friends;
                self.open_channel(id);
                if call {
                    self.join_call(id);
                }
            }
            Then::History(ch, older) => {
                let mut list: Vec<Msg> = serde_json::from_value(d.clone()).unwrap_or_default();
                if list.len() < 50 {
                    self.complete.insert(ch);
                }
                let now = self.messages.entry(ch).or_default();
                if older {
                    list.append(now);
                }
                *now = list;
            }
            Then::Ticket => self.start_media(d.as_str().unwrap_or("")),
            Then::Nothing | Then::Sent(..) => {}
        }
    }

    fn on_event(&mut self, v: Value) {
        let ch = v["channel"].as_i64().unwrap_or(0);
        match v["ev"].as_str().unwrap_or("") {
            "sync" => {
                self.state = serde_json::from_value(v["state"].clone()).ok().or(self.state.take());
                let Some(s) = &self.state else { return };
                if matches!(self.view, View::Server(id) if !s.servers.iter().any(|x| x.id == id)) {
                    (self.view, self.channel) = (View::Friends, None);
                }
                let exists = |c: i64| s.dms.iter().any(|d| d.id == c) || s.servers.iter().flat_map(|x| &x.channels).any(|x| x.id == c);
                if self.channel.is_some_and(|c| !exists(c)) {
                    self.channel = None;
                }
                // Conversa excluída: se voltar, o histórico vem de novo do servidor.
                self.messages.retain(|c, _| exists(*c));
                self.unread.retain(|c| exists(*c));
                self.complete.retain(|c| exists(*c));
            }
            // Chave nova confirmada: o que ela assinou agora pode ser aberto.
            "trusted" => {
                if let Some(s) = &mut self.state {
                    let people = s.friends.iter_mut().chain(s.servers.iter_mut().flat_map(|x| &mut x.members)).chain(s.dms.iter_mut().map(|d| &mut d.user));
                    people.filter(|p| Some(p.id) == v["user"].as_i64()).for_each(|p| p.changed = false);
                }
                self.messages.clear();
                self.complete.clear();
                if let Some(c) = self.channel {
                    self.open_channel(c);
                }
            }
            "presence" => {
                let (id, on) = (v["user"].as_i64(), v["on"] == true);
                if let Some(s) = &mut self.state {
                    let people = s.friends.iter_mut().chain(s.servers.iter_mut().flat_map(|x| &mut x.members)).chain(s.dms.iter_mut().map(|d| &mut d.user));
                    people.filter(|p| Some(p.id) == id).for_each(|p| p.on = on);
                }
            }
            "voice" => {
                let peers: Vec<Peer> = serde_json::from_value(v["peers"].clone()).unwrap_or_default();
                if self.ringing.is_some_and(|(c, _)| c == ch) && (peers.is_empty() || peers.iter().any(|p| self.is_me(p.user))) {
                    self.set_ring(None);
                }
                if let Some(s) = &mut self.state {
                    s.voice.insert(ch.to_string(), peers);
                }
            }
            "ring" if self.call.as_ref().is_none_or(|c| c.channel != ch) => self.set_ring(Some((ch, v["from"].as_i64().unwrap_or(0)))),
            "declined" => {
                let alone = self.state.as_ref().is_some_and(|s| s.peers(ch).len() < 2);
                if alone && self.call.as_ref().is_some_and(|c| c.channel == ch) {
                    self.leave_call();
                    self.say("A pessoa não pode atender agora.");
                }
            }
            "voice_out" => {
                self.end_call_local();
                self.say(v["why"].as_str().unwrap_or("Você saiu da chamada."));
            }
            "msg" => {
                if let Ok(m) = serde_json::from_value::<Msg>(v["msg"].clone()) {
                    if self.channel != Some(m.channel) && !self.is_me(m.user) {
                        self.unread.insert(m.channel);
                    }
                    if let Some(l) = self.messages.get_mut(&m.channel) {
                        if l.last().is_none_or(|x| x.id < m.id) {
                            l.push(m);
                        }
                    }
                }
            }
            "msg_gone" => {
                if let Some(l) = self.messages.get_mut(&ch) {
                    l.retain(|m| Some(m.id) != v["id"].as_i64());
                }
            }
            _ => {}
        }
    }

    pub fn is_me(&self, user: i64) -> bool {
        self.state.as_ref().is_some_and(|s| s.me.id == user)
    }

    pub fn set_ring(&mut self, r: Option<(i64, i64)>) {
        self.audio.shared.ringing.store(r.is_some(), Relaxed);
        self.ringing = r;
    }

    // ---- chamadas ----

    fn flags(&self) -> Value {
        let s = &self.audio.shared;
        json!({ "muted": s.muted.load(Relaxed), "deaf": s.deaf.load(Relaxed), "cam": self.shares.contains_key(&CAMERA), "screen": self.shares.contains_key(&SCREEN) })
    }

    pub fn join_call(&mut self, channel: i64) {
        if self.call.as_ref().is_some_and(|c| c.channel != channel) {
            self.end_call_local();
        }
        let epoch = self.tick();
        self.call = Some(Call { channel, epoch, ..Default::default() });
        if !self.audio.errors.is_empty() {
            self.reopen_audio();
        }
        if let Some(e) = self.audio.errors.first().cloned() {
            self.say(format!("{e}. Veja em Ajustes."));
        }
        if self.ringing.is_some_and(|(c, _)| c == channel) {
            self.set_ring(None);
        }
        let mut v = self.flags();
        (v["op"], v["channel"]) = (json!("voice_join"), json!(channel));
        self.ask(v, Then::Ticket);
    }

    fn start_media(&mut self, ticket: &str) {
        if self.ensure_sandbox().is_none() {
            return self.leave_call();
        }
        let (Some(call), Some(sb), Ok(safe)) = (&mut self.call, &self.sandbox, &self.safe) else { return };
        let (sb, epoch, tx, ctx) = (sb.clone(), call.epoch, self.tx.clone(), self.ctx.clone());
        let link = MediaLink::start(
            self.rt.handle(),
            &self.base,
            ticket,
            safe.media(),
            move |from, kind, key, data| {
                // Vazio é o nosso sinal interno de fim; não pode vir da rede.
                if !data.is_empty() {
                    sb.push(from, kind, key, data)
                }
            },
            move || {
                let _ = tx.send(Ev::MediaDown(epoch));
                ctx.request_repaint();
            },
        );
        *self.audio.shared.sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(link.voice.clone());
        // As capturas em andamento passam a enviar pela ligação nova.
        *self.outgoing.lock().unwrap_or_else(|e| e.into_inner()) = Some(link.video.clone());
        call.link = Some(link);
        call.watching.clear();
    }

    fn end_call_local(&mut self) {
        self.shares.clear();
        self.call = None;
        *self.outgoing.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.audio.shared.sink.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.audio.shared.forget(|_, _| false);
        if self.preview.is_none() {
            self.sandbox = None;
        }
        self.frames.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.textures.retain(|k, _| k.0 == PREVIEW);
        self.form.fullscreen = false;
    }

    pub fn leave_call(&mut self) {
        self.request(json!({ "op": "voice_leave" }));
        self.end_call_local();
    }

    fn ensure_sandbox(&mut self) -> Option<Arc<Sandbox>> {
        if self.sandbox.is_none() {
            let (frames, sh, ctx) = (self.frames.clone(), self.audio.shared.clone(), self.ctx.clone());
            match Sandbox::start(move |from, kind, d| match d {
                Decoded::Audio(pcm) => sh.play((from, kind), &pcm),
                Decoded::Video { w, h, nv12 } => {
                    if let Some(img) = to_image(w, h, &nv12) {
                        frames.lock().unwrap_or_else(|e| e.into_inner()).insert((from, kind), img);
                        ctx.request_repaint();
                    }
                }
            }) {
                Ok(s) => self.sandbox = Some(Arc::new(s)),
                Err(e) => self.say(e),
            }
        }
        self.sandbox.clone()
    }

    /// Ajusta o que assistimos e os volumes ao que a sala tem agora.
    fn sync_call(&mut self) {
        let (Some(call), Some(st)) = (&mut self.call, &self.state) else { return };
        let peers = st.peers(call.channel).to_vec();
        let live: HashSet<Key> = peers.iter().flat_map(|p| [(p.cam, (p.conn, CAMERA)), (p.screen, (p.conn, SCREEN))]).filter(|(on, _)| *on).map(|(_, k)| k).collect();
        call.hidden.retain(|k| live.contains(k));
        if call.focus.is_some_and(|k| !live.contains(&k)) {
            (call.focus, self.form.fullscreen) = (None, false);
        }
        if let Some(link) = &call.link {
            let want: HashSet<Key> = live.iter().filter(|k| k.0 != self.conn && !call.hidden.contains(k)).copied().collect();
            for k in want.difference(&call.watching) {
                link.watch(k.0, k.1, true);
            }
            for k in call.watching.difference(&want) {
                link.watch(k.0, k.1, false);
                if let Some(sb) = &self.sandbox {
                    sb.end(k.0, k.1);
                }
            }
            call.watching = want;
        }
        let hidden = &call.hidden;
        self.textures.retain(|k, _| k.0 == PREVIEW || (live.contains(k) && !hidden.contains(k)));
        self.audio.shared.forget(|c, k| (c, k) == audio::SELF_TEST || peers.iter().any(|p| p.conn == c && (k == 0 || p.screen)));
        for p in &peers {
            let v = self.volumes.get(&p.user).copied().unwrap_or(1.0);
            self.audio.shared.set_volume((p.conn, 0), v);
            self.audio.shared.set_volume((p.conn, 3), v);
        }
    }

    pub fn push_flags(&mut self) {
        if self.call.is_some() {
            let mut v = self.flags();
            v["op"] = json!("voice_state");
            self.request(v);
        }
    }

    pub fn toggle_mute(&mut self) {
        let s = &self.audio.shared;
        let muted = !(s.muted.load(Relaxed) || s.deaf.load(Relaxed));
        s.muted.store(muted, Relaxed);
        s.deaf.store(false, Relaxed);
        self.push_flags();
    }
    pub fn toggle_deaf(&mut self) {
        self.audio.shared.deaf.fetch_xor(true, Relaxed);
        self.push_flags();
    }

    // ---- transmitir ----

    pub fn load_sources(&mut self) {
        if !self.loading_sources {
            self.loading_sources = true;
            let send = self.sender();
            std::thread::spawn(move || send(Ev::Sources(capture::list_sources())));
        }
    }

    fn share_mut(&mut self, kind: u8, id: u64) -> Option<&mut Share> {
        let s = if kind == 0 { self.preview.as_mut() } else { self.shares.get_mut(&kind) };
        s.filter(|s| s.id == id)
    }

    /// `kind` 0 é o teste de câmera, que não sai deste computador.
    fn start_capture(&mut self, kind: u8, cfg: Value) -> Option<Share> {
        let (sb, id, send) = (self.ensure_sandbox()?, self.tick(), self.sender());
        let out = self.outgoing.clone();
        let me = if kind == 0 { (PREVIEW, CAMERA) } else { (self.conn, kind) };
        let wait_key = std::cell::Cell::new(true);
        let r = Capture::start(&cfg, move |p| match p {
            Packet::Video { key, ms, data } => {
                if kind != 0 && (key || !wait_key.get()) {
                    // Internet de envio lenta: pula até o próximo quadro-chave em vez de atrasar.
                    let sent = out.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.try_send(frame(kind, key, ms, &data)).is_ok());
                    wait_key.set(!sent);
                }
                sb.push(me.0, me.1, key, data);
            }
            Packet::Audio { ms, data } => {
                if let Some(t) = out.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    let _ = t.try_send(frame(3, true, ms, &data));
                }
            }
            Packet::Info(i) => send(Ev::Cap(kind, id, i)),
            Packet::End => send(Ev::CapEnd(kind, id)),
        });
        match r {
            Ok(c) => Some(Share { _cap: c, id, info: "iniciando…".into() }),
            Err(e) => {
                self.say(e);
                None
            }
        }
    }

    pub fn share_screen(&mut self) {
        let c = &self.cfg;
        let v = json!({
            "kind": self.form.share_kind, "id": self.form.share_id, "audio": self.form.share_audio,
            "w": c.height * 64 / 27, "h": c.height, "fps": c.fps, "bitrate": c.bitrate, "encoder": c.encoder,
        });
        self.shares.remove(&SCREEN);
        if let Some(s) = self.start_capture(SCREEN, v) {
            self.shares.insert(SCREEN, s);
            self.dialog = None;
            self.cfg.save();
        }
        self.push_flags();
    }

    fn camera_cfg(&mut self) -> Option<Value> {
        if self.cfg.camera.is_empty() {
            self.dialog = Some(Dialog::Settings);
            self.load_sources();
            self.say("Escolha sua câmera em Ajustes.");
            return None;
        }
        Some(json!({ "kind": "camera", "id": self.cfg.camera, "w": 1280, "h": 720, "fps": 30, "bitrate": 2000, "encoder": self.cfg.encoder }))
    }

    pub fn toggle_camera(&mut self) {
        if self.shares.contains_key(&CAMERA) {
            return self.stop_share(CAMERA);
        }
        self.stop_preview(); // a câmera só abre em um lugar por vez
        if let Some(s) = self.camera_cfg().and_then(|c| self.start_capture(CAMERA, c)) {
            self.shares.insert(CAMERA, s);
            self.push_flags();
        }
    }

    pub fn start_preview(&mut self) {
        self.preview = self.camera_cfg().and_then(|c| self.start_capture(0, c));
    }

    pub fn stop_preview(&mut self) {
        if self.preview.take().is_some() {
            self.textures.remove(&(PREVIEW, CAMERA));
            match &self.sandbox {
                Some(s) if self.call.is_some() => s.end(PREVIEW, CAMERA),
                _ => self.sandbox = None,
            }
        }
    }

    pub fn stop_share(&mut self, kind: u8) {
        if self.shares.remove(&kind).is_some() {
            if let Some(s) = &self.sandbox {
                s.end(self.conn, kind);
            }
            self.push_flags();
        }
    }

    // ---- aparelhos ----

    pub fn apply_audio(&mut self) {
        let s = &self.audio.shared;
        s.in_gain.set(self.cfg.in_gain);
        s.out_gain.set(self.cfg.out_gain);
        s.denoise.store(self.cfg.denoise, Relaxed);
    }

    pub fn reopen_audio(&mut self) {
        self.audio = Audio::open(self.audio.shared.clone(), &self.cfg.input, &self.cfg.output);
        self.devices = audio::devices();
    }

    pub fn call_name(&self) -> String {
        match (&self.call, &self.state) {
            (Some(c), Some(s)) => s.channel_name(c.channel),
            _ => String::new(),
        }
    }
}

fn to_image(w: u32, h: u32, nv12: &[u8]) -> Option<ColorImage> {
    let (y, uv) = nv12.split_at((w * h) as usize);
    let img = yuv::YuvBiPlanarImage { y_plane: y, y_stride: w, uv_plane: uv, uv_stride: w, width: w, height: h };
    let mut px = vec![Color32::BLACK; (w * h) as usize];
    let out: &mut [u8] = bytemuck::cast_slice_mut(&mut px);
    yuv::yuv_nv12_to_rgba(&img, out, w * 4, yuv::YuvRange::Limited, yuv::YuvStandardMatrix::Bt709, yuv::YuvConversionMode::Balanced).ok()?;
    Some(ColorImage::new([w as usize, h as usize], px))
}
