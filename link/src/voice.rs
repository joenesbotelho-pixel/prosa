//! A parte da voz que não depende do aparelho: redução de ruído (RNNoise, a mesma do OBS), Opus e mixagem.
use nnnoiseless::DenoiseState;
use opusic_c::{Application, Bitrate, Channels, Encoder, SampleRate};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::mpsc::Sender;

/// Origem reservada para ouvir o próprio microfone no teste.
pub const SELF_TEST: (u32, u8) = (0, 0);
const START_AT: usize = 48 * 60; // 60 ms de folga antes de começar a tocar
const MAX_QUEUE: usize = 48 * 300;

#[derive(Default)]
pub struct Level(AtomicU32);
impl Level {
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed)
    }
}

pub struct Source {
    queue: VecDeque<[f32; 2]>,
    playing: bool,
    volume: f32,
    level: f32,
}

#[derive(Default)]
pub struct Shared {
    pub muted: AtomicBool,
    pub deaf: AtomicBool,
    pub denoise: AtomicBool,
    pub listen_self: AtomicBool,
    pub ringing: AtomicBool,
    pub in_gain: Level,
    pub out_gain: Level,
    pub mic: Level,
    pub sink: Mutex<Option<Sender<Vec<u8>>>>,
    mixer: Mutex<HashMap<(u32, u8), Source>>,
}

impl Shared {
    pub fn mixer(&self) -> MutexGuard<'_, HashMap<(u32, u8), Source>> {
        self.mixer.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn play(&self, key: (u32, u8), pcm: &[[f32; 2]]) {
        let mut m = self.mixer();
        let s = m.entry(key).or_insert(Source { queue: VecDeque::new(), playing: false, volume: 1.0, level: 0.0 });
        s.queue.extend(pcm);
        if s.queue.len() > MAX_QUEUE {
            // Atraso acumulado: volta para perto do presente.
            let extra = s.queue.len() - START_AT;
            s.queue.drain(..extra);
        }
        let peak = pcm.iter().fold(0f32, |a, f| a.max(f[0].abs()).max(f[1].abs()));
        s.level = peak.max(s.level * 0.8);
    }

    pub fn set_volume(&self, key: (u32, u8), v: f32) {
        if let Some(s) = self.mixer().get_mut(&key) {
            s.volume = v;
        }
    }

    pub fn level(&self, key: (u32, u8)) -> f32 {
        self.mixer().get(&key).map_or(0.0, |s| if s.playing { s.level } else { 0.0 })
    }

    pub fn forget(&self, keep: impl Fn(u32, u8) -> bool) {
        self.mixer().retain(|(c, k), _| keep(*c, *k));
    }

    /// Próxima amostra somada de todo mundo.
    pub fn mix(m: &mut HashMap<(u32, u8), Source>) -> [f32; 2] {
        let mut out = [0f32; 2];
        for s in m.values_mut() {
            s.playing = if s.playing { !s.queue.is_empty() } else { s.queue.len() >= START_AT };
            if let (true, Some(f)) = (s.playing, if s.playing { s.queue.pop_front() } else { None }) {
                out[0] += f[0] * s.volume;
                out[1] += f[1] * s.volume;
            }
        }
        out
    }
}

/// Conversão linear de taxa, para aparelhos que não trabalham em 48 kHz.
pub struct Resampler {
    step: f64,
    pos: f64,
    a: [f32; 2],
    b: [f32; 2],
}
impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Resampler { step: from as f64 / to as f64, pos: 1.0, a: [0.0; 2], b: [0.0; 2] }
    }
    /// Próxima amostra na taxa de saída; `None` se a entrada acabou.
    pub fn next(&mut self, mut pull: impl FnMut() -> Option<[f32; 2]>) -> Option<[f32; 2]> {
        while self.pos >= 1.0 {
            self.a = self.b;
            self.b = pull()?;
            self.pos -= 1.0;
        }
        let t = self.pos as f32;
        self.pos += self.step;
        Some([self.a[0] + (self.b[0] - self.a[0]) * t, self.a[1] + (self.b[1] - self.a[1]) * t])
    }
}

/// Do microfone (mono, na taxa do aparelho) para pacotes de voz em `Shared::sink`.
pub fn encode_loop(sh: Arc<Shared>, rx: Receiver<Vec<f32>>, rate: u32) {
    let Ok(mut enc) = Encoder::new(Channels::Mono, SampleRate::Hz48000, Application::Voip) else { return };
    let _ = enc.set_bitrate(Bitrate::Value(48_000));
    let mut rs = Resampler::new(rate, 48_000);
    let mut dn = DenoiseState::new();
    let (mut input, mut pcm) = (VecDeque::<f32>::new(), Vec::<f32>::with_capacity(960));
    let mut chunk = Vec::with_capacity(480);
    let mut packet = [0u8; 1500];
    for block in rx {
        input.extend(block);
        while let Some(s) = rs.next(|| input.pop_front().map(|x| [x, x])) {
            chunk.push(s[0]);
            if chunk.len() < 480 {
                continue;
            }
            if sh.denoise.load(Relaxed) {
                // O RNNoise trabalha na escala de 16 bits.
                let scaled: Vec<f32> = chunk.iter().map(|x| x * 32767.0).collect();
                let mut clean = [0f32; 480];
                dn.process_frame(&mut clean, &scaled);
                chunk.iter_mut().zip(clean).for_each(|(c, x)| *c = x / 32767.0);
            }
            let g = sh.in_gain.get();
            pcm.extend(chunk.drain(..).map(|x| (x * g).clamp(-1.0, 1.0)));
            if pcm.len() < 960 {
                continue;
            }
            let peak = pcm.iter().fold(0f32, |a, x| a.max(x.abs()));
            sh.mic.set(peak.max(sh.mic.get() * 0.8));
            if sh.listen_self.load(Relaxed) {
                sh.play(SELF_TEST, &pcm.iter().map(|x| [*x, *x]).collect::<Vec<_>>());
            }
            if !sh.muted.load(Relaxed) && !sh.deaf.load(Relaxed) {
                if let (Some(tx), Ok(n)) = (sh.sink.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), enc.encode_float_to_slice(&pcm, &mut packet)) {
                    let _ = tx.try_send(crate::net::frame(0, true, 0, &packet[..n]));
                }
            }
            pcm.clear();
        }
    }
}
