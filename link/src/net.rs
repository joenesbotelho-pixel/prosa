//! Ligações com o servidor: uma de controle (JSON) e, em chamada, uma para voz e outra para vídeo.
use crate::safe::{MediaKeys, Out, Safe};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{channel, unbounded_channel, Sender, UnboundedSender};
use tokio::task::JoinHandle;
use tokio_tungstenite::{connect_async, tungstenite::Message};

const DEAD: Duration = Duration::from_secs(60);

pub enum NetEvent {
    Up,
    Down(String),
    Msg(Value),
}

pub struct Net {
    tx: UnboundedSender<Value>,
    task: JoinHandle<()>,
}

impl Net {
    /// Conecta e reconecta sozinho até ser descartado. Tudo passa pelo cofre `safe`.
    pub fn start(rt: &Handle, base: String, safe: Safe, on: impl Fn(NetEvent) + Send + 'static) -> Net {
        let (tx, mut rx) = unbounded_channel::<Value>();
        let task = rt.spawn(async move {
            loop {
                let why = match tokio::time::timeout(Duration::from_secs(15), connect_async(format!("{base}/ws"))).await {
                    Err(_) => "tempo esgotado".to_string(),
                    Ok(Err(e)) => e.to_string(),
                    Ok(Ok((ws, _))) => {
                        let (mut sink, mut stream) = ws.split();
                        while rx.try_recv().is_ok() {} // pedidos feitos sem conexão já não valem
                        on(NetEvent::Up);
                        loop {
                            tokio::select! {
                                m = rx.recv() => match m {
                                    Some(mut m) => {
                                        let id = m["id"].clone();
                                        let go = match safe.outgoing(&mut m) {
                                            Ok(Out::Send) => Some(m),
                                            Ok(Out::Local { back, more }) => {
                                                on(NetEvent::Msg(back));
                                                more
                                            }
                                            Err(e) => {
                                                on(NetEvent::Msg(json!({ "re": id, "error": e })));
                                                None
                                            }
                                        };
                                        if let Some(m) = go {
                                            if sink.send(Message::text(m.to_string())).await.is_err() { break }
                                        }
                                    }
                                    None => return,
                                },
                                m = tokio::time::timeout(DEAD, stream.next()) => match m {
                                    Ok(Some(Ok(Message::Text(t)))) => if let Ok(mut v) = serde_json::from_str(&t) {
                                        let more = safe.incoming(&mut v);
                                        on(NetEvent::Msg(v));
                                        if let Some(m) = more {
                                            if sink.send(Message::text(m.to_string())).await.is_err() { break }
                                        }
                                    },
                                    Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => break,
                                    _ => {}
                                },
                            }
                        }
                        "conexão perdida".into()
                    }
                };
                on(NetEvent::Down(why));
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
        Net { tx, task }
    }

    pub fn send(&self, v: &Value) {
        let _ = self.tx.send(v.clone());
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct MediaLink {
    pub voice: Sender<Vec<u8>>,
    pub video: Sender<Vec<u8>>,
    text: UnboundedSender<String>,
    tasks: [JoinHandle<()>; 2],
}

/// Pacote como o servidor espera (veja `server/src/media.rs`).
pub fn frame(kind: u8, key: bool, ms: u32, data: &[u8]) -> Vec<u8> {
    let mut b = vec![kind, key as u8];
    b.extend(ms.to_le_bytes());
    b.extend_from_slice(data);
    b
}

impl MediaLink {
    /// Cifra e abre os pacotes com `keys`. `on(origem, tipo, é_quadro_chave, dados)`; `down` avisa que a ligação caiu.
    pub fn start(
        rt: &Handle,
        base: &str,
        ticket: &str,
        keys: Arc<MediaKeys>,
        on: impl Fn(u32, u8, bool, Vec<u8>) + Send + Clone + 'static,
        down: impl Fn() + Send + Clone + 'static,
    ) -> MediaLink {
        let (text, text_rx) = unbounded_channel::<String>();
        // Só o vídeo recebe pedidos de texto (quem assistir).
        let no_text = unbounded_channel::<String>().1;
        let lane = |name: &'static str, size: usize, mut texts: tokio::sync::mpsc::UnboundedReceiver<String>| {
            let (tx, mut rx) = channel::<Vec<u8>>(size);
            let (url, hello) = (format!("{base}/media"), json!({ "ticket": ticket, "lane": name }).to_string());
            let (on, down, keys) = (on.clone(), down.clone(), keys.clone());
            let task = rt.spawn(async move {
                if let Ok((ws, _)) = connect_async(url).await {
                    let (mut sink, mut stream) = ws.split();
                    let mut ok = sink.send(Message::text(hello)).await.is_ok();
                    while ok {
                        tokio::select! {
                            Some(t) = texts.recv() => ok = sink.send(Message::text(t)).await.is_ok(),
                            m = rx.recv() => match m {
                                Some(m) => if let Some(m) = keys.seal(&m) { ok = sink.send(Message::binary(m)).await.is_ok() },
                                None => return,
                            },
                            m = tokio::time::timeout(DEAD, stream.next()) => match m {
                                Ok(Some(Ok(Message::Binary(b)))) if b.len() >= 10 => {
                                    let from = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                                    if let Some(data) = keys.open(from, &b[4..10], &b[10..]) {
                                        on(from, b[4], b[5] == 1, data);
                                    }
                                }
                                Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => ok = false,
                                _ => {}
                            },
                        }
                    }
                }
                down();
            });
            (tx, task)
        };
        let (voice, a) = lane("voice", 50, no_text);
        let (video, b) = lane("video", 60, text_rx);
        MediaLink { voice, video, text, tasks: [a, b] }
    }

    pub fn watch(&self, conn: u32, kind: u8, on: bool) {
        let _ = self.text.send(json!({ "watch": conn, "kind": kind, "on": on }).to_string());
    }
}

impl Drop for MediaLink {
    fn drop(&mut self) {
        self.tasks.iter().for_each(|t| t.abort());
    }
}
