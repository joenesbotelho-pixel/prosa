//! Dados que vêm do servidor e o que fica salvo no computador.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Deserialize, Clone, Default)]
pub struct Person {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub status: String,
    /// A chave dela mudou desde a última vez; veja `prosa_link::safe`.
    #[serde(default)]
    pub changed: bool,
}

#[derive(Deserialize, Clone)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

#[derive(Deserialize, Clone)]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub owner: i64,
    pub invite: String,
    pub channels: Vec<Channel>,
    pub members: Vec<Person>,
}

#[derive(Deserialize, Clone)]
pub struct Dm {
    pub id: i64,
    pub user: Person,
}

#[derive(Deserialize, Clone)]
pub struct Peer {
    pub conn: u32,
    pub user: i64,
    pub name: String,
    pub muted: bool,
    pub deaf: bool,
    pub cam: bool,
    pub screen: bool,
}

#[derive(Deserialize, Clone, Default)]
pub struct State {
    pub me: Person,
    pub friends: Vec<Person>,
    pub servers: Vec<Server>,
    pub dms: Vec<Dm>,
    pub voice: HashMap<String, Vec<Peer>>,
}

impl State {
    pub fn people(&self) -> impl Iterator<Item = &Person> {
        self.friends.iter().chain(self.servers.iter().flat_map(|s| &s.members)).chain(self.dms.iter().map(|d| &d.user))
    }
    /// Quem deste canal trocou de chave e ainda não foi confirmado.
    pub fn changed(&self, channel: i64) -> Vec<Person> {
        let dm = self.dms.iter().filter(|d| d.id == channel).map(|d| &d.user);
        let server = self.servers.iter().filter(|s| s.channels.iter().any(|c| c.id == channel)).flat_map(|s| &s.members);
        dm.chain(server).filter(|p| p.changed).cloned().collect()
    }
    pub fn peers(&self, channel: i64) -> &[Peer] {
        self.voice.get(&channel.to_string()).map_or(&[], Vec::as_slice)
    }
    pub fn channel_name(&self, id: i64) -> String {
        let dm = self.dms.iter().find(|d| d.id == id).map(|d| d.user.name.clone());
        dm.or_else(|| self.servers.iter().flat_map(|s| &s.channels).find(|c| c.id == id).map(|c| c.name.clone())).unwrap_or_default()
    }
}

#[derive(Deserialize, Clone)]
pub struct Msg {
    pub id: i64,
    pub channel: i64,
    pub user: i64,
    pub name: String,
    pub text: String,
    pub ts: i64,
    /// O que o cofre conferiu: "ok", "plain" (sem cifra) ou "closed" (não abriu).
    #[serde(default)]
    pub seal: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Saved {
    pub target: String,
    pub name: String,
    pub token: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// Chave secreta da rede deste computador, se já criou uma.
    pub key: String,
    pub networks: Vec<Saved>,
    pub input: String,
    pub output: String,
    pub camera: String,
    pub camera_name: String,
    pub in_gain: f32,
    pub out_gain: f32,
    pub denoise: bool,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub encoder: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            key: String::new(),
            networks: vec![],
            input: String::new(),
            output: String::new(),
            camera: String::new(),
            camera_name: String::new(),
            in_gain: 1.0,
            out_gain: 1.0,
            denoise: true,
            height: 1080,
            fps: 60,
            bitrate: 8000,
            encoder: String::new(),
        }
    }
}

/// Pasta de dados; `PROSA_DATA` permite abrir dois apps com contas diferentes.
pub fn data_dir() -> PathBuf {
    let d = std::env::var_os("PROSA_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Prosa"));
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Config {
    pub fn load() -> Config {
        std::fs::read(data_dir().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        let (tmp, file) = (data_dir().join("config.tmp"), data_dir().join("config.json"));
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            // Troca de uma vez, para uma queda de energia não corromper a chave da rede.
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(tmp, file);
            }
        }
    }
}
