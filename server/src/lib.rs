//! Servidor do Prosa: contas, amigos, servidores, mensagens e retransmissão das chamadas.
mod core;
pub mod media;

use crate::core::{Core, Tx};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::serve::ListenerExt;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Notify};

pub type Res = Result<Value, String>;

const MAX_AUTH_TRIES: u32 = 20;
const AUTH_WINDOW: Duration = Duration::from_secs(600);

struct App {
    core: Mutex<Core>,
    tries: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl App {
    fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Conta uma tentativa de entrada; falha se o IP passou do limite.
    fn count_try(&self, ip: IpAddr) -> Result<(), String> {
        let mut t = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        t.retain(|_, (_, since)| since.elapsed() < AUTH_WINDOW);
        let e = t.entry(ip).or_insert((0, Instant::now()));
        if e.0 >= MAX_AUTH_TRIES {
            return Err("Muitas tentativas. Espere alguns minutos.".into());
        }
        e.0 += 1;
        Ok(())
    }

    /// Devolve (id do usuário, token de sessão).
    fn authenticate(&self, ip: IpAddr, op: &str, v: &Value) -> Result<(i64, String), String> {
        let s = |k: &str| v[k].as_str().unwrap_or("");
        let card = s("card");
        if matches!(op, "resume" | "enter") && (card.len() != 128 || !card.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("Atualize o Prosa para entrar: esta rede usa cifra de ponta a ponta.".into());
        }
        let (user, token) = match op {
            "resume" => {
                let user = self.core().session_user(s("token")).ok_or("Sessão expirada. Entre de novo.")?;
                (user, s("token").to_string())
            }
            // Sem senha: o nome é de quem tem uma sessão aberta com ele, até sair da conta.
            "enter" => {
                let name = s("name").trim();
                let n = name.chars().count();
                if !(2..=24).contains(&n) || !name.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c)) {
                    return Err("O nome precisa ter de 2 a 24 letras, números, ponto, _ ou -.".into());
                }
                self.count_try(ip)?;
                let c = self.core();
                let user = c.claim_user(name)?;
                (user, c.new_session(user)?)
            }
            _ => return Err("Entre na sua conta primeiro.".into()),
        };
        self.core().set_card(user, card)?;
        Ok((user, token))
    }
}

pub async fn serve(listener: tokio::net::TcpListener, db: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let app = Arc::new(App {
        core: Mutex::new(Core::open(db)?),
        tries: Mutex::new(HashMap::new()),
    });
    let router = axum::Router::new()
        .route("/", get(|| async { "Servidor do Prosa no ar. Abra o aplicativo para entrar." }))
        .route("/ws", get(upgrade))
        .route("/media", get(upgrade_media))
        .with_state(app);
    // Sem o algoritmo de Nagle, que seguraria os pacotes pequenos de voz.
    let listener = listener.tap_io(|io| drop(io.set_nodelay(true)));
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

async fn upgrade(ws: WebSocketUpgrade, ConnectInfo(a): ConnectInfo<SocketAddr>, State(app): State<Arc<App>>) -> impl IntoResponse {
    ws.max_message_size(256 * 1024).on_upgrade(move |s| client(app, s, a.ip()))
}

async fn client(app: Arc<App>, socket: WebSocket, ip: IpAddr) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<String>(1024);
    let kill = Arc::new(Notify::new());

    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        loop {
            let msg = tokio::select! {
                m = rx.recv() => match m { Some(m) => Message::Text(m.into()), None => break },
                _ = ping.tick() => Message::Ping(Default::default()),
            };
            if sink.send(msg).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    let mut me: Option<(u64, i64)> = None;
    // Balde de fichas: tolera a rajada de sinalização ao entrar numa chamada.
    let (mut tokens, mut last) = (400f64, Instant::now());

    loop {
        let msg = tokio::select! {
            _ = kill.notified() => break,
            m = tokio::time::timeout(Duration::from_secs(60), stream.next()) => match m {
                Ok(Some(Ok(m))) => m,
                _ => break,
            },
        };
        let text = match msg {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };
        tokens = (tokens + last.elapsed().as_secs_f64() * 100.0).min(400.0) - 1.0;
        last = Instant::now();
        if tokens < 0.0 {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(&text) else { break };
        let op = v["op"].as_str().unwrap_or("").to_string();

        let result: Res = match me {
            Some((conn, user)) => tokio::task::block_in_place(|| app.core().op(conn, user, &op, &v)),
            None => {
                let r = tokio::task::block_in_place(|| app.authenticate(ip, &op, &v));
                r.map(|(user, token)| {
                    let mut c = app.core();
                    let conn = c.connect(user, Tx { tx: tx.clone(), kill: kill.clone() });
                    me = Some((conn, user));
                    json!({ "token": token, "conn": conn, "state": c.snapshot(user) })
                })
            }
        };
        let reply = match result {
            Ok(data) => json!({ "re": v["id"], "data": data }),
            Err(e) => json!({ "re": v["id"], "error": e }),
        };
        if tx.send(reply.to_string()).await.is_err() {
            break;
        }
    }
    if let Some((conn, _)) = me {
        app.core().disconnect(conn);
    }
    drop(tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

async fn upgrade_media(ws: WebSocketUpgrade, State(app): State<Arc<App>>) -> impl IntoResponse {
    ws.max_message_size(8 << 20).max_frame_size(8 << 20).on_upgrade(move |s| media_client(app, s))
}

async fn media_client(app: Arc<App>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    // A primeira mensagem apresenta o bilhete que voice_join entregou.
    let Ok(Some(Ok(Message::Text(hello)))) = tokio::time::timeout(Duration::from_secs(10), stream.next()).await else { return };
    let Ok(v) = serde_json::from_str::<Value>(&hello) else { return };
    let Some(lane) = media::LANES.iter().position(|l| v["lane"] == *l) else { return };
    let media = app.core().media.clone();
    let lock = || media.lock().unwrap_or_else(|e| e.into_inner());

    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(if lane == 0 { 50 } else { 90 });
    let kill = Arc::new(Notify::new());
    let Some(conn) = lock().attach(v["ticket"].as_str().unwrap_or(""), lane, media::Lane { tx, kill: kill.clone() }) else { return };

    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        loop {
            let msg = tokio::select! {
                m = rx.recv() => match m { Some(m) => Message::Binary(m.into()), None => break },
                _ = ping.tick() => Message::Ping(Default::default()),
            };
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });
    loop {
        let msg = tokio::select! {
            _ = kill.notified() => break,
            m = tokio::time::timeout(Duration::from_secs(60), stream.next()) => m,
        };
        match msg {
            Ok(Some(Ok(Message::Binary(b)))) => {
                // Cada conexão só aceita o que é dela.
                if b.first().is_some_and(|k| (*k == media::VOICE) == (lane == 0)) {
                    lock().relay(conn, &b);
                }
            }
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(&t).unwrap_or_default();
                if let (Some(from), Some(kind)) = (v["watch"].as_u64(), v["kind"].as_u64()) {
                    lock().watch(conn, from, kind as u8, v["on"] == true);
                }
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => break,
            _ => {}
        }
    }
    writer.abort();
}
