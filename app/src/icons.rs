//! Ícones Phosphor (MIT, veja `assets/Phosphor-LICENSE.txt`), embutidos como fonte,
//! e a marca do Prosa, desenhada aqui.
use eframe::egui;

#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
pub enum Icon {
    Mic = 0xe326,
    MicOff = 0xe328,
    Phones = 0xe2a6,
    Camera = 0xe4da,
    CameraOff = 0xe4dc,
    Screen = 0xe58a,
    Monitor = 0xe32e,
    Call = 0xe3b8,
    Hangup = 0xe3bc,
    Tune = 0xe434,
    Plus = 0xe3d4,
    People = 0xe68e,
    Chat = 0xe16c,
    Send = 0xe398,
    Text = 0xe2a2,
    Voice = 0xe802,
    Link = 0xe2e6,
    Window = 0xe5da,
    Game = 0xe26e,
    Check = 0xe182,
    Close = 0xe4f6,
    More = 0xe1fe,
    Unfriend = 0xe4ce,
    Befriend = 0xe4d0,
    Copy = 0xe1ca,
    Leave = 0xe42a,
    Expand = 0xe1d0,
    Hidden = 0xe224,
    Trash = 0xe4a6,
    Refresh = 0xe094,
    Shield = 0xe40c,
    Crown = 0xe614,
    Wave = 0xe580,
}

impl Icon {
    pub fn glyph(self) -> String {
        char::from_u32(self as u32).unwrap_or(' ').to_string()
    }
}

/// Altura de cada barra da marca, da esquerda para a direita.
pub const MARK: [f32; 5] = [0.32, 0.66, 1.0, 0.58, 0.32];

/// Ícone da janela: ondas de voz num balão âmbar.
pub fn window_icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = Vec::with_capacity(N * N * 4);
    // Distância até um retângulo arredondado.
    let sd = |x: f32, y: f32, cx: f32, cy: f32, w: f32, h: f32, r: f32| {
        let (dx, dy) = ((x - cx).abs() - w + r, (y - cy).abs() - h + r);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
    };
    for i in 0..N * N {
        let (x, y) = ((i % N) as f32 + 0.5, (i / N) as f32 + 0.5);
        let body = sd(x, y, 32.0, 32.0, 30.0, 30.0, 18.0);
        let bars = MARK.iter().enumerate().map(|(i, h)| sd(x, y, 14.0 + 9.0 * i as f32, 32.0, 2.6, 17.0 * h, 2.6)).fold(f32::MAX, f32::min);
        let (a, b, t) = ((0.5 - body).clamp(0.0, 1.0), (0.5 - bars).clamp(0.0, 1.0), y / N as f32);
        let c = |top: f32, bottom: f32, ink: f32| {
            let amber = top + (bottom - top) * t;
            (amber + (ink - amber) * b) as u8
        };
        rgba.extend([c(255.0, 240.0, 20.0), c(204.0, 146.0, 24.0), c(108.0, 52.0, 22.0), (a * 255.0) as u8]);
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}
