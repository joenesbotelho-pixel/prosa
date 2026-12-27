//! Decodificador isolado. Abre os pacotes de áudio e vídeo que vêm de outras pessoas
//! dentro de um AppContainer (veja `app/src/sandbox.rs`), sem acesso a arquivos nem rede.
//!
//! Entrada: u32 tamanho, u32 origem, u8 tipo, u8 é-quadro-chave, dados.
//! Saída:   u32 tamanho, u32 origem, u8 tipo, dados.
//! Tipos 0 (voz) e 3 (som da tela) saem como f32 estéreo a 48 kHz; 1 (câmera) e
//! 2 (tela) saem como u32 largura, u32 altura e NV12. Pacote vazio encerra a origem.
mod h264;

use opusic_c::{Channels, Decoder, SampleRate};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Mutex;

const MAX_PACKET: usize = 8 << 20;
static OUT: Mutex<()> = Mutex::new(());

fn emit(from: u32, kind: u8, parts: &[&[u8]]) {
    let _one_at_a_time = OUT.lock();
    let mut out = std::io::stdout().lock();
    let n: usize = parts.iter().map(|p| p.len()).sum();
    let mut head = (n as u32).to_le_bytes().to_vec();
    head.extend(from.to_le_bytes());
    head.push(kind);
    let ok = out.write_all(&head).is_ok() && parts.iter().all(|p| out.write_all(p).is_ok()) && out.flush().is_ok();
    if !ok {
        std::process::exit(0);
    }
}

fn audio(from: u32, kind: u8, rx: Receiver<(bool, Vec<u8>)>) {
    let Ok(mut dec) = Decoder::new(Channels::Stereo, SampleRate::Hz48000) else { return };
    let mut pcm = [0f32; 5760 * 2]; // 120 ms, o máximo do Opus
    for (_, data) in rx {
        if let Ok(n) = dec.decode_float_to_slice(&data, &mut pcm, false) {
            let bytes: Vec<u8> = pcm[..n * 2].iter().flat_map(|s| s.to_le_bytes()).collect();
            emit(from, kind, &[&bytes]);
        }
    }
}

fn video(from: u32, kind: u8, rx: Receiver<(bool, Vec<u8>)>) {
    let mut dec = match h264::H264::new() {
        Ok(d) => d,
        Err(e) => return eprintln!("decodificador H.264: {e}"),
    };
    let mut broken = false;
    for (key, data) in rx {
        // Depois de um erro, os quadros seguintes dependem do que se perdeu.
        if broken && !key {
            continue;
        }
        let r = dec.decode(&data, |w, h, nv12| emit(from, kind, &[&w.to_le_bytes(), &h.to_le_bytes(), nv12]));
        broken = r.is_err();
        if let Err(e) = r {
            eprintln!("quadro inválido: {e}");
        }
    }
}

/// Tenta sair da caixa de areia. Usado nos testes para conferir o isolamento.
fn probe(file: &str) {
    use std::net::{TcpStream, ToSocketAddrs};
    let net = ["127.0.0.1:7700", "1.1.1.1:443"].iter().any(|a| {
        a.to_socket_addrs().ok().and_then(|mut i| i.next()).is_some_and(|a| TcpStream::connect_timeout(&a, std::time::Duration::from_secs(2)).is_ok())
    });
    println!("arquivo={} rede={} processo={}", std::fs::read(file).is_ok(), net, std::process::Command::new("cmd").arg("/c").spawn().is_ok());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "probe") {
        return probe(args.get(2).map_or("", String::as_str));
    }
    struct Stream {
        tx: SyncSender<(bool, Vec<u8>)>,
        wait_key: bool,
    }
    let mut streams: HashMap<(u32, u8), Stream> = HashMap::new();
    let mut input = std::io::stdin().lock();
    let mut head = [0u8; 10];
    while input.read_exact(&mut head).is_ok() {
        let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let from = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let (kind, key) = (head[8], head[9] == 1);
        if n > MAX_PACKET || kind > 3 {
            break;
        }
        let mut data = vec![0u8; n];
        if input.read_exact(&mut data).is_err() {
            break;
        }
        if n == 0 {
            streams.remove(&(from, kind));
            continue;
        }
        let is_video = matches!(kind, 1 | 2);
        let s = streams.entry((from, kind)).or_insert_with(|| {
            let (tx, rx) = sync_channel(60);
            std::thread::spawn(move || if is_video { video(from, kind, rx) } else { audio(from, kind, rx) });
            Stream { tx, wait_key: is_video }
        });
        if s.wait_key && !key {
            continue;
        }
        // Se a máquina não acompanha, pula para o próximo quadro-chave.
        s.wait_key = s.tx.try_send((key, data)).is_err() && is_video;
    }
}
