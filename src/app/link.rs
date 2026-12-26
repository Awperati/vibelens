//! Linking a phone: a code to scan, and the phones that are allowed in.

use super::{App, tall, theme, window};
use crate::phone::{Host, State};
use eframe::egui::{self, Color32, RichText, Sense, Ui, vec2};

const DOWNLOADS: &str = "https://github.com/Awperati/vibelens/releases/latest";

impl App {
    pub(super) fn phone_window(&mut self, ctx: &egui::Context) {
        if !self.phone_open {
            return;
        }
        let state = self.host.state();
        let mut remove = None;
        let modal = window("phone", ctx).show(ctx, |ui| {
            ui.set_width(480.0);
            theme::title(ui, self.t("ui_phone_title"), 20.0);
            theme::muted(ui, self.t("ui_phone_body"));
            ui.add_space(10.0);
            tall(ui, |ui| {
                match &state {
                    State::Off | State::Failed(_) => {
                        if let State::Failed(why) = &state {
                            let text = self.fill("ui_problem", &[("why", why)]);
                            ui.add(egui::Label::new(RichText::new(text).color(theme::colors(ui).flag)).wrap());
                        }
                        if theme::primary(ui, self.t("ui_phone_turn_on")).clicked() {
                            self.host.switch_on();
                        }
                    }
                    State::Starting => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(self.t("ui_phone_starting"));
                        });
                    }
                    State::Ready => self.invite(ui),
                }
                ui.add_space(10.0);
                theme::title(ui, self.t("ui_phone_linked"), 13.0);
                if self.phones.is_empty() {
                    theme::muted(ui, self.t("ui_phone_none"));
                }
                for p in &self.phones {
                    ui.horizontal(|ui| {
                        ui.label(&p.name);
                        if theme::quiet(ui, self.t("ui_phone_remove")).clicked() {
                            remove = Some(p.id);
                        }
                    });
                }
                ui.add_space(6.0);
                theme::muted(ui, self.t("ui_phone_relay"));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let close = theme::primary(ui, self.t("ui_close")).clicked();
                if matches!(state, State::Starting | State::Ready)
                    && ui.button(self.t("ui_phone_turn_off")).clicked()
                    && let Err(e) = self.host.switch_off()
                {
                    self.problem = Some(e);
                }
                close
            })
            .inner
        });
        if let Some(id) = remove {
            if let Err(e) = self.host.forget(id) {
                self.problem = Some(e);
            }
            self.phones = Host::phones();
        }
        if modal.inner || modal.should_close() {
            self.phone_open = false;
            // A code that is no longer on the screen must not work either.
            self.host.close_invite();
        }
    }

    fn invite(&self, ui: &mut Ui) {
        let Some(invite) = self.host.invite() else { return };
        let text = invite.text();
        ui.horizontal_top(|ui| {
            qr(ui, &text, &self.t("ui_phone_scan"));
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add(egui::Label::new(self.t("ui_phone_scan")).wrap());
                ui.add(egui::Hyperlink::from_label_and_url(self.t("ui_phone_get"), DOWNLOADS));
                if ui.button(self.t("ui_phone_copy")).clicked() {
                    ui.ctx().copy_text(text.clone());
                }
                theme::muted(ui, self.t("ui_phone_secret"));
            });
        });
    }
}

/// Always dark on white, whatever the theme, because some cameras cannot read the reverse.
fn qr(ui: &mut Ui, text: &str, name: &str) {
    let Ok(code) = qrcode::QrCode::new(text) else { return };
    let (n, dots) = (code.width(), code.to_colors());
    const EDGE: f32 = 4.0;
    let dot = (210.0 / (n as f32 + 2.0 * EDGE)).floor().max(3.0);
    let (r, response) = ui.allocate_exact_size(vec2(1.0, 1.0) * dot * (n as f32 + 2.0 * EDGE), Sense::hover());
    theme::named(response, name);
    ui.painter().rect_filled(r, 6.0, Color32::WHITE);
    for (i, _) in dots.iter().enumerate().filter(|(_, c)| **c == qrcode::Color::Dark) {
        let at = r.min + vec2((i % n) as f32 + EDGE, (i / n) as f32 + EDGE) * dot;
        ui.painter().rect_filled(egui::Rect::from_min_size(at, vec2(dot, dot)), 0.0, Color32::BLACK);
    }
}
