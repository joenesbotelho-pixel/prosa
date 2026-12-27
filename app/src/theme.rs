//! Cores, tipografia e as peças básicas da interface.
use crate::icons::{Icon, MARK};
use eframe::egui::epaint::{Mesh, Vertex, WHITE_UV};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Painter, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};

const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
// Do fundo para a frente: cada camada é um passo mais clara.
pub const BASE: Color32 = rgb(0x091214);
pub const SURFACE: Color32 = rgb(0x111F22);
pub const CARD: Color32 = rgb(0x192C30);
pub const LIFT: Color32 = rgb(0x243D42);
pub const TEXT: Color32 = rgb(0xEEF4F0);
pub const DIM: Color32 = rgb(0x8FA9A5);
pub const INK: Color32 = rgb(0x141816);
pub const AMBER: Color32 = rgb(0xFFC062);
pub const EMBER: Color32 = rgb(0xF09234);
pub const RED: Color32 = rgb(0xF26D62);
pub const GREEN: Color32 = rgb(0x63D69E);

pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn strong(t: impl Into<String>, size: f32) -> RichText {
    RichText::new(t).font(semi(size))
}
pub fn dim(t: impl Into<String>) -> RichText {
    RichText::new(t).color(DIM)
}

pub fn install(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, TextStyle};
    let mut f = FontDefinitions::default();
    let fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fonts: [(&str, FontFamily, &'static [u8]); 5] = [
        ("corpo", FontFamily::Proportional, include_bytes!("../assets/Figtree-Medium.ttf")),
        ("semi", FontFamily::Name("semi".into()), include_bytes!("../assets/Figtree-SemiBold.ttf")),
        ("bold", FontFamily::Name("bold".into()), include_bytes!("../assets/Figtree-Bold.ttf")),
        ("icones", FontFamily::Name("icones".into()), include_bytes!("../assets/Phosphor-Bold.ttf")),
        ("cheios", FontFamily::Name("cheios".into()), include_bytes!("../assets/Phosphor-Fill.ttf")),
    ];
    for (name, family, bytes) in fonts {
        f.font_data.insert(name.into(), FontData::from_static(bytes).into());
        f.families.insert(family, [vec![name.to_string()], fallback.clone()].concat());
    }
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, bold(24.0)),
            (TextStyle::Body, body(15.0)),
            (TextStyle::Button, semi(14.5)),
            (TextStyle::Small, body(13.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 8.0);
        s.spacing.interact_size.y = 36.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.slider_rail_height = 5.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BASE;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, LIFT);
        v.extreme_bg_color = BASE;
        v.text_edit_bg_color = Some(CARD);
        v.weak_text_color = Some(DIM.gamma_multiply(0.75));
        v.menu_corner_radius = CornerRadius::same(12);
        v.selection.bg_fill = AMBER.gamma_multiply(0.30);
        v.selection.stroke = Stroke::new(1.5, AMBER);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.popup_shadow = shadow();
        for (w, bg, fg, line) in [
            (&mut v.widgets.noninteractive, SURFACE, TEXT, CARD),
            (&mut v.widgets.inactive, LIFT, TEXT, Color32::TRANSPARENT),
            (&mut v.widgets.hovered, mix(LIFT, TEXT, 0.10), Color32::WHITE, Color32::TRANSPARENT),
            (&mut v.widgets.active, mix(LIFT, TEXT, 0.16), Color32::WHITE, AMBER),
            (&mut v.widgets.open, LIFT, TEXT, Color32::TRANSPARENT),
        ] {
            (w.bg_fill, w.weak_bg_fill, w.corner_radius, w.expansion) = (bg, bg, CornerRadius::same(10), 0.0);
            (w.fg_stroke, w.bg_stroke) = (Stroke::new(1.5, fg), Stroke::new(1.0, line));
        }
    });
}

pub fn shadow() -> egui::Shadow {
    egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(120) }
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Retângulo arredondado com degradê vertical.
pub fn gradient(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    // O anel de fora, transparente, dá a borda suave que a malha não tem.
    let half = 0.5 / p.pixels_per_point();
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let at = |q: egui::Pos2| Vertex { pos: q, uv: WHITE_UV, color: mix(top, bottom, (q.y - r.top()) / r.height()) };
    let mut m = Mesh::default();
    m.vertices.push(at(r.center()));
    let corners = [(r.right() - radius, r.bottom() - radius), (r.left() + radius, r.bottom() - radius), (r.left() + radius, r.top() + radius), (r.right() - radius, r.top() + radius)];
    for (i, (x, y)) in corners.into_iter().enumerate() {
        for s in 0..=12 {
            let a = (i as f32 + s as f32 / 12.0) * std::f32::consts::FRAC_PI_2;
            let edge = |d: f32| at(pos2(x + (radius + d) * a.cos(), y + (radius + d) * a.sin()));
            m.vertices.push(edge(-half));
            m.vertices.push(Vertex { color: Color32::TRANSPARENT, ..edge(half) });
        }
    }
    let n = (m.vertices.len() as u32 - 1) / 2;
    for i in 0..n {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % n));
        m.add_triangle(0, a, b);
        m.add_triangle(a, a + 1, b);
        m.add_triangle(b, a + 1, b + 1);
    }
    p.add(Shape::mesh(m));
}

pub fn icon(p: &Painter, at: egui::Pos2, i: Icon, size: f32, color: Color32, filled: bool) {
    // Cheios, estes viram caixas e perdem o desenho.
    let filled = filled && !matches!(i, Icon::Link | Icon::Voice | Icon::Text | Icon::Check | Icon::Close | Icon::Plus | Icon::Refresh | Icon::Expand | Icon::More | Icon::Tune | Icon::Leave);
    let family = FontFamily::Name(if filled { "cheios" } else { "icones" }.into());
    p.text(at, Align2::CENTER_CENTER, i.glyph(), FontId::new(size, family), color);
}

/// Fone riscado, que o Phosphor não tem.
pub fn phones_off(p: &Painter, at: egui::Pos2, size: f32, color: Color32, back: Color32) {
    icon(p, at, Icon::Phones, size, color, true);
    let d = vec2(size, size) * 0.46;
    p.line_segment([at - d, at + d], Stroke::new(size * 0.24, back));
    p.line_segment([at - d, at + d], Stroke::new((size * 0.095).max(1.4), color));
}

/// Marca do Prosa: ondas de voz sobre âmbar.
pub fn mark(p: &Painter, r: Rect) {
    gradient(p, r, r.width() * 0.32, AMBER, EMBER);
    let w = r.width();
    for (i, h) in MARK.iter().enumerate() {
        let x = r.left() + w * (0.22 + 0.14 * i as f32);
        p.rect_filled(Rect::from_center_size(pos2(x, r.center().y), vec2(w * 0.078, w * 0.54 * h)), w * 0.04, INK);
    }
}

const TINTS: [(u32, u32); 8] =
    [(0x5BB8C9, 0x2F7489), (0xE58F70, 0xB3543F), (0x9CC46B, 0x5C8A3B), (0xE0B254, 0xA87424), (0xA895DB, 0x6B569F), (0xE088A8, 0xA54A70), (0x6FC3A4, 0x357F66), (0x86A5DE, 0x4967A3)];

pub fn tint(id: i64) -> (Color32, Color32) {
    let (a, b) = TINTS[id.unsigned_abs() as usize % TINTS.len()];
    (rgb(a), rgb(b))
}

/// Avatar com a inicial; `on` desenha a presença sobre a cor de fundo `back`.
pub fn avatar(p: &Painter, r: Rect, id: i64, name: &str, on: Option<bool>, back: Color32) {
    let (a, b) = tint(id);
    let s = r.width();
    gradient(p, r, s * 0.36, a, b);
    let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    p.text(r.center(), Align2::CENTER_CENTER, letter, bold(s * 0.44), Color32::WHITE);
    if let Some(on) = on {
        let (c, k) = (r.right_bottom() - vec2(s * 0.08, s * 0.08), (s * 0.15).max(4.0));
        p.circle_filled(c, k + 2.5, back);
        if on {
            p.circle_filled(c, k, GREEN);
        } else {
            p.circle_stroke(c, k - 1.0, Stroke::new(2.0, DIM));
        }
    }
}

pub fn face(ui: &mut Ui, id: i64, name: &str, size: f32, on: Option<bool>, back: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    avatar(ui.painter(), r, id, name, on, back);
}

fn announce(resp: &Response, label: &str, selected: Option<bool>) {
    resp.widget_info(|| match selected {
        Some(s) => egui::WidgetInfo::selected(egui::Role::Button, true, s, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, true, label),
    });
}

fn focus_ring(ui: &Ui, resp: &Response, r: Rect, radius: f32) {
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand(2.0), radius + 2.0, Stroke::new(1.5, AMBER), StrokeKind::Outside);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// Só o ícone; ganha fundo ao passar o mouse.
    Quiet,
    Plain,
    Accent,
    Go,
    Danger,
    /// Opção escolhida entre outras.
    Picked,
    /// Desligado por escolha da pessoa, como microfone mudo.
    Off,
}

impl Tone {
    /// Topo e base do degradê, e a cor do conteúdo.
    fn colors(self) -> (Color32, Color32, Color32) {
        match self {
            Tone::Quiet => (Color32::TRANSPARENT, Color32::TRANSPARENT, DIM),
            Tone::Plain => (LIFT, LIFT, TEXT),
            Tone::Accent => (AMBER, EMBER, INK),
            Tone::Picked => (rgb(0x2F4D53), rgb(0x2F4D53), AMBER),
            Tone::Go => (rgb(0x7BE3B0), rgb(0x46BC83), INK),
            Tone::Danger => (rgb(0xF98579), rgb(0xDB5148), Color32::WHITE),
            Tone::Off => (rgb(0x4A2A2C), rgb(0x4A2A2C), rgb(0xFF9187)),
        }
    }
}

fn plate(ui: &Ui, r: Rect, radius: f32, tone: Tone, hover: f32) {
    let (a, b, _) = tone.colors();
    if tone == Tone::Quiet {
        ui.painter().rect_filled(r, radius, LIFT.gamma_multiply(hover));
    } else if a == b {
        ui.painter().rect_filled(r, radius, mix(a, Color32::WHITE, 0.09 * hover));
    } else {
        gradient(ui.painter(), r, radius, mix(a, Color32::WHITE, 0.16 * hover), mix(b, Color32::WHITE, 0.16 * hover));
    }
}

/// Botão só com ícone. `label` aparece ao passar o mouse e para leitores de tela.
pub fn icon_button(ui: &mut Ui, i: Icon, label: &str, size: Vec2, radius: f32, tone: Tone) -> Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    announce(&resp, label, None);
    let h = ui.ctx().animate_bool(resp.id, resp.hovered());
    plate(ui, r, radius, tone, h);
    focus_ring(ui, &resp, r, radius);
    let color = if tone == Tone::Quiet { mix(DIM, TEXT, h) } else { tone.colors().2 };
    icon(ui.painter(), r.center(), i, size.y * 0.5, color, tone != Tone::Quiet);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label)
}

pub fn tool(ui: &mut Ui, i: Icon, label: &str, tone: Tone) -> Response {
    icon_button(ui, i, label, vec2(38.0, 38.0), 12.0, tone)
}

/// Botão com texto e ícone opcional; `width` 0 usa o necessário.
pub fn button(ui: &mut Ui, i: Option<Icon>, text: &str, tone: Tone, width: f32) -> Response {
    let color = if tone == Tone::Quiet { TEXT } else { tone.colors().2 };
    let g = ui.painter().layout_no_wrap(text.into(), semi(14.5), color);
    let inner = g.size().x + if i.is_some() { 26.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(if width > 0.0 { width } else { inner + 32.0 }, 40.0), Sense::click());
    announce(&resp, text, None);
    let h = ui.ctx().animate_bool(resp.id, resp.hovered());
    plate(ui, r, 12.0, tone, h);
    focus_ring(ui, &resp, r, 12.0);
    let mut x = r.center().x - inner / 2.0;
    if let Some(i) = i {
        icon(ui.painter(), pos2(x + 9.0, r.center().y), i, 18.0, color, true);
        x += 26.0;
    }
    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Item de navegação que ocupa a largura toda.
pub struct Nav<'a> {
    pub text: &'a str,
    pub icon: Option<Icon>,
    pub face: Option<(i64, Option<bool>)>,
    pub note: &'a str,
    pub note_color: Color32,
    pub selected: bool,
    pub news: bool,
}

impl Nav<'_> {
    pub fn show(self, ui: &mut Ui) -> Response {
        let h = if self.face.is_some() { 46.0 } else { 40.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        announce(&resp, self.text, Some(self.selected));
        let hover = ui.ctx().animate_bool(resp.id, resp.hovered() || self.selected);
        let back = mix(SURFACE, if self.selected { LIFT } else { CARD }, hover);
        ui.painter().rect_filled(r, 12.0, back);
        focus_ring(ui, &resp, r.shrink(2.0), 10.0);
        let lit = self.selected || self.news;
        let mut x = r.left() + 12.0;
        if let Some((id, on)) = self.face {
            avatar(ui.painter(), Rect::from_min_size(pos2(x - 4.0, r.center().y - 15.0), vec2(30.0, 30.0)), id, self.text, on, back);
            x += 36.0;
        } else if let Some(i) = self.icon {
            icon(ui.painter(), pos2(x + 8.0, r.center().y), i, 19.0, if self.selected { AMBER } else { mix(DIM, TEXT, hover) }, self.selected);
            x += 28.0;
        }
        let mut right = r.right() - 12.0;
        if self.news {
            ui.painter().circle_filled(pos2(right - 4.0, r.center().y), 4.5, AMBER);
            right -= 16.0;
        }
        if !self.note.is_empty() {
            right = ui.painter().text(pos2(right, r.center().y), Align2::RIGHT_CENTER, self.note, semi(12.5), self.note_color).left() - 6.0;
        }
        let color = if lit { TEXT } else { mix(mix(DIM, TEXT, 0.45), TEXT, hover) };
        let mut job = egui::text::LayoutJob::simple_singleline(self.text.into(), if lit { semi(15.0) } else { body(15.0) }, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, color);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

/// Escolha entre poucas opções, lado a lado.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, now: &mut T, list: &[(T, &str, Option<Icon>)], width: f32) -> bool {
    let mut changed = false;
    Frame::new().fill(CARD).corner_radius(15).inner_margin(Margin::same(4)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = (width - 8.0 - 4.0 * (list.len() - 1) as f32) / list.len() as f32;
        ui.horizontal(|ui| {
            for (v, text, i) in list {
                let on = now == v;
                if button(ui, *i, text, if on { Tone::Picked } else { Tone::Quiet }, w).clicked() && !on {
                    (*now, changed) = (*v, true);
                }
            }
        });
    });
    changed
}

pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let g = ui.painter().layout(text.into(), body(15.0), TEXT, ui.available_width() - 60.0);
    let (r, mut resp) = ui.allocate_exact_size(vec2(56.0 + g.size().x, g.size().y.max(32.0)), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
    let t = ui.ctx().animate_bool(resp.id, *on);
    let track = Rect::from_min_size(pos2(r.left(), r.center().y - 12.0), vec2(44.0, 24.0));
    ui.painter().rect_filled(track, 12.0, mix(LIFT, EMBER, t));
    ui.painter().circle_filled(pos2(track.left() + 12.0 + 20.0 * t, r.center().y), 8.5, mix(DIM, Color32::WHITE, t));
    focus_ring(ui, &resp, track, 12.0);
    ui.painter().galley(pos2(r.left() + 56.0, r.center().y - g.size().y / 2.0), g, TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Campo de texto com o nome em cima.
pub fn field(ui: &mut Ui, label: &str, text: &mut String, hint: &str) -> Response {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let l = ui.label(RichText::new(label).font(semi(13.0)).color(DIM));
        let e = egui::TextEdit::singleline(text).hint_text(hint).margin(Margin::symmetric(14, 11)).desired_width(f32::INFINITY);
        ui.add(e).labelled_by(l.id)
    })
    .inner
}

pub fn caption(ui: &mut Ui, text: &str, indent: i8) {
    Frame::new().inner_margin(Margin { left: indent, top: 10, bottom: 2, right: 0 }).show(ui, |ui| ui.label(RichText::new(text).font(semi(13.0)).color(DIM)));
}

pub fn meter(ui: &mut Ui, level: f32, w: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    // Escala em decibéis: -60 dB vazio, 0 dB cheio.
    let k = ((20.0 * level.max(1e-4).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
    let n = (w / 9.0) as usize;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let c = if t >= k { LIFT } else if t > 0.88 { RED } else if t > 0.72 { AMBER } else { GREEN };
        ui.painter().rect_filled(Rect::from_min_size(pos2(r.left() + i as f32 * 9.0, r.top() + 2.0), vec2(5.0, 18.0)), 2.5, c);
    }
}

/// Painel flutuante.
pub fn sheet() -> Frame {
    Frame::new().fill(SURFACE).corner_radius(18)
}

/// Tela vazia, com o próximo passo.
pub fn empty(ui: &mut Ui, i: Icon, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.28).min(150.0));
        let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
        gradient(ui.painter(), r, 28.0, LIFT, CARD);
        icon(ui.painter(), r.center(), i, 40.0, AMBER, true);
        ui.add_space(6.0);
        ui.label(strong(title, 19.0));
        ui.label(dim(text));
    });
}
