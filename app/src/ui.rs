//! Desenho das telas. Nada aqui fala com a rede direto: chama os métodos de `App`.
use crate::app::*;
use crate::icons::Icon;
use crate::model::*;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Frame, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui};
use serde_json::{json, Value};
use std::sync::atomic::Ordering::Relaxed;

const GAP: i8 = 10;

/// Data e hora locais.
fn clock(ts: i64) -> (String, String) {
    // Fuso do Windows sem trazer uma biblioteca de datas só para isso.
    use std::sync::OnceLock;
    static OFFSET: OnceLock<i64> = OnceLock::new();
    let min = *OFFSET.get_or_init(|| {
        let mut t = windows::Win32::System::Time::TIME_ZONE_INFORMATION::default();
        // SAFETY: só preenche a estrutura local.
        let r = unsafe { windows::Win32::System::Time::GetTimeZoneInformation(&mut t) };
        -((t.Bias + if r == 2 { t.DaylightBias } else { 0 }) as i64)
    });
    let s = ts / 1000 + min * 60;
    let (days, day_s) = (s.div_euclid(86400), s.rem_euclid(86400));
    // Dia civil a partir dos dias desde 1970 (algoritmo de Howard Hinnant).
    let z = days + 719468;
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (format!("{d:02}/{m:02}"), format!("{:02}:{:02}", day_s / 3600, day_s % 3600 / 60))
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.pump();
        ui.painter().rect_filled(ui.max_rect(), 0.0, BASE);
        match self.state.clone() {
            None => self.start_screen(ui),
            Some(st) if self.form.fullscreen => self.fullscreen(ui, &st),
            Some(st) => {
                self.top_bar(ui, &st);
                self.side(ui, &st);
                // Com vídeo na chamada, o palco fica com todo o espaço que puder.
                let video = self.video_on();
                let room = st.servers.iter().flat_map(|s| &s.channels).any(|c| Some(c.id) == self.channel && c.kind == "voice");
                if let View::Server(id) = self.view {
                    if !(video && room) {
                        self.people(ui, &st, id);
                    }
                }
                let m = Margin { left: 0, right: GAP, top: 0, bottom: GAP };
                egui::CentralPanel::default().frame(sheet().outer_margin(m).inner_margin(Margin::same(if video { 12 } else { 20 }))).show(ui, |ui| self.center(ui, &st));
            }
        }
        let ctx = self.ctx.clone();
        self.dialogs(&ctx);
        self.overlays(&ctx);
        if self.call.is_some() || self.dialog == Some(Dialog::Settings) {
            ctx.request_repaint_after(std::time::Duration::from_millis(80)); // medidores de voz
        }
    }
}

impl App {
    // ---- entrada ----

    fn start_screen(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(Frame::new().fill(BASE).inner_margin(Margin::same(16))).show(ui, |ui| {
            let all = ui.max_rect();
            let split = (all.width() * 0.48).min(620.0);
            self.poster(ui, Rect::from_min_size(all.min, vec2(split, all.height())));
            let right = Rect::from_min_max(all.min + vec2(split, 0.0), all.max);
            let w = 400.0f32.min(right.width() - 64.0);
            let area = Rect::from_min_max(pos2(right.center().x - w / 2.0, right.top()), pos2(right.center().x + w / 2.0, right.bottom()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::LEFT)), |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.set_width(w);
                    let saved = self.cfg.networks.clone();
                    let used = if self.busy.is_some() { 160.0 } else { 430.0 + if saved.is_empty() { 0.0 } else { 40.0 + 54.0 * saved.len() as f32 } };
                    ui.add_space(((area.height() - used) / 2.0).max(8.0));
                    if let Some(b) = self.busy.clone() {
                        ui.label(RichText::new(b).font(bold(24.0)));
                        ui.label(dim("A primeira conexão pode levar alguns segundos."));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(26.0).color(AMBER));
                            if button(ui, None, "Cancelar", Tone::Plain, 0.0).clicked() {
                                self.leave_network();
                            }
                        });
                        return;
                    }
                    if !saved.is_empty() {
                        ui.label(RichText::new("Bom te ver de novo").font(bold(24.0)));
                        for n in saved {
                            let dead = self.dead.as_ref() == Some(&n.target);
                            let place = if dead { "fora do ar" } else if n.target.is_empty() { "minha rede" } else { "rede de amigo" };
                            ui.allocate_ui_with_layout(vec2(w, 46.0), Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, Icon::Trash, &format!("Remover {} da lista", n.name), vec2(42.0, 42.0), 12.0, Tone::Quiet).clicked() {
                                    self.dialog = Some(Dialog::Forget(n.target.clone()));
                                }
                                let nav = Nav { text: &n.name, icon: None, face: Some((n.name.bytes().map(i64::from).sum(), None)), note: place, note_color: if dead { RED } else { DIM }, selected: true, news: false };
                                if nav.show(ui).clicked() {
                                    self.enter(&n.target, json!({ "op": "resume", "token": n.token }));
                                }
                            });
                        }
                        ui.add_space(10.0);
                        ui.label(strong("Entrar em outra", 16.0));
                    } else {
                        ui.label(RichText::new("Puxe uma cadeira").font(bold(28.0)));
                        ui.label(dim("Entre na rede de um amigo ou abra a sua."));
                        ui.add_space(6.0);
                    }
                    segments(ui, &mut self.form.own, &[(false, "Tenho um link", Some(Icon::Link)), (true, "Minha rede", Some(Icon::Voice))], w);
                    ui.add_space(4.0);
                    if self.form.own {
                        ui.label(dim("Funciona neste computador e fica no ar enquanto o Prosa estiver aberto."));
                    } else {
                        field(ui, "Link da rede", &mut self.form.link, "prosa:?rede=…");
                    }
                    field(ui, "Seu nome", &mut self.form.name, "");
                    ui.add_space(8.0);
                    if button(ui, None, "Entrar", Tone::Accent, w).clicked() {
                        let target = if self.form.own { String::new() } else { self.form.link.clone() };
                        if !self.form.own && target.trim().is_empty() {
                            self.say("Cole o link que seu amigo mandou.");
                        } else {
                            self.enter(&target, json!({ "op": "enter", "name": self.form.name }));
                        }
                    }
                });
            });
        });
    }

    /// Cartaz da entrada: a onda de uma conversa a dois.
    fn poster(&self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        gradient(&p, r, 24.0, Color32::from_rgb(0x21, 0x40, 0x45), Color32::from_rgb(0x0F, 0x1D, 0x20));
        let t = ui.input(|i| i.time) as f32;
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
        let step = 15.0;
        let n = (r.width() / step) as i32 + 1;
        let mid = r.top() + r.height() * 0.40;
        for i in 0..n {
            let x = r.left() + (i as f32 + 0.5) * step;
            let u = i as f32 / n as f32;
            // Duas vozes que se alternam, uma em cada lado do cartaz.
            let voice = |center: f32, phase: f32| (-((u - center) / 0.19).powi(2)).exp() * (0.72 + 0.28 * (t * 0.55 + phase).sin());
            let grain = 0.55 + 0.45 * ((i as f32 * 1.7).sin() * (i as f32 * 0.61 + t * 0.9).cos());
            let (a, b) = (voice(0.32, 0.0), voice(0.70, 2.6));
            let h = (a.max(b) * grain.abs() * r.height() * 0.40).max(5.0);
            let bar = Rect::from_center_size(pos2(x, mid), vec2(6.0, h));
            if a >= b {
                gradient(&p, bar, 3.0, AMBER, EMBER);
            } else {
                gradient(&p, bar, 3.0, Color32::from_rgb(0x8F, 0xD6, 0xDB), Color32::from_rgb(0x3E, 0x8D, 0x98));
            }
        }
        let x = r.left() + 40.0;
        let y = r.bottom() - 216.0;
        mark(&p, Rect::from_min_size(pos2(x, y), vec2(56.0, 56.0)));
        p.text(pos2(x + 72.0, y + 28.0), Align2::LEFT_CENTER, "Prosa", bold(46.0), TEXT);
        for (i, (ic, line)) in [(Icon::Link, "Direto entre vocês, sem servidor central"), (Icon::Shield, "Vídeo dos outros aberto em área isolada"), (Icon::Screen, "Tela, janela ou jogo com o motor do OBS")].into_iter().enumerate() {
            let ly = y + 88.0 + 32.0 * i as f32;
            icon(&p, pos2(x + 10.0, ly), ic, 19.0, AMBER, true);
            p.text(pos2(x + 32.0, ly), Align2::LEFT_CENTER, line, body(15.5), mix(DIM, TEXT, 0.6));
        }
    }

    // ---- moldura ----

    fn top_bar(&mut self, ui: &mut Ui, st: &State) {
        Panel::top("abas").show_separator_line(false).frame(Frame::new().fill(BASE).inner_margin(Margin::symmetric(16, 10))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 40.0), Sense::hover());
                mark(ui.painter(), r.shrink2(vec2(0.0, 2.0)));
                ui.add_space(10.0);
                let requests = st.friends.iter().filter(|f| f.status == "received").count();
                let news = requests > 0 || st.dms.iter().any(|d| self.unread.contains(&d.id));
                if tab(ui, None, "Amigos", self.view == View::Friends, news).clicked() {
                    (self.view, self.channel) = (View::Friends, None);
                }
                for s in &st.servers {
                    let news = s.channels.iter().any(|c| self.unread.contains(&c.id));
                    if tab(ui, Some(s.id), &s.name, self.view == View::Server(s.id), news).clicked() {
                        (self.view, self.channel) = (View::Server(s.id), None);
                    }
                }
                if tool(ui, Icon::Plus, "Criar ou entrar em um servidor", Tone::Quiet).clicked() {
                    self.form.text.clear();
                    self.dialog = Some(Dialog::Add);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tool(ui, Icon::Tune, "Ajustes", Tone::Quiet).clicked() {
                        self.dialog = Some(Dialog::Settings);
                        self.devices = prosa::audio::devices();
                        if self.sources.is_none() {
                            self.load_sources();
                        }
                    }
                    if !self.online {
                        ui.add(egui::Spinner::new().color(RED));
                        ui.label(RichText::new("Reconectando").color(RED));
                    }
                });
            });
        });
    }

    fn side(&mut self, ui: &mut Ui, st: &State) {
        let m = Margin { left: GAP, right: GAP, top: 0, bottom: GAP };
        Panel::left("lado").exact_size(286.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(BASE).inner_margin(m)).show(ui, |ui| {
            Panel::bottom("eu").show_separator_line(false).frame(Frame::new().inner_margin(Margin { top: GAP, ..Default::default() })).show(ui, |ui| self.me_card(ui, st));
            egui::CentralPanel::default().frame(sheet().inner_margin(Margin::same(12))).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    match self.view {
                        View::Friends => self.dm_list(ui, st),
                        View::Server(id) => {
                            if let Some(s) = st.servers.iter().find(|s| s.id == id) {
                                self.channel_list(ui, st, s)
                            }
                        }
                    }
                });
            });
        });
    }

    fn dm_list(&mut self, ui: &mut Ui, st: &State) {
        let wait = st.friends.iter().any(|f| f.status == "received");
        if (Nav { text: "Pessoas e pedidos", icon: Some(Icon::People), face: None, note: "", note_color: DIM, selected: self.channel.is_none(), news: wait }).show(ui).clicked() {
            self.channel = None;
        }
        caption(ui, "Conversas", 12);
        if st.dms.is_empty() {
            ui.label(dim("Abra uma conversa pela lista de amigos.").small());
        }
        for d in &st.dms {
            let note = if st.peers(d.id).is_empty() { "" } else { "em chamada" };
            let nav = Nav { text: &d.user.name, icon: None, face: Some((d.user.id, Some(d.user.on))), note, note_color: GREEN, selected: self.channel == Some(d.id), news: self.unread.contains(&d.id) };
            let r = nav.show(ui);
            r.context_menu(|ui| self.delete_dm(ui, d));
            if r.clicked() {
                self.open_channel(d.id);
            }
        }
    }

    fn delete_dm(&mut self, ui: &mut Ui, d: &Dm) {
        if item(ui, Icon::Trash, "Excluir conversa", true).clicked() {
            self.dialog = Some(Dialog::Confirm {
                text: format!("Excluir a conversa com {}? As mensagens somem para você; a outra pessoa continua com as dela.", d.user.name),
                op: json!({ "op": "dm_delete", "channel": d.id }),
            });
        }
    }

    fn channel_list(&mut self, ui: &mut Ui, st: &State, s: &Server) {
        let owner = self.is_me(s.owner);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new(&s.name).font(bold(18.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = tool(ui, Icon::More, "Opções do servidor", Tone::Quiet);
                egui::Popup::menu(&more).show(|ui| {
                    if item(ui, Icon::Copy, "Copiar convite do servidor", false).clicked() {
                        ui.ctx().copy_text(s.invite.clone());
                        self.say("Convite copiado. Quem está nesta rede usa no botão + lá em cima.");
                    }
                    if owner {
                        if item(ui, Icon::Plus, "Criar canal", false).clicked() {
                            self.form.text.clear();
                            self.dialog = Some(Dialog::NewChannel(s.id));
                        }
                        if item(ui, Icon::Trash, "Apagar servidor", true).clicked() {
                            self.dialog = Some(Dialog::Confirm { text: format!("Apagar {} com todos os canais e mensagens?", s.name), op: json!({ "op": "server_delete", "server": s.id }) });
                        }
                    } else if item(ui, Icon::Leave, "Sair do servidor", true).clicked() {
                        self.dialog = Some(Dialog::Confirm { text: format!("Sair de {}?", s.name), op: json!({ "op": "server_leave", "server": s.id }) });
                    }
                });
            });
        });
        for (kind, title) in [("text", "Texto"), ("voice", "Voz e vídeo")] {
            caption(ui, title, 12);
            for c in s.channels.iter().filter(|c| c.kind == kind) {
                let (peers, voice) = (st.peers(c.id), kind == "voice");
                let count = if voice && !peers.is_empty() { peers.len().to_string() } else { String::new() };
                let r = Nav { text: &c.name, icon: Some(if voice { Icon::Voice } else { Icon::Text }), face: None, note: &count, note_color: GREEN, selected: self.channel == Some(c.id), news: self.unread.contains(&c.id) }.show(ui);
                if owner {
                    r.context_menu(|ui| {
                        if item(ui, Icon::Trash, "Apagar canal", true).clicked() {
                            self.dialog = Some(Dialog::Confirm { text: format!("Apagar o canal {}?", c.name), op: json!({ "op": "channel_delete", "channel": c.id }) });
                        }
                    });
                }
                if r.clicked() {
                    if voice {
                        self.channel = Some(c.id);
                        if self.call.as_ref().is_none_or(|x| x.channel != c.id) {
                            self.join_call(c.id);
                        }
                    } else {
                        self.open_channel(c.id);
                    }
                }
                for p in peers {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    let talk = self.talk_level(p) > 0.03;
                    let f = Rect::from_center_size(pos2(r.left() + 50.0, r.center().y), vec2(24.0, 24.0));
                    avatar(ui.painter(), f, p.user, &p.name, None, SURFACE);
                    if talk {
                        ui.painter().rect_stroke(f.expand(2.0), 10.5, Stroke::new(2.0, GREEN), StrokeKind::Outside);
                    }
                    ui.painter().text(pos2(f.right() + 10.0, r.center().y), Align2::LEFT_CENTER, &p.name, body(14.0), if talk { TEXT } else { mix(DIM, TEXT, 0.4) });
                    let mut x = r.right() - 16.0;
                    for (on, i) in [(p.deaf, Icon::Phones), (p.muted && !p.deaf, Icon::MicOff), (p.cam, Icon::Camera), (p.screen, Icon::Screen)] {
                        if on {
                            let at = pos2(x, r.center().y);
                            match i {
                                Icon::Phones => phones_off(ui.painter(), at, 15.0, RED, SURFACE),
                                _ => icon(ui.painter(), at, i, 15.0, if i == Icon::MicOff { RED } else { AMBER }, true),
                            }
                            x -= 20.0;
                        }
                    }
                }
            }
        }
    }

    fn talk_level(&self, p: &Peer) -> f32 {
        if p.muted || p.deaf {
            0.0
        } else if p.conn == self.conn {
            self.audio.shared.mic.get()
        } else {
            self.audio.shared.level((p.conn, 0))
        }
    }

    /// Câmera, tela e sair. Usado no palco e, menor, no cartão lateral.
    fn call_controls(&mut self, ui: &mut Ui, size: f32) {
        let (cam, screen) = (self.shares.contains_key(&CAMERA), self.shares.contains_key(&SCREEN));
        let tone = |on: bool| if on { Tone::Accent } else { Tone::Plain };
        let (v, r) = (vec2(size, size), size * 0.36);
        if icon_button(ui, if cam { Icon::Camera } else { Icon::CameraOff }, if cam { "Parar câmera" } else { "Ligar câmera" }, v, r, tone(cam)).clicked() {
            self.toggle_camera();
        }
        if icon_button(ui, Icon::Screen, if screen { "Parar tela" } else { "Enviar tela" }, v, r, tone(screen)).clicked() {
            if screen {
                self.stop_share(SCREEN);
            } else {
                self.dialog = Some(Dialog::Share);
                self.load_sources();
            }
        }
        if icon_button(ui, Icon::Hangup, "Sair da chamada", vec2(size * 1.35, size), r, Tone::Danger).clicked() {
            self.leave_call();
        }
    }

    fn voice_controls(&mut self, ui: &mut Ui, size: f32, idle: Tone) {
        let s = self.audio.shared.clone();
        let deaf = s.deaf.load(Relaxed);
        let muted = deaf || s.muted.load(Relaxed);
        let tone = |off: bool| if off { Tone::Off } else { idle };
        let (v, r) = (vec2(size, size), size * 0.36);
        if icon_button(ui, if muted { Icon::MicOff } else { Icon::Mic }, if muted { "Ligar o microfone" } else { "Silenciar o microfone" }, v, r, tone(muted)).clicked() {
            self.toggle_mute();
        }
        let b = icon_button(ui, Icon::Phones, if deaf { "Voltar a ouvir" } else { "Silenciar o fone" }, v, r, tone(deaf));
        if deaf {
            phones_off(ui.painter(), b.rect.center(), size * 0.5, Color32::from_rgb(0xFF, 0x91, 0x87), Color32::from_rgb(0x4A, 0x2A, 0x2C));
        }
        if b.clicked() {
            self.toggle_deaf();
        }
    }

    fn me_card(&mut self, ui: &mut Ui, st: &State) {
        sheet().inner_margin(Margin::same(12)).show(ui, |ui| {
            let elsewhere = self.call.as_ref().filter(|c| self.channel != Some(c.channel)).map(|c| (c.channel, c.link.is_some()));
            if let Some((ch, ready)) = elsewhere {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    icon(ui.painter(), r.center(), Icon::Voice, 20.0, GREEN, true);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(if ready { "Em chamada" } else { "Conectando…" }).font(semi(13.0)).color(GREEN));
                        if ui.add(egui::Label::new(strong(self.call_name(), 15.0)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Ir para a chamada").clicked() {
                            self.view = st.servers.iter().find(|s| s.channels.iter().any(|c| c.id == ch)).map_or(View::Friends, |s| View::Server(s.id));
                            self.open_channel(ch);
                        }
                    });
                });
                ui.horizontal(|ui| self.call_controls(ui, 40.0));
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                face(ui, st.me.id, &st.me.name, 40.0, Some(self.online), SURFACE);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let size = 38.0;
                    let w = ui.available_width() - 2.0 * size - 8.0;
                    ui.allocate_ui_with_layout(vec2(2.0 * size + 4.0, size), Layout::left_to_right(Align::Center), |ui| self.voice_controls(ui, size, Tone::Quiet));
                    ui.allocate_ui_with_layout(vec2(w, 40.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(strong(&st.me.name, 15.5)).truncate());
                    });
                });
            });
        });
    }

    fn people(&mut self, ui: &mut Ui, st: &State, id: i64) {
        let Some(s) = st.servers.iter().find(|s| s.id == id) else { return };
        let m = Margin { left: 0, right: GAP, top: 0, bottom: GAP };
        Panel::right("pessoas").exact_size(224.0).resizable(false).show_separator_line(false).frame(sheet().outer_margin(m).inner_margin(Margin::same(12))).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for on in [true, false] {
                    let list: Vec<_> = s.members.iter().filter(|m| m.on == on).collect();
                    if list.is_empty() {
                        continue;
                    }
                    caption(ui, &format!("{}  {}", if on { "Por aqui" } else { "Fora" }, list.len()), 8);
                    for m in list {
                        let l = Nav { text: &m.name, icon: None, face: Some((m.id, Some(m.on))), note: "", note_color: DIM, selected: false, news: false }.show(ui);
                        if m.id == s.owner {
                            icon(ui.painter(), pos2(l.rect.right() - 18.0, l.rect.center().y), Icon::Crown, 15.0, AMBER, true);
                        }
                        if self.is_me(m.id) {
                            continue;
                        }
                        egui::Popup::menu(&l).show(|ui| {
                            if st.friends.iter().any(|f| f.id == m.id && f.status == "friend") {
                                if item(ui, Icon::Chat, "Conversar", false).clicked() {
                                    self.open_dm(m.id, false);
                                }
                            } else if item(ui, Icon::Befriend, "Adicionar como amigo", false).clicked() {
                                self.request(json!({ "op": "friend_add", "name": m.name }));
                            }
                            if self.is_me(s.owner) && item(ui, Icon::Unfriend, "Expulsar", true).clicked() {
                                self.dialog = Some(Dialog::Confirm {
                                    text: format!("Expulsar {}? O convite do servidor será trocado.", m.name),
                                    op: json!({ "op": "member_kick", "server": s.id, "user": m.id }),
                                });
                            }
                        });
                    }
                }
            });
        });
    }

    // ---- centro ----

    fn center(&mut self, ui: &mut Ui, st: &State) {
        let Some(ch) = self.channel else {
            return match self.view {
                View::Friends => self.friends(ui, st),
                View::Server(_) => empty(ui, Icon::Wave, "Por onde começamos?", "Escolha um canal de texto ou entre em um de voz."),
            };
        };
        let in_call = self.call.as_ref().is_some_and(|c| c.channel == ch);
        let voice_only = st.servers.iter().flat_map(|s| &s.channels).any(|c| c.id == ch && c.kind == "voice");
        let dm = st.dms.iter().find(|d| d.id == ch);
        ui.horizontal(|ui| {
            match dm {
                Some(d) => face(ui, d.user.id, &d.user.name, 36.0, Some(st.friends.iter().any(|f| f.id == d.user.id && f.on)), SURFACE),
                None => {
                    let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    ui.painter().rect_filled(r, 12.0, CARD);
                    icon(ui.painter(), r.center(), if voice_only { Icon::Voice } else { Icon::Text }, 20.0, AMBER, true);
                }
            }
            ui.add_space(2.0);
            ui.label(RichText::new(st.channel_name(ch)).font(bold(21.0)));
            if in_call {
                for k in [SCREEN, CAMERA] {
                    if let Some(s) = self.shares.get(&k) {
                        chip(ui, if k == SCREEN { Icon::Screen } else { Icon::Camera }, &s.info);
                    }
                }
            } else if let Some(d) = dm {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let more = tool(ui, Icon::More, "Opções da conversa", Tone::Quiet);
                    egui::Popup::menu(&more).show(|ui| {
                        if item(ui, Icon::Shield, "Código de segurança", false).clicked() {
                            self.dialog = Some(Dialog::Code(d.user.id));
                        }
                        self.delete_dm(ui, d);
                    });
                    if button(ui, Some(Icon::Call), if st.peers(ch).is_empty() { "Ligar" } else { "Entrar na chamada" }, Tone::Go, 0.0).clicked() {
                        self.join_call(ch);
                    }
                });
            }
        });
        ui.add_space(6.0);
        for p in st.changed(ch) {
            Frame::new().fill(CARD).corner_radius(14).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, Some(Icon::Shield), "Conferir", Tone::Accent, 0.0).clicked() {
                        self.dialog = Some(Dialog::Code(p.id));
                    }
                    let t = format!("A chave de segurança de {} mudou. Até você conferir, nada do que você mandar será aberto por essa pessoa.", p.name);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(t).wrap()));
                });
            });
            ui.add_space(4.0);
        }
        if voice_only {
            if in_call {
                self.stage(ui, st, ch);
            } else {
                empty(ui, Icon::Voice, "Você saiu desta sala", "Entre de novo quando quiser.");
                ui.vertical_centered(|ui| {
                    if button(ui, Some(Icon::Call), "Entrar na chamada", Tone::Go, 0.0).clicked() {
                        self.join_call(ch);
                    }
                });
            }
        } else {
            if in_call {
                let all = ui.available_height();
                let h = if self.video_on() { (all - 190.0).max(all * 0.6) } else { all * 0.6 };
                ui.allocate_ui(vec2(ui.available_width(), h), |ui| self.stage(ui, st, ch));
                ui.add_space(4.0);
            }
            self.chat(ui, st, ch);
        }
    }

    fn friends(&mut self, ui: &mut Ui, st: &State) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(RichText::new("Pessoas").font(bold(26.0)));
            ui.add_space(4.0);
            if let Some(link) = self.invite_link() {
                let r = Frame::new().inner_margin(Margin::same(22));
                let back = ui.painter().add(Shape::Noop);
                let out = r.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Seu link de amigo").font(bold(19.0)));
                    ui.add(egui::Label::new(RichText::new("Mande a quem você quer por perto. Quem abrir entra nesta rede e já envia um pedido de amizade para você.").color(mix(DIM, TEXT, 0.4))).wrap());
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if button(ui, Some(Icon::Copy), "Copiar meu link", Tone::Accent, 0.0).clicked() {
                            ui.ctx().copy_text(link.clone());
                            self.say("Link copiado.");
                        }
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(dim(&link).monospace()).truncate());
                    });
                });
                ui.painter().set(back, Shape::rect_filled(out.response.rect, 18.0, CARD));
                ui.add_space(8.0);
            }
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::right_to_left(Align::Center), |ui| {
                let add = button(ui, Some(Icon::Befriend), "Adicionar", Tone::Plain, 0.0).clicked();
                let w = ui.available_width();
                let l = TextEdit::singleline(&mut self.form.friend).hint_text("Adicionar alguém desta rede pelo nome").margin(Margin::symmetric(14, 11)).desired_width(w);
                let r = ui.add(l);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Adicionar pelo nome"));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (add || enter) && !self.form.friend.trim().is_empty() {
                    let n = std::mem::take(&mut self.form.friend);
                    self.request(json!({ "op": "friend_add", "name": n }));
                }
            });
            for (status, title) in [("received", "Querem ser seus amigos"), ("friend", "Amigos"), ("sent", "Esperando resposta")] {
                let list: Vec<_> = st.friends.iter().filter(|f| f.status == status).collect();
                if list.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                caption(ui, &format!("{title}  {}", list.len()), 0);
                for f in list {
                    Frame::new().fill(CARD).corner_radius(16).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            face(ui, f.id, &f.name, 44.0, (status == "friend").then_some(f.on), CARD);
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add_space(3.0);
                                ui.label(strong(&f.name, 16.0));
                                ui.label(dim(match (status, f.on) {
                                    ("friend", true) => "Por aqui",
                                    ("friend", false) => "Fora agora",
                                    ("sent", _) => "Pedido enviado",
                                    _ => "Enviou um pedido",
                                }).small());
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| match status {
                                "friend" => {
                                    if tool(ui, Icon::Unfriend, "Desfazer amizade", Tone::Quiet).clicked() {
                                        self.dialog = Some(Dialog::Confirm { text: format!("Desfazer a amizade com {}?", f.name), op: json!({ "op": "friend_remove", "user": f.id }) });
                                    }
                                    if tool(ui, Icon::Chat, "Conversar", Tone::Plain).clicked() {
                                        self.open_dm(f.id, false);
                                    }
                                    if tool(ui, Icon::Call, "Ligar", Tone::Go).clicked() {
                                        self.open_dm(f.id, true);
                                    }
                                }
                                "received" => {
                                    if tool(ui, Icon::Close, "Recusar pedido", Tone::Quiet).clicked() {
                                        self.request(json!({ "op": "friend_remove", "user": f.id }));
                                    }
                                    if button(ui, Some(Icon::Check), "Aceitar", Tone::Accent, 0.0).clicked() {
                                        self.request(json!({ "op": "friend_accept", "user": f.id }));
                                    }
                                }
                                _ => {
                                    if button(ui, None, "Cancelar pedido", Tone::Quiet, 0.0).clicked() {
                                        self.request(json!({ "op": "friend_remove", "user": f.id }));
                                    }
                                }
                            });
                        });
                    });
                }
            }
        });
    }

    fn chat(&mut self, ui: &mut Ui, st: &State, ch: i64) {
        Panel::bottom("escrever").frame(Frame::new().inner_margin(Margin { top: 10, ..Default::default() })).show_separator_line(false).show(ui, |ui| {
            Frame::new().fill(CARD).corner_radius(16).inner_margin(Margin { left: 6, right: 6, top: 5, bottom: 5 }).show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let sent = tool(ui, Icon::Send, "Enviar mensagem", if self.form.draft.trim().is_empty() { Tone::Quiet } else { Tone::Accent }).clicked();
                    let hint = format!("Escreva para {}", st.channel_name(ch));
                    let edit = TextEdit::multiline(&mut self.form.draft)
                        .hint_text(hint)
                        .desired_rows(1)
                        .background_color(CARD)
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(12, 9))
                        .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter));
                    // O cartão em volta já é a moldura.
                    let r = ui.scope(|ui| {
                        ui.visuals_mut().selection.stroke = Stroke::NONE;
                        ui.add(edit)
                    }).inner;
                    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                    if (enter || sent) && !self.form.draft.trim().is_empty() && self.online {
                        let t = std::mem::take(&mut self.form.draft);
                        self.send_text(ch, t);
                        r.request_focus();
                    }
                });
            });
        });
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let list = self.messages.get(&ch).cloned().unwrap_or_default();
            let owner = st.servers.iter().any(|s| self.is_me(s.owner) && s.channels.iter().any(|c| c.id == ch));
            if list.is_empty() {
                return empty(ui, Icon::Chat, "Nada por aqui ainda", "Mande a primeira mensagem e comece a prosa. Ela sai cifrada de ponta a ponta.");
            }
            ScrollArea::vertical().id_salt(ch).stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if !self.complete.contains(&ch) {
                    ui.vertical_centered(|ui| {
                        if button(ui, None, "Ver mensagens mais antigas", Tone::Quiet, 0.0).clicked() {
                            self.load_history(ch, list.first().map(|m| m.id));
                        }
                    });
                }
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
                let (today, _) = clock(now);
                let mut last: Option<(&Msg, String)> = None;
                for m in &list {
                    let (day, hour) = clock(m.ts);
                    if last.as_ref().is_none_or(|(_, d)| *d != day) {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                        let g = ui.painter().text(r.center(), Align2::CENTER_CENTER, if day == today { "Hoje" } else { &day }, semi(12.5), DIM);
                        for (a, b) in [(r.left(), g.left() - 14.0), (g.right() + 14.0, r.right())] {
                            ui.painter().hline(a..=b, r.center().y, Stroke::new(1.0, CARD));
                        }
                    }
                    let same = last.as_ref().is_some_and(|(l, d)| l.user == m.user && m.ts - l.ts < 300_000 && *d == day);
                    if !same {
                        ui.add_space(8.0);
                    }
                    let back = ui.painter().add(Shape::Noop);
                    let r = Frame::new().inner_margin(Margin { left: 8, right: 8, top: 3, bottom: 3 }).show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            if same {
                                ui.add_space(54.0);
                            } else {
                                face(ui, m.user, &m.name, 40.0, None, SURFACE);
                                ui.add_space(14.0);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.spacing_mut().interact_size.y = 18.0;
                                if !same {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&m.name).font(bold(15.0)).color(tint(m.user).0));
                                        ui.add_space(8.0);
                                        ui.label(dim(hour).small());
                                    });
                                }
                                let text = RichText::new(&m.text);
                                ui.add(egui::Label::new(if m.seal == "closed" { text.color(DIM).italics() } else { text }).wrap().selectable(true));
                                if m.seal == "plain" {
                                    ui.label(dim("Sem cifra de ponta a ponta").small());
                                }
                            });
                        });
                    });
                    let full = Rect::from_x_y_ranges(ui.max_rect().x_range(), r.response.rect.y_range());
                    let hit = ui.interact(full, ui.scope_id().with(m.id), Sense::hover());
                    if hit.contains_pointer() {
                        ui.painter().set(back, Shape::rect_filled(full, 10.0, CARD.gamma_multiply(0.6)));
                        if self.is_me(m.user) || owner {
                            let at = Rect::from_min_size(pos2(full.right() - 36.0, full.top() + 1.0), vec2(28.0, 28.0));
                            // Um filho solto não empurra a lista.
                            let mut over = ui.new_child(egui::UiBuilder::new().max_rect(at));
                            let del = icon_button(&mut over, Icon::Trash, "Apagar mensagem", vec2(28.0, 26.0), 9.0, Tone::Off);
                            if del.clicked() {
                                self.dialog = Some(Dialog::Confirm { text: "Apagar esta mensagem para todos?".into(), op: json!({ "op": "msg_delete", "msg": m.id }) });
                            }
                        }
                    }
                    last = Some((m, day));
                }
                ui.add_space(6.0);
            });
        });
    }

    // ---- palco da chamada ----

    /// Há imagem na chamada que está aberta agora?
    fn video_on(&self) -> bool {
        self.call.as_ref().is_some_and(|c| Some(c.channel) == self.channel) && self.textures.keys().any(|k| k.0 != 0)
    }

    /// Opacidade do que flutua sobre o vídeo: aparece com o mouse em cima e some
    /// quando ele sai ou fica parado longe da barra.
    fn chrome(&self, ui: &Ui, area: Rect, bar: Rect) -> f32 {
        let (at, still) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.time_since_last_movement()));
        let pointed = self.dialog.is_none() && at.is_some_and(|p| area.contains(p) && (still < 2.5 || bar.contains(p)));
        // Quem usa o teclado também precisa ver onde está.
        let keyed = ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| bar.contains_rect(r.rect));
        ui.ctx().animate_bool_with_time(ui.scope_id().with("flutuantes"), pointed || keyed, 0.16)
    }

    fn dock_rect(area: Rect, view: bool) -> Rect {
        Rect::from_center_size(pos2(area.center().x, area.bottom() - 46.0), vec2(if view { 390.0 } else { 330.0 }, 68.0))
    }

    /// Barra de controles; `view` é o vídeo em destaque, que ganha o botão de tela cheia.
    fn dock(&mut self, ui: &mut Ui, bar: Rect, view: Option<(u32, u8)>, alpha: f32) {
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink(9.0)).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.set_opacity(alpha);
            // Segura os cliques que caem entre os botões.
            ui.interact(bar, ui.scope_id().with("barra"), Sense::click());
            ui.painter().add(shadow().as_shape(bar, 24.0));
            ui.painter().rect_filled(bar, 24.0, CARD.gamma_multiply(0.94));
            ui.spacing_mut().item_spacing.x = 10.0;
            self.voice_controls(ui, 50.0, Tone::Plain);
            self.call_controls(ui, 50.0);
            if let Some(k) = view {
                let full = self.form.fullscreen;
                if icon_button(ui, if full { Icon::Close } else { Icon::Expand }, if full { "Sair da tela cheia" } else { "Tela cheia" }, vec2(50.0, 50.0), 18.0, Tone::Plain).clicked() {
                    self.set_fullscreen((!full).then_some(k));
                }
            }
        });
    }

    fn stage(&mut self, ui: &mut Ui, st: &State, ch: i64) {
        let peers = st.peers(ch).to_vec();
        let Some(call) = &self.call else { return };
        let mut tiles: Vec<(&Peer, u8)> = peers.iter().filter(|p| p.screen).map(|p| (p, SCREEN)).collect();
        tiles.extend(peers.iter().map(|p| (p, CAMERA)));
        // Sem escolha, a tela que alguém está mostrando ganha o destaque.
        let shown = tiles.iter().find(|(p, k)| *k == SCREEN && p.conn != self.conn && !call.hidden.contains(&(p.conn, *k))).map(|(p, k)| (p.conn, *k));
        let chosen = call.focus.or(if call.grid { None } else { shown });
        let focus = chosen.and_then(|f| tiles.iter().position(|(p, k)| (p.conn, *k) == f));
        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        // Com vídeo, ele ocupa tudo e os controles flutuam por cima.
        let video = self.video_on();
        let area = if video { whole } else { Rect::from_min_max(whole.min, whole.max - vec2(0.0, 84.0)) };
        let has_picture = |t: &(&Peer, u8)| self.textures.contains_key(&(t.0.conn, t.1));
        // Quem não mostra nada vira um avatar sobre o vídeo em destaque.
        let mut small_faces = vec![];
        if let Some(f) = focus.filter(|f| has_picture(&tiles[*f])) {
            let key = (tiles[f].0.conn, tiles[f].1);
            tiles.retain(|t| {
                let stay = (t.0.conn, t.1) == key || has_picture(t);
                if !stay && t.1 == CAMERA {
                    small_faces.push(t.0);
                }
                stay
            });
        }
        let focus = chosen.and_then(|f| tiles.iter().position(|(p, k)| (p.conn, *k) == f));
        let gap = 12.0;
        let mut rects = vec![];
        if let Some(f) = focus {
            // Os outros vão para baixo ou, se sobra largura, para o lado.
            let n = (tiles.len() - 1) as f32;
            let side = area.width() > area.height() * 2.0;
            let h = if side { ((area.height() - gap * (n - 1.0)) / n.max(1.0)).min(118.0) } else { 96.0f32.min(area.height() * 0.25) };
            let small = vec2(h * 16.0 / 9.0, h);
            let room = if n == 0.0 {
                area
            } else if side {
                Rect::from_min_max(area.min, area.max - vec2(small.x + gap, 0.0))
            } else {
                Rect::from_min_max(area.min, area.max - vec2(0.0, small.y + gap))
            };
            // Quadro do tamanho da imagem, sem faixas pretas.
            let shape = self.textures.get(&(tiles[f].0.conn, tiles[f].1)).map_or(vec2(16.0, 9.0), |t| t.resolution_vec2());
            let mut big = Rect::from_center_size(room.center(), shape * (room.width() / shape.x).min(room.height() / shape.y));
            let mut at = pos2((area.center().x - (n * (small.x + gap) - gap) / 2.0).max(area.left()), area.bottom() - small.y);
            if side && n > 0.0 {
                // Centraliza o conjunto: tela mais coluna.
                big = big.translate(vec2(area.center().x - (big.width() + gap + small.x) / 2.0 - big.left(), 0.0));
                at = pos2(big.right() + gap, (area.center().y - (n * (small.y + gap) - gap) / 2.0).max(area.top()));
            }
            for i in 0..tiles.len() {
                if i == f {
                    rects.push(big);
                } else {
                    rects.push(Rect::from_min_size(at, small));
                    at += if side { vec2(0.0, small.y + gap) } else { vec2(small.x + gap, 0.0) };
                }
            }
        } else {
            // Número de colunas que deixa os quadros 16:9 maiores.
            let n = tiles.len().max(1);
            let size = |cols: usize| {
                let rows = n.div_ceil(cols);
                let w = (area.width() - gap * (cols - 1) as f32) / cols as f32;
                let h = (area.height() - gap * (rows - 1) as f32) / rows as f32;
                w.min(h * 16.0 / 9.0)
            };
            let cols = (1..=n).max_by(|a, b| size(*a).total_cmp(&size(*b))).unwrap_or(1);
            let (w, rows) = (size(cols), n.div_ceil(cols));
            let h = w * 9.0 / 16.0;
            let top = area.center().y - (rows as f32 * (h + gap) - gap) / 2.0;
            for i in 0..tiles.len() {
                let (r, c) = (i / cols, i % cols);
                let in_row = if r == rows - 1 { n - r * cols } else { cols };
                let left = area.center().x - (in_row as f32 * (w + gap) - gap) / 2.0;
                rects.push(Rect::from_min_size(egui::pos2(left + c as f32 * (w + gap), top + r as f32 * (h + gap)), vec2(w, h)));
            }
        }
        let view = focus.map(|f| (tiles[f].0.conn, tiles[f].1)).filter(|k| video && self.textures.contains_key(k));
        let stage = focus.map_or(area, |f| rects[f]);
        let bar = Self::dock_rect(if video { stage } else { Rect::from_min_max(whole.min, whole.max + vec2(0.0, 12.0)) }, view.is_some());
        let alpha = if video { self.chrome(ui, whole, bar) } else { 1.0 };
        for ((p, k), r) in tiles.into_iter().zip(rects) {
            self.tile(ui, p, k, r, chosen == Some((p.conn, k)), alpha);
        }
        for (i, p) in small_faces.into_iter().enumerate() {
            let r = Rect::from_min_size(stage.right_top() + vec2(-60.0 - 56.0 * i as f32, 12.0), vec2(48.0, 48.0));
            // Quem está falando aparece mesmo sem o mouse.
            let talk = self.talk_level(p) > 0.03;
            ui.set_opacity(if talk { 1.0 } else { alpha });
            self.tile(ui, p, CAMERA, r, false, 1.0);
            if p.muted || p.deaf {
                let at = r.right_bottom() - vec2(7.0, 7.0);
                ui.painter().circle_filled(at, 9.5, BASE);
                if p.deaf {
                    phones_off(ui.painter(), at, 12.0, RED, BASE);
                } else {
                    icon(ui.painter(), at, Icon::MicOff, 12.0, RED, true);
                }
            }
            ui.set_opacity(1.0);
        }
        self.dock(ui, bar, view, alpha);
    }

    fn tile(&mut self, ui: &mut Ui, p: &Peer, kind: u8, r: Rect, big: bool, alpha: f32) {
        let key = (p.conn, kind);
        let mine = p.conn == self.conn;
        let live = if kind == SCREEN { p.screen } else { p.cam };
        let hidden = self.call.as_ref().is_some_and(|c| c.hidden.contains(&key));
        let label = match (kind, mine) {
            (SCREEN, true) => "Sua tela".to_string(),
            (SCREEN, false) => format!("Tela de {}", p.name),
            (_, true) => format!("{} (você)", p.name),
            _ => p.name.clone(),
        };
        let resp = ui.interact(r, ui.scope_id().with(key), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let full = self.form.fullscreen;
        let round = if full { 0.0 } else { 18.0f32.min(r.height() * 0.16) };
        let painter = ui.painter_at(r.expand(4.0));
        let picture = self.textures.get(&key).filter(|_| live);
        match picture {
            Some(t) => {
                painter.rect_filled(r, round, Color32::BLACK);
                let s = t.resolution_vec2();
                let k = (r.width() / s.x).min(r.height() / s.y);
                let img = Rect::from_center_size(r.center(), s * k);
                // Arredonda só os cantos em que a imagem encosta na borda.
                let fits = (img.width() - r.width()).abs() < 1.0 && (img.height() - r.height()).abs() < 1.0;
                egui::Image::new(t).corner_radius(if fits { round } else { 0.0 }).paint_at(ui, img);
            }
            None if kind == SCREEN => {
                gradient(&painter, r, round, CARD, BASE);
                if r.height() > 120.0 {
                    icon(&painter, r.center() - vec2(0.0, 14.0), if hidden { Icon::Hidden } else { Icon::Screen }, 34.0, DIM, true);
                    painter.text(r.center() + vec2(0.0, 22.0), Align2::CENTER_CENTER, if hidden { "Transmissão escondida" } else { "Carregando a transmissão…" }, body(14.5), DIM);
                }
            }
            None => {
                let (a, b) = tint(p.user);
                gradient(&painter, r, round, mix(BASE, mix(a, b, 0.5), 0.46), mix(BASE, b, 0.26));
                let size = (r.height() * 0.40).clamp(26.0, 116.0);
                // No quadro pequeno, sobe para dar lugar ao nome.
                let up = if r.height() < 150.0 && r.height() > 70.0 { r.height() * 0.13 } else { 0.0 };
                avatar(&painter, Rect::from_center_size(r.center() - vec2(0.0, up), vec2(size, size)), p.user, &p.name, None, CARD);
            }
        }
        let talk = ui.ctx().animate_bool(ui.scope_id().with((key, "fala")), kind == CAMERA && self.talk_level(p) > 0.03);
        if talk > 0.0 {
            painter.rect_stroke(r, round, Stroke::new(3.0 * talk, GREEN), StrokeKind::Inside);
        }
        if r.height() <= 70.0 {
            resp.clone().on_hover_text(&label);
        } else {
            let mut painter = painter.clone();
            if picture.is_some() {
                painter.multiply_opacity(alpha);
            }
            let off = kind == CAMERA && (p.muted || p.deaf);
            let g = painter.layout_no_wrap(label, semi(13.5), TEXT);
            let w = g.size().x + if off { 44.0 } else { 22.0 };
            let pill = Rect::from_min_size(r.left_bottom() + if r.height() < 150.0 { vec2(7.0, -35.0) } else { vec2(10.0, -38.0) }, vec2(w, 28.0));
            painter.rect_filled(pill, 14.0, Color32::from_black_alpha(150));
            if off {
                let at = pos2(pill.left() + 17.0, pill.center().y);
                if p.deaf {
                    phones_off(&painter, at, 15.0, RED, Color32::from_black_alpha(190));
                } else {
                    icon(&painter, at, Icon::MicOff, 15.0, RED, true);
                }
            }
            painter.galley(pos2(pill.right() - 11.0 - g.size().x, pill.center().y - g.size().y / 2.0), g, TEXT);
        }
        if resp.double_clicked() && live {
            self.set_fullscreen((!full).then_some(key));
        } else if resp.clicked() && live {
            if let Some(c) = &mut self.call {
                (c.focus, c.grid) = if big { (None, true) } else { (Some(key), false) };
            }
        }
        resp.context_menu(|ui| {
            if live && item(ui, Icon::Expand, "Tela cheia", false).clicked() {
                self.set_fullscreen(Some(key));
            }
            if mine {
                return;
            }
            if live && item(ui, Icon::Hidden, if hidden { "Voltar a assistir" } else { "Parar de assistir" }, false).clicked() {
                if let Some(c) = &mut self.call {
                    if !c.hidden.remove(&key) {
                        c.hidden.insert(key);
                    }
                }
            }
            caption(ui, &format!("Volume de {}", p.name), 0);
            let v = self.volumes.entry(p.user).or_insert(1.0);
            ui.add(egui::Slider::new(v, 0.0..=2.0).custom_formatter(percent));
        });
    }

    fn set_fullscreen(&mut self, k: Option<(u32, u8)>) {
        self.form.fullscreen = k.is_some();
        if let (Some(c), Some(k)) = (&mut self.call, k) {
            c.focus = Some(k);
            c.hidden.remove(&k);
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(k.is_some()));
    }

    fn fullscreen(&mut self, ui: &mut Ui, st: &State) {
        let focus = self.call.as_ref().and_then(|c| c.focus);
        let peer = focus.and_then(|f| st.voice.values().flatten().find(|p| p.conn == f.0).cloned());
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let (Some(k), Some(p), false) = (focus, peer, esc) else { return self.set_fullscreen(None) };
        egui::CentralPanel::default().frame(Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
            let r = ui.max_rect();
            let bar = Self::dock_rect(r, true);
            let alpha = self.chrome(ui, r, bar);
            self.tile(ui, &p, k.1, r, true, alpha);
            self.dock(ui, bar, Some(k), alpha);
            if alpha == 0.0 {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            }
        });
        // `tile` alterna o destaque no clique; em tela cheia ele fica.
        match &mut self.call {
            Some(c) => c.focus = Some(k),
            None => self.set_fullscreen(None),
        }
    }

    // ---- janelas ----

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(d) = self.dialog.clone() else { return };
        let frame = Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, CARD)).corner_radius(22).inner_margin(Margin::same(26)).shadow(shadow());
        let m = egui::Modal::new(egui::Id::unique("janela")).backdrop_color(Color32::from_black_alpha(165)).frame(frame).show(ctx, |ui| {
            ui.set_width(if d == Dialog::Share || d == Dialog::Settings { 560.0 } else { 400.0 });
            match &d {
                Dialog::Settings => self.settings(ui),
                Dialog::Share => self.share(ui),
                Dialog::Add => self.add_server(ui),
                Dialog::NewChannel(s) => self.new_channel(ui, *s),
                Dialog::Code(user) => {
                    let who = self.state.as_ref().and_then(|s| s.people().find(|p| p.id == *user).cloned()).unwrap_or_default();
                    ui.label(RichText::new("Código de segurança").font(bold(22.0)));
                    if who.changed {
                        ui.add(egui::Label::new(format!("A chave de {} mudou. Isso acontece quando a pessoa troca de aparelho ou outra pessoa pega o nome, mas também se quem criou a rede tentar se passar por ela.", who.name)).wrap());
                    }
                    ui.add(egui::Label::new(dim(format!("Compare com {} por outro meio, como uma ligação comum. Se o código for igual nos dois aparelhos, ninguém está no meio.", who.name))).wrap());
                    ui.add_space(6.0);
                    let code = self.safe.as_ref().ok().and_then(|s| s.code(*user));
                    let has = code.is_some();
                    let shown = code.unwrap_or_else(|| "Essa pessoa ainda não entrou com a versão nova do Prosa.".into());
                    ui.add(egui::Label::new(strong(shown, 19.0)).wrap().selectable(true));
                    ui.add_space(10.0);
                    if who.changed && has {
                        if let Some(yes) = self.answer(ui, "Confiar na chave nova", Tone::Accent, true) {
                            if yes {
                                self.request(json!({ "op": "_trust", "user": user }));
                            }
                            self.dialog = None;
                        }
                    } else {
                        let w = ui.available_width();
                        if button(ui, None, "Fechar", Tone::Plain, w).clicked() {
                            self.dialog = None;
                        }
                    }
                }
                Dialog::Forget(target) => {
                    let name = self.cfg.networks.iter().find(|n| n.target == *target).map(|n| n.name.clone()).unwrap_or_default();
                    ui.add(egui::Label::new(strong(format!("Remover {name} da lista?"), 18.0)).wrap());
                    ui.add(egui::Label::new(dim(if target.is_empty() {
                        "Sua rede e as mensagens continuam guardadas neste computador. Este nome continua reservado: para voltar, você vai precisar usar outro."
                    } else {
                        "Este nome continua reservado: para voltar a essa rede, você vai precisar do link dela e de outro nome."
                    })).wrap());
                    ui.add_space(10.0);
                    if let Some(yes) = self.answer(ui, "Remover", Tone::Danger, true) {
                        if yes {
                            self.forget(target);
                        }
                        self.dialog = None;
                    }
                }
                Dialog::Confirm { text, op } => {
                    ui.add(egui::Label::new(strong(text, 18.0)).wrap());
                    ui.add_space(10.0);
                    if let Some(yes) = self.answer(ui, "Confirmar", Tone::Danger, true) {
                        if yes && op["op"] == "logout" {
                            self.logout();
                        } else if yes {
                            self.request(op.clone());
                        }
                        self.dialog = None;
                    }
                }
            }
        });
        if m.should_close() && self.dialog.as_ref() == Some(&d) {
            self.dialog = None;
        }
        if d == Dialog::Settings && self.dialog != Some(Dialog::Settings) {
            self.audio.shared.listen_self.store(false, Relaxed);
            self.stop_preview();
            self.cfg.save();
        }
    }

    /// Par de botões no pé da janela: `Some(true)` confirma, `Some(false)` cancela.
    fn answer(&self, ui: &mut Ui, text: &str, tone: Tone, enabled: bool) -> Option<bool> {
        let half = (ui.available_width() - 8.0) / 2.0;
        ui.horizontal(|ui| {
            let no = button(ui, None, "Cancelar", Tone::Plain, half).clicked();
            let yes = ui.add_enabled_ui(enabled, |ui| button(ui, None, text, tone, half)).inner.clicked();
            if yes { Some(true) } else { no.then_some(false) }
        }).inner
    }

    fn add_server(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Criar um servidor").font(bold(22.0)));
        ui.label(dim("Um canto com canais de texto e de voz para a sua turma."));
        field(ui, "Nome do servidor", &mut self.form.text, "Turma do sábado");
        ui.add_space(4.0);
        let w = ui.available_width();
        if button(ui, None, "Criar servidor", Tone::Accent, w).clicked() {
            let t = self.form.text.clone();
            self.create_server(&t);
        }
        ui.add_space(14.0);
        ui.label(strong("Recebeu um convite?", 16.0));
        field(ui, "Código do convite", &mut self.form.friend, "");
        ui.add_space(4.0);
        if button(ui, None, "Entrar no servidor", Tone::Plain, w).clicked() {
            let t = std::mem::take(&mut self.form.friend);
            self.join_server(&t);
        }
    }

    fn new_channel(&mut self, ui: &mut Ui, server: i64) {
        ui.label(RichText::new("Novo canal").font(bold(22.0)));
        let w = ui.available_width();
        segments(ui, &mut self.form.voice, &[(false, "Texto", Some(Icon::Text)), (true, "Voz e vídeo", Some(Icon::Voice))], w);
        field(ui, "Nome do canal", &mut self.form.text, "");
        ui.add_space(8.0);
        match self.answer(ui, "Criar canal", Tone::Accent, true) {
            Some(true) => {
                let kind = if self.form.voice { "voice" } else { "text" };
                self.request(json!({ "op": "channel_create", "server": server, "name": self.form.text, "kind": kind }));
                self.dialog = None;
            }
            Some(false) => self.dialog = None,
            None => {}
        }
    }

    fn share(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("O que você quer mostrar?").font(bold(22.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.loading_sources {
                    ui.add(egui::Spinner::new().color(AMBER));
                } else if tool(ui, Icon::Refresh, "Atualizar lista", Tone::Quiet).clicked() {
                    self.load_sources();
                }
            });
        });
        let kinds = [("monitor", "Tela inteira", Some(Icon::Monitor)), ("window", "Janela", Some(Icon::Window)), ("game", "Jogo", Some(Icon::Game))];
        let mut kind = kinds.iter().find(|k| k.0 == self.form.share_kind).map_or("monitor", |k| k.0);
        let w = ui.available_width();
        if segments(ui, &mut kind, &kinds, w) {
            self.form.share_kind = kind.into();
            self.form.share_id.clear();
            // De tela inteira, o som do PC levaria junto a voz da chamada.
            self.form.share_audio = kind != "monitor";
        }
        if kind == "game" {
            ui.add(egui::Label::new(RichText::new("O modo jogo entra no processo do jogo, como o OBS faz. Em jogos com anti-cheat, prefira Janela.").small().color(AMBER)).wrap());
        }
        let list: Vec<Value> = self.sources.as_ref().and_then(|s| s[kind].as_array().cloned()).unwrap_or_default();
        if self.form.share_id.is_empty() && kind == "monitor" {
            self.form.share_id = list.first().and_then(|v| v["id"].as_str()).unwrap_or("").into();
        }
        Frame::new().fill(BASE).corner_radius(16).inner_margin(Margin::same(6)).show(ui, |ui| {
            ScrollArea::vertical().max_height(190.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for v in &list {
                    let (id, name) = (v["id"].as_str().unwrap_or(""), v["name"].as_str().unwrap_or(""));
                    let i = kinds.iter().find(|k| k.0 == kind).and_then(|k| k.2);
                    if (Nav { text: name, icon: i, face: None, note: "", note_color: DIM, selected: self.form.share_id == id, news: false }).show(ui).clicked() {
                        self.form.share_id = id.into();
                    }
                }
                if list.is_empty() {
                    ui.add_space(6.0);
                    ui.label(dim(if self.loading_sources { "  Procurando…" } else { "  Nada encontrado." }));
                    ui.add_space(6.0);
                }
            });
        });
        ui.add_space(2.0);
        let c = &mut self.cfg;
        ui.horizontal(|ui| {
            let half = (w - 8.0) / 2.0;
            for (label, now, list) in [
                ("Resolução", &mut c.height, &[(720, "720p", None), (1080, "1080p", None), (1440, "1440p", None), (2160, "4K", None)][..]),
                ("Quadros por segundo", &mut c.fps, &[(30, "30", None), (60, "60", None), (120, "120", None)][..]),
            ] {
                ui.allocate_ui(vec2(half, 80.0), |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(label).font(semi(13.0)).color(DIM));
                        ui.spacing_mut().button_padding.x = 4.0;
                        segments(ui, now, list, half);
                    });
                });
            }
        });
        slider(ui, "Qualidade", &mut c.bitrate, 1000..=40000, |v| format!("{:.1} Mbps", v / 1000.0));
        let watching = self.call.as_ref().map(|c| c.channel).map_or(0, |ch| self.state.as_ref().map_or(0, |s| s.peers(ch).len().saturating_sub(1)));
        if self.target.is_empty() && watching > 1 {
            ui.label(RichText::new(format!("Sua rede repassa para {watching} pessoas: até {:.0} Mbps de envio.", c.bitrate as f32 / 1000.0 * watching as f32)).small().color(AMBER));
        }
        self.encoder_choice(ui);
        switch(ui, &mut self.form.share_audio, if kind == "monitor" { "Enviar o som do PC (inclui as vozes da chamada)" } else { "Enviar o som deste programa" });
        ui.add_space(8.0);
        match self.answer(ui, "Transmitir", Tone::Accent, !self.form.share_id.is_empty()) {
            Some(true) => self.share_screen(),
            Some(false) => self.dialog = None,
            None => {}
        }
    }

    fn encoder_choice(&mut self, ui: &mut Ui) {
        let list: Vec<Value> = self.sources.as_ref().and_then(|s| s["encoders"].as_array().cloned()).unwrap_or_default();
        let mut options = vec![(String::new(), "Automático (placa de vídeo primeiro)".to_string())];
        options.extend(list.iter().map(|e| (e["id"].as_str().unwrap_or("").to_string(), e["name"].as_str().unwrap_or("").to_string())));
        select(ui, "Codificador de vídeo", &mut self.cfg.encoder, &options);
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Ajustes").font(bold(24.0)));
        let tall = (ui.ctx().content_rect().height() - 230.0).clamp(240.0, 640.0);
        ScrollArea::vertical().max_height(tall).show(ui, |ui| {
            let (mut reopen, mut changed) = (false, false);
            let named = |l: &[String]| -> Vec<(String, String)> { std::iter::once((String::new(), "Padrão do Windows".to_string())).chain(l.iter().map(|d| (d.clone(), d.clone()))).collect() };
            card(ui, Icon::Mic, "Microfone", |ui| {
                reopen |= select(ui, "Aparelho", &mut self.cfg.input, &named(&self.devices.0));
                changed |= slider(ui, "Volume", &mut self.cfg.in_gain, 0.0..=3.0, |v| format!("{:.0}%", v * 100.0));
                let w = ui.available_width();
                meter(ui, self.audio.shared.mic.get(), w);
                changed |= switch(ui, &mut self.cfg.denoise, "Reduzir ruído de fundo").changed();
                let mut on = self.audio.shared.listen_self.load(Relaxed);
                if switch(ui, &mut on, "Ouvir meu microfone").changed() {
                    self.audio.shared.listen_self.store(on, Relaxed);
                }
            });
            card(ui, Icon::Phones, "Fone", |ui| {
                reopen |= select(ui, "Aparelho", &mut self.cfg.output, &named(&self.devices.1));
                changed |= slider(ui, "Volume", &mut self.cfg.out_gain, 0.0..=2.0, |v| format!("{:.0}%", v * 100.0));
                ui.add(egui::Label::new(dim("Use fone de ouvido: com caixa de som, os outros podem ouvir a própria voz voltando.").small()).wrap());
                for e in &self.audio.errors {
                    ui.label(RichText::new(e).color(RED));
                }
            });
            card(ui, Icon::Camera, "Câmera", |ui| {
                let cams: Vec<Value> = self.sources.as_ref().and_then(|s| s["camera"].as_array().cloned()).unwrap_or_default();
                let mut list = vec![(String::new(), if cams.is_empty() { "Nenhuma câmera encontrada" } else { "Nenhuma escolhida" }.to_string())];
                list.extend(cams.iter().map(|v| (v["id"].as_str().unwrap_or("").to_string(), v["name"].as_str().unwrap_or("").to_string())));
                if !self.cfg.camera.is_empty() && !list.iter().any(|l| l.0 == self.cfg.camera) {
                    list.push((self.cfg.camera.clone(), self.cfg.camera_name.clone()));
                }
                if select(ui, "Aparelho", &mut self.cfg.camera, &list) {
                    self.cfg.camera_name = list.iter().find(|l| l.0 == self.cfg.camera).map(|l| l.1.clone()).unwrap_or_default();
                    self.stop_preview();
                }
                if let Some(t) = self.textures.get(&(0, CAMERA)) {
                    ui.add(egui::Image::new(t).max_width(ui.available_width()).corner_radius(14));
                }
                ui.horizontal(|ui| {
                    if self.preview.is_some() {
                        if button(ui, None, "Parar teste", Tone::Plain, 0.0).clicked() {
                            self.stop_preview();
                        }
                    } else if !self.cfg.camera.is_empty() && !self.shares.contains_key(&CAMERA) && button(ui, Some(Icon::Camera), "Testar câmera", Tone::Plain, 0.0).clicked() {
                        self.start_preview();
                    }
                    if self.loading_sources {
                        ui.add(egui::Spinner::new().color(AMBER));
                    } else if button(ui, Some(Icon::Refresh), "Procurar câmeras", Tone::Quiet, 0.0).clicked() {
                        self.load_sources();
                    }
                });
                self.encoder_choice(ui);
            });
            card(ui, Icon::People, "Conta", |ui| {
                ui.horizontal(|ui| {
                    if button(ui, None, "Trocar de rede", Tone::Plain, 0.0).clicked() {
                        self.dialog = None;
                        self.leave_network();
                    }
                    if button(ui, Some(Icon::Leave), "Sair da conta", Tone::Off, 0.0).clicked() {
                        self.dialog = Some(Dialog::Confirm { text: "Sair da conta? O nome fica livre: outra pessoa pode entrar com ele nesta rede. Suas mensagens cifradas só abrem neste aparelho.".into(), op: json!({ "op": "logout" }) });
                    }
                });
            });
            if changed {
                self.apply_audio();
            }
            if reopen {
                self.reopen_audio();
            }
        });
        ui.add_space(6.0);
        let w = ui.available_width();
        if button(ui, None, "Pronto", Tone::Accent, w).clicked() {
            self.dialog = None;
        }
    }

    fn overlays(&mut self, ctx: &egui::Context) {
        if let (Some((ch, from)), Some(st)) = (self.ringing, self.state.clone()) {
            let name = st.dms.iter().find(|d| d.user.id == from).map(|d| d.user.name.clone()).unwrap_or_default();
            let frame = Frame::new().fill(CARD).stroke(Stroke::new(1.0, LIFT)).corner_radius(22).inner_margin(Margin::same(16)).shadow(shadow());
            egui::Window::new("chamada").title_bar(false).resizable(false).anchor(Align2::CENTER_TOP, [0.0, 70.0]).frame(frame).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    face(ui, from, &name, 48.0, None, CARD);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add_space(4.0);
                        ui.label(strong(&name, 17.0));
                        ui.label(dim("está ligando para você").small());
                    });
                    ui.add_space(20.0);
                    let mut answer = None;
                    if button(ui, Some(Icon::Call), "Atender", Tone::Go, 0.0).clicked() {
                        answer = Some(false);
                    }
                    if !self.cfg.camera.is_empty() && icon_button(ui, Icon::Camera, "Atender com câmera", vec2(44.0, 40.0), 12.0, Tone::Plain).clicked() {
                        answer = Some(true);
                    }
                    if icon_button(ui, Icon::Hangup, "Recusar chamada", vec2(48.0, 40.0), 12.0, Tone::Danger).clicked() {
                        self.request(json!({ "op": "call_decline", "channel": ch }));
                        self.set_ring(None);
                    }
                    if let Some(camera) = answer {
                        (self.view, self.dialog) = (View::Friends, None);
                        self.open_channel(ch);
                        self.join_call(ch);
                        if camera && !self.shares.contains_key(&CAMERA) {
                            self.toggle_camera();
                        }
                    }
                });
            });
        }
        if let Some((t, at)) = &self.toast {
            if at.elapsed().as_secs() >= 6 {
                self.toast = None;
                return;
            }
            egui::Area::new(egui::Id::unique(("aviso", t))).default_width(520.0).order(egui::Order::Tooltip).anchor(Align2::CENTER_BOTTOM, [0.0, -24.0]).show(ctx, |ui| {
                Frame::new().fill(TEXT).corner_radius(14).inner_margin(Margin::symmetric(20, 12)).shadow(shadow()).show(ui, |ui| ui.label(RichText::new(t).font(semi(14.5)).color(INK)));
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

fn percent(v: f64, _: std::ops::RangeInclusive<usize>) -> String {
    format!("{:.0}%", v * 100.0)
}

/// Aba do topo, com a inicial do servidor.
fn tab(ui: &mut Ui, id: Option<i64>, text: &str, on: bool, news: bool) -> egui::Response {
    let g = ui.painter().layout_no_wrap(text.into(), semi(15.0), TEXT);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 58.0, 40.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    let h = ui.ctx().animate_bool(resp.id, on || resp.hovered());
    ui.painter().rect_filled(r, 14.0, mix(BASE, if on { LIFT } else { CARD }, h));
    let at = pos2(r.left() + 22.0, r.center().y);
    match id {
        Some(id) => avatar(ui.painter(), Rect::from_center_size(at, vec2(24.0, 24.0)), id + 3, text, None, BASE),
        None => icon(ui.painter(), at, Icon::People, 21.0, if on { AMBER } else { mix(DIM, TEXT, h) }, on),
    }
    ui.painter().galley_with_override_text_color(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, if on { TEXT } else { mix(DIM, TEXT, 0.3 + 0.7 * h) });
    if news {
        ui.painter().circle_filled(r.right_top() + vec2(-9.0, 9.0), 7.0, BASE);
        ui.painter().circle_filled(r.right_top() + vec2(-9.0, 9.0), 4.5, AMBER);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Linha de menu.
fn item(ui: &mut Ui, i: Icon, text: &str, danger: bool) -> egui::Response {
    let color = if danger { RED } else { TEXT };
    let g = ui.painter().layout_no_wrap(text.into(), body(14.5), color);
    let (r, resp) = ui.allocate_exact_size(vec2((g.size().x + 54.0).max(210.0), 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 9.0, LIFT);
    }
    icon(ui.painter(), pos2(r.left() + 20.0, r.center().y), i, 17.0, color, false);
    ui.painter().galley(pos2(r.left() + 40.0, r.center().y - g.size().y / 2.0), g, color);
    if resp.clicked() {
        ui.close();
    }
    resp
}

fn chip(ui: &mut Ui, i: Icon, text: &str) {
    let g = ui.painter().layout_no_wrap(text.into(), semi(12.5), AMBER);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 42.0, 28.0), Sense::hover());
    ui.painter().rect_filled(r, 14.0, CARD);
    icon(ui.painter(), pos2(r.left() + 18.0, r.center().y), i, 15.0, AMBER, true);
    ui.painter().galley(pos2(r.left() + 31.0, r.center().y - g.size().y / 2.0), g, AMBER);
}

fn card(ui: &mut Ui, i: Icon, title: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new().fill(CARD).corner_radius(18).inner_margin(Margin::same(18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            icon(ui.painter(), r.center(), i, 21.0, AMBER, true);
            ui.label(strong(title, 17.0));
        });
        add(ui);
    });
    ui.add_space(4.0);
}

fn slider<N: egui::emath::Numeric>(ui: &mut Ui, label: &str, now: &mut N, range: std::ops::RangeInclusive<N>, show: impl Fn(f64) -> String) -> bool {
    ui.horizontal(|ui| {
        let l = ui.label(RichText::new(label).font(semi(13.0)).color(DIM));
        let value = show(now.to_f64());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.allocate_ui_with_layout(vec2(76.0, 30.0), Layout::right_to_left(Align::Center), |ui| ui.label(strong(value, 14.0)));
            ui.spacing_mut().slider_width = ui.available_width() - 12.0;
            ui.visuals_mut().selection.bg_fill = EMBER;
            ui.visuals_mut().widgets.inactive.bg_fill = LIFT;
            ui.visuals_mut().widgets.inactive.fg_stroke.color = TEXT;
            ui.add(egui::Slider::new(now, range).show_value(false)).labelled_by(l.id).changed()
        }).inner
    }).inner
}

fn select(ui: &mut Ui, label: &str, now: &mut String, list: &[(String, String)]) -> bool {
    let before = now.clone();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let l = ui.label(RichText::new(label).font(semi(13.0)).color(DIM));
        let shown = list.iter().find(|o| o.0 == *now).or(list.first()).map(|o| o.1.clone()).unwrap_or_default();
        let w = ui.available_width();
        egui::ComboBox::from_id_salt((label, list.len())).width(w).truncate().selected_text(shown).show_ui(ui, |ui| {
            for (v, t) in list {
                ui.selectable_value(now, v.clone(), t);
            }
        }).response.labelled_by(l.id);
    });
    *now != before
}
