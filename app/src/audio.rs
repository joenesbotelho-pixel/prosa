//! Microfone e fone do Windows. O tratamento da voz fica em `link/src/voice.rs`.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
pub use prosa_link::voice::{Shared, SELF_TEST};
use prosa_link::voice::{encode_loop, Resampler};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::sync_channel;
use std::sync::Arc;

pub struct Audio {
    pub shared: Arc<Shared>,
    _streams: [Option<cpal::Stream>; 2],
    pub errors: Vec<String>,
}

fn name(d: &cpal::Device) -> String {
    d.description().map(|d| d.name().to_string()).unwrap_or_default()
}

pub fn devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let ins = host.input_devices().map(|l| l.map(|d| name(&d)).collect()).unwrap_or_default();
    let outs = host.output_devices().map(|l| l.map(|d| name(&d)).collect()).unwrap_or_default();
    (ins, outs)
}

impl Audio {
    /// Abre os aparelhos pelo nome; vazio ou ausente usa o padrão do Windows.
    pub fn open(shared: Arc<Shared>, input: &str, output: &str) -> Audio {
        let mut errors = vec![];
        let mut keep = |what: &str, r: Result<cpal::Stream, String>| r.map_err(|e| errors.push(format!("{what}: {e}"))).ok();
        let streams = [keep("Microfone", open_input(&shared, input)), keep("Fone", open_output(&shared, output))];
        Audio { shared, _streams: streams, errors }
    }
}

fn open_input(sh: &Arc<Shared>, want: &str) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host.input_devices().ok().and_then(|mut l| l.find(|d| !want.is_empty() && name(d) == want)).or_else(|| host.default_input_device()).ok_or("nenhum encontrado")?;
    let cfg = dev.default_input_config().map_err(|e| e.to_string())?.config();
    let (ch, rate) = (cfg.channels.max(1) as usize, cfg.sample_rate);
    let (tx, rx) = sync_channel::<Vec<f32>>(64);
    let shared = sh.clone();
    std::thread::spawn(move || encode_loop(shared, rx, rate));
    let stream = dev
        .build_input_stream::<f32, _, _>(
            cfg,
            move |data, _| {
                let _ = tx.try_send(data.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect());
            },
            |e| eprintln!("microfone: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_output(sh: &Arc<Shared>, want: &str) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host.output_devices().ok().and_then(|mut l| l.find(|d| !want.is_empty() && name(d) == want)).or_else(|| host.default_output_device()).ok_or("nenhum encontrado")?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?.config();
    let (ch, rate) = (cfg.channels.max(1) as usize, cfg.sample_rate);
    let mut rs = Resampler::new(48_000, rate);
    let (sh, mut t) = (sh.clone(), 0u64);
    let stream = dev
        .build_output_stream::<f32, _, _>(
            cfg,
            move |data: &mut [f32], _| {
                let (deaf, gain, ring) = (sh.deaf.load(Relaxed), sh.out_gain.get(), sh.ringing.load(Relaxed));
                let mut m = sh.mixer();
                for f in data.chunks_exact_mut(ch) {
                    let mut s = rs.next(|| Some(Shared::mix(&mut m))).unwrap_or_default();
                    if deaf {
                        s = [0.0; 2];
                    }
                    if ring {
                        let x = chime(t as f32 / rate as f32);
                        s = [s[0] + x, s[1] + x];
                    }
                    t += 1;
                    let s = s.map(|x| (x * gain).clamp(-1.0, 1.0));
                    match f {
                        [one] => *one = (s[0] + s[1]) / 2.0,
                        [l, r, rest @ ..] => {
                            (*l, *r) = (s[0], s[1]);
                            rest.fill(0.0);
                        }
                        _ => {}
                    }
                }
            },
            |e| eprintln!("fone: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Toque de chamada: três notas curtas a cada dois segundos.
fn chime(t: f32) -> f32 {
    let t = t % 2.0;
    let Some(hz) = [392.0, 523.25, 440.0].get((t / 0.18) as usize) else { return 0.0 };
    let local = t % 0.18;
    (local * hz * std::f32::consts::TAU).sin() * (1.0 - local / 0.18) * 0.18
}
