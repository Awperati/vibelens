//! New versions: looks for them, fetches them and offers to start again.

use super::{App, News, theme};
use crate::update::{self, AGAIN, NOW, PAGE};
use eframe::egui::{self, Ui};
use std::time::Instant;

#[derive(Clone, PartialEq)]
pub enum Version {
    Getting(String),
    /// In place. It is used from the next start on.
    Ready(String),
    /// There is one, but this copy cannot replace itself.
    Out(String),
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    /// Off in tests, which must not depend on what is on the internet.
    on: bool,
    looked: Option<Instant>,
    pub version: Option<Version>,
    pub start_again: bool,
}

impl App {
    pub(super) fn keep_updated(&mut self) {
        self.updates.on = true;
        if let Some(p) = update::place() {
            update::tidy(&p);
        }
    }

    pub(super) fn look_for_update(&mut self, ctx: &egui::Context) {
        let u = &self.updates;
        let busy = matches!(u.version, Some(Version::Getting(_) | Version::Ready(_)));
        if !u.on || busy || self.settings.no_updates || u.looked.is_some_and(|t| t.elapsed() < AGAIN) {
            return;
        }
        self.updates.looked = Some(Instant::now());
        let (send, ctx) = (self.send.clone(), ctx.clone());
        std::thread::spawn(move || {
            let tell = |v| {
                let _ = send.send(News::Version(v));
                ctx.request_repaint();
            };
            // Without internet there is nothing to say. The next look comes later.
            let Ok(Some(release)) = update::newer(NOW) else { return };
            let version = release.version.clone();
            let Some(place) = update::place() else { return tell(Version::Out(version)) };
            tell(Version::Getting(version.clone()));
            tell(match update::bring(&release, &place) {
                Ok(()) => Version::Ready(version),
                Err(e) => Version::Failed(e),
            });
        });
    }

    /// Closes the window and opens the new version. Unsaved changes are asked about first.
    fn start_again(&mut self, ctx: &egui::Context) {
        self.updates.start_again = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(super) fn update_button(&mut self, ui: &mut Ui) {
        let Some(Version::Ready(v)) = self.updates.version.clone() else { return };
        let hint = self.fill("ui_update_ready", &[("version", &v)]);
        if theme::primary(ui, self.t("ui_update_restart")).on_hover_text(hint).clicked() {
            self.start_again(ui.ctx());
        }
    }

    /// Which version this is, and whether it renews itself.
    pub(super) fn version_line(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            theme::muted(ui, format!("VibeLens {NOW}"));
            let mut on = !self.settings.no_updates;
            if ui.checkbox(&mut on, self.t("ui_update_auto")).changed() {
                self.change_settings(|s| s.no_updates = !on);
                self.updates.looked = None;
            }
        });
        match self.updates.version.clone() {
            None => {}
            Some(Version::Getting(v)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    theme::muted(ui, self.fill("ui_update_getting", &[("version", &v)]));
                });
            }
            Some(Version::Ready(v)) => {
                ui.horizontal(|ui| {
                    self.update_button(ui);
                    theme::muted(ui, self.fill("ui_update_ready", &[("version", &v)]));
                });
            }
            Some(Version::Out(v)) => {
                if theme::quiet(ui, self.fill("ui_update_out", &[("version", &v)])).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(PAGE));
                }
            }
            Some(Version::Failed(why)) => {
                theme::muted(ui, self.fill("ui_update_failed", &[("why", &why)]));
            }
        }
    }
}
