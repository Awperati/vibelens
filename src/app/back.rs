//! The way back: one step out of wherever the person is.

use super::map::Spot;
use super::{App, Screen, theme};
use eframe::egui::{self, Key, Modifiers, PointerButton, Response, Stroke, Ui, vec2};

/// Where the person was before going further into the project.
pub enum Step {
    Map(Spot),
    File(String),
}

impl App {
    /// The open file, or the one on its way from GitHub. `None` on the map.
    fn file_here(&self) -> Option<String> {
        self.fetching.clone().or_else(|| self.doc().map(|d| d.file.clone()))
    }

    /// Opens a file and remembers where the person came from.
    pub fn open_file(&mut self, ctx: &egui::Context, file: &str) {
        let from = self.file_here();
        if from.as_deref() == Some(file) {
            return self.show_file(ctx, file);
        }
        let on_map = from.is_none();
        let step = from.map_or_else(|| Step::Map(self.map.spot()), Step::File);
        self.show_file(ctx, file);
        // A file that could not be opened leaves everything as it was.
        if self.file_here().as_deref() == Some(file) {
            self.trail.push(step);
            if on_map {
                self.map.enter(file);
            }
        }
    }

    /// Back to the map, to the place the file was opened from.
    pub(super) fn leave_file(&mut self) {
        if self.file_here().is_none() {
            return;
        }
        while let Some(step) = self.trail.pop() {
            if let Step::Map(spot) = step {
                return self.show_map(Some(spot));
            }
        }
        self.show_map(None);
    }

    fn show_map(&mut self, spot: Option<Spot>) {
        self.keep_typing();
        let from = self.file_here();
        self.at = None;
        self.fetching = None;
        self.map.go_to(spot, from);
    }

    pub(super) fn can_go_back(&self) -> bool {
        match self.screen {
            Screen::ChooseAi => self.settings.prefs().asked,
            Screen::Welcome => self.project.is_some(),
            Screen::SetUp | Screen::Account | Screen::Main => true,
        }
    }

    pub(super) fn back(&mut self, ctx: &egui::Context) {
        if !self.can_go_back() {
            return;
        }
        match self.screen {
            Screen::ChooseAi => self.go_on(),
            Screen::SetUp => {
                self.stop_waiting();
                self.screen = Screen::ChooseAi;
            }
            Screen::Account => {
                if !self.close_account_step() {
                    self.screen = self.before_account.clone();
                    self.plan();
                }
            }
            Screen::Welcome => {
                self.stop_getting();
                self.screen = Screen::Main;
                // The language may be another one now.
                self.plan();
            }
            Screen::Main => match self.trail.pop() {
                Some(Step::File(f)) => self.show_file(ctx, &f),
                Some(Step::Map(spot)) => self.show_map(Some(spot)),
                None if self.file_here().is_some() || self.map.is_inside() => self.show_map(None),
                None => self.screen = Screen::Welcome,
            },
        }
    }

    /// The keys and the mouse button that mean "back" in a browser.
    pub(super) fn back_keys(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        // While typing, the same keys move through the words.
        let keys = !ctx.text_edit_focused() && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowLeft));
        if keys || ctx.input(|i| i.pointer.button_pressed(PointerButton::Extra1)) {
            self.back(ctx);
        }
    }
}

/// An arrow to the left. The word is always there for screen readers and as a hint.
pub fn arrow(ui: &mut Ui, word: &str) -> Response {
    let r = ui.add(egui::Button::new("").min_size(vec2(34.0, 30.0)));
    let (c, ink) = (r.rect.center(), Stroke::new(1.8, theme::colors(ui).ink));
    let tip = c - vec2(6.0, 0.0);
    ui.painter().line_segment([tip, c + vec2(6.5, 0.0)], ink);
    ui.painter().line(vec![tip + vec2(5.0, -5.0), tip, tip + vec2(5.0, 5.0)], ink);
    theme::named(r, word).on_hover_text(word)
}
