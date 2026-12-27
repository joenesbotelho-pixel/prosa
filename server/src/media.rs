//! Retransmissão de voz e vídeo, no modelo do OBS: cada um envia uma vez e o
//! servidor repassa. Os pacotes já chegam codificados e não são abertos aqui.
//!
//! Do cliente: u8 tipo, u8 é-quadro-chave, u32 ms, dados. Para o cliente, o mesmo
//! precedido de u32 com a conexão de origem.
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};

pub const VOICE: u8 = 0;
pub const CAMERA: u8 = 1;
pub const SCREEN: u8 = 2;
pub const SCREEN_AUDIO: u8 = 3;

/// Voz e vídeo usam conexões separadas para um quadro grande não atrasar a fala.
pub const LANES: [&str; 2] = ["voice", "video"];

pub struct Lane {
    pub tx: mpsc::Sender<Vec<u8>>,
    pub kill: Arc<Notify>,
}

struct Member {
    room: i64,
    ticket: String,
    lanes: [Option<Lane>; 2],
    /// Quem e o que assiste; `true` enquanto espera um quadro-chave.
    watch: HashMap<(u64, u8), bool>,
}

#[derive(Default)]
pub struct Media {
    members: HashMap<u64, Member>,
}

impl Media {
    pub fn join(&mut self, conn: u64, room: i64, ticket: String) {
        self.leave(conn);
        self.members.insert(conn, Member { room, ticket, lanes: [None, None], watch: HashMap::new() });
    }

    pub fn leave(&mut self, conn: u64) {
        if let Some(m) = self.members.remove(&conn) {
            m.lanes.into_iter().flatten().for_each(|l| l.kill.notify_one());
        }
        for m in self.members.values_mut() {
            m.watch.retain(|(from, _), _| *from != conn);
        }
    }

    pub fn attach(&mut self, ticket: &str, lane: usize, l: Lane) -> Option<u64> {
        let (conn, m) = self.members.iter_mut().find(|(_, m)| !ticket.is_empty() && m.ticket == ticket)?;
        if let Some(old) = m.lanes[lane].replace(l) {
            old.kill.notify_one();
        }
        Some(*conn)
    }

    pub fn watch(&mut self, conn: u64, from: u64, kind: u8, on: bool) {
        let room = self.members.get(&from).map(|m| m.room);
        if let Some(m) = self.members.get_mut(&conn) {
            if !on {
                m.watch.remove(&(from, kind));
            } else if room == Some(m.room) && matches!(kind, CAMERA | SCREEN) {
                m.watch.insert((from, kind), true);
            }
        }
    }

    pub fn relay(&mut self, from: u64, frame: &[u8]) {
        let (Some(room), [kind, key, _, _, _, _, ..]) = (self.members.get(&from).map(|m| m.room), frame) else { return };
        let mut out = (from as u32).to_le_bytes().to_vec();
        out.extend_from_slice(frame);
        for (conn, m) in &mut self.members {
            if *conn == from || m.room != room {
                continue;
            }
            match *kind {
                // Sem fila: voz atrasada não serve para nada.
                VOICE => {
                    if let Some(l) = &m.lanes[0] {
                        let _ = l.tx.try_send(out.clone());
                    }
                }
                CAMERA | SCREEN => {
                    let (Some(waiting), Some(l)) = (m.watch.get_mut(&(from, *kind)), &m.lanes[1]) else { continue };
                    if !*waiting || *key == 1 {
                        // Internet lenta: descarta até o próximo quadro-chave em vez de acumular atraso.
                        *waiting = l.tx.try_send(out.clone()).is_err();
                    }
                }
                SCREEN_AUDIO => {
                    if let (Some(false), Some(l)) = (m.watch.get(&(from, SCREEN)), &m.lanes[1]) {
                        let _ = l.tx.try_send(out.clone());
                    }
                }
                _ => return,
            }
        }
    }
}
