//! Conversa com o `prosa-obs`, o processo que captura e codifica com a libobs.
use crate::sandbox::NO_WINDOW;
use serde_json::Value;
use std::io::{BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum Packet {
    Video { key: bool, ms: u32, data: Vec<u8> },
    Audio { ms: u32, data: Vec<u8> },
    /// Tamanho e codificador escolhidos, ou `{"error": ...}`.
    Info(Value),
    End,
}

pub struct Capture {
    child: Option<Child>,
    /// Desligado ao parar: o OBS ainda solta alguns quadros ao encerrar, e eles
    /// não podem se misturar com os de uma transmissão nova.
    live: Arc<AtomicBool>,
}

fn exe() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    me.ancestors()
        .flat_map(|d| [d.join("obs/bin/64bit/prosa-obs.exe"), d.join("runtime/obs/bin/64bit/prosa-obs.exe")])
        .find(|p| p.exists())
        .ok_or_else(|| "Não achei a pasta do OBS ao lado do programa.".into())
}

pub fn list_sources() -> Result<Value, String> {
    let out = Command::new(exe()?).arg("list").creation_flags(NO_WINDOW).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
    // Algum plugin pode escrever antes; o JSON é a última linha.
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().last().and_then(|l| serde_json::from_str(l).ok()).ok_or_else(|| "O OBS não respondeu com a lista de telas.".into())
}

impl Capture {
    pub fn start(cfg: &Value, on: impl Fn(Packet) + Send + 'static) -> Result<Self, String> {
        let log = std::fs::File::create(std::env::temp_dir().join("prosa-obs.log")).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut child = Command::new(exe()?)
            .args(["run", &cfg.to_string()])
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .map_err(|e| format!("Não consegui iniciar o OBS: {e}"))?;
        let out = child.stdout.take().ok_or("sem saída")?;
        let live = Arc::new(AtomicBool::new(true));
        let go = live.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::with_capacity(1 << 20, out);
            let mut h = [0u8; 10];
            while r.read_exact(&mut h).is_ok() {
                let mut data = vec![0u8; u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize];
                if r.read_exact(&mut data).is_err() {
                    break;
                }
                if !go.load(Relaxed) {
                    continue;
                }
                let ms = u32::from_le_bytes([h[6], h[7], h[8], h[9]]);
                on(match h[4] {
                    1 => Packet::Video { key: h[5] == 1, ms, data },
                    2 => Packet::Audio { ms, data },
                    _ => Packet::Info(serde_json::from_slice(&data).unwrap_or_default()),
                });
            }
            on(Packet::End);
        });
        Ok(Capture { child: Some(child), live })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.live.store(false, Relaxed);
        let Some(mut c) = self.child.take() else { return };
        // Fechar a entrada pede para encerrar; se não obedecer, é finalizado.
        drop(c.stdin.take());
        std::thread::spawn(move || {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(5) {
                if !matches!(c.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = c.kill();
            let _ = c.wait();
        });
    }
}
