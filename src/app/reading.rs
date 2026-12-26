//! The file in plain words: a summary, then blocks that open into steps.

use super::{App, theme};
use crate::reader::Kind;
use crate::store::dedent;
use crate::words::plain;
use eframe::egui::{self, Color32, RichText, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};

/// Files with at most this many steps start with everything open.
const SHORT_FILE: usize = 14;
const INDENT: f32 = 20.0;

enum Act {
    Toggle(usize, bool),
    Pick(usize),
    Code(usize),
    Flag(usize),
    Retry,
    Rest,
    All(bool),
    Clash(bool),
}

impl App {
    pub(super) fn reading(&mut self, ui: &mut Ui) {
        let mut act = None;
        let at = self.at.unwrap_or(usize::MAX);
        if self.docs.get(at).is_none() {
            return;
        }
        ui.add_space(10.0);
        // Lines up with the page below. In a small window the buttons go below the search.
        let mut top = ui.available_rect_before_wrap();
        top.min.x += ((top.width() - 780.0) / 2.0).max(20.0);
        ui.scope_builder(UiBuilder::new().max_rect(top), |ui| {
            ui.horizontal_wrapped(|ui| {
                let hint = self.t("ui_find");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.find)
                        .hint_text(&hint)
                        .desired_width((ui.available_width() - 300.0).clamp(100.0, 220.0)),
                );
                theme::named(field, &hint);
                if theme::quiet(ui, self.t("ui_open_all")).clicked() {
                    act = Some(Act::All(true));
                }
                if theme::quiet(ui, self.t("ui_close_all")).clicked() {
                    act = Some(Act::All(false));
                }
            })
        });
        let shown = self.shown(at);
        let id = ("reading", self.docs[at].file.clone());
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
            let width = (ui.available_width() - 40.0).min(780.0);
            let side = ((ui.available_width() - width) / 2.0).max(20.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    if let Some(load) = self.clash_note(ui, at) {
                        act = Some(Act::Clash(load));
                    }
                    self.about(ui, at, &mut act);
                    ui.add_space(14.0);
                    if shown.is_empty() {
                        theme::muted(ui, self.t(if self.find.trim().is_empty() { "ui_empty" } else { "ui_no_match" }));
                    }
                    self.rows(ui, at, &shown, width, &mut act);
                    ui.add_space(120.0);
                });
            });
        });
        self.act(act);
    }

    /// The segments to draw: those whose surroundings are open, or those that match a search.
    fn shown(&self, at: usize) -> Vec<usize> {
        let doc = &self.docs[at];
        let find = self.find.trim().to_lowercase();
        if !find.is_empty() {
            let hit = |i: usize| {
                let item = &doc.items[i];
                let words = doc.words.get(&item.key).map(|w| format!("{} {}", w.title, w.say)).unwrap_or_default();
                let code = if item.steps > 0 { "" } else { doc.text.get(item.bytes.clone()).unwrap_or("") };
                format!("{words} {} {code}", plain(&doc.said[i])).to_lowercase().contains(&find)
            };
            return (0..doc.items.len()).filter(|i| hit(*i)).collect();
        }
        let mut out = vec![];
        let mut closed_above: Option<usize> = None;
        for (i, item) in doc.items.iter().enumerate() {
            if closed_above.is_some_and(|d| item.depth > d) {
                continue;
            }
            closed_above = None;
            out.push(i);
            if item.steps > 0 && !self.is_open(at, i) {
                closed_above = Some(item.depth);
            }
        }
        out
    }

    fn is_open(&self, at: usize, i: usize) -> bool {
        let doc = &self.docs[at];
        let item = &doc.items[i];
        let usual = !matches!(item.kind, Kind::Recipe | Kind::Event) || doc.items.len() <= SHORT_FILE;
        doc.open.get(&item.key).copied().unwrap_or(usual)
    }

    /// Says that another program changed the file. `true` to load that, `false` to keep one's own.
    pub(super) fn clash_note(&self, ui: &mut Ui, at: usize) -> Option<bool> {
        if !self.docs[at].clash {
            return None;
        }
        let (mut load, mut keep) = (false, false);
        theme::card(ui).show(ui, |ui| {
            ui.label(self.t("ui_changed_outside"));
            ui.horizontal(|ui| {
                load = theme::primary(ui, self.t("ui_load_new")).clicked();
                keep = ui.button(self.t("ui_keep_mine")).clicked();
            });
        });
        (load || keep).then_some(load)
    }

    pub(super) fn settle_clash(&mut self, load: bool) {
        let book = self.book();
        let (Some(p), Some(doc)) = (&self.project, self.at.and_then(|i| self.docs.get_mut(i))) else { return };
        match p.read(&doc.file) {
            Ok(now) => {
                doc.modified = p.modified(&doc.file);
                doc.saved = now;
            }
            // It is gone by now. What is on the screen is all there is.
            Err(_) if !load => doc.saved.clear(),
            Err(e) => return self.problem = Some(e),
        }
        doc.clash = false;
        if load {
            doc.text = doc.saved.clone();
            doc.read(book);
            self.load_words();
            self.plan();
        }
    }

    /// The top of the page: what the file is for, and who translated it.
    fn about(&self, ui: &mut Ui, at: usize, act: &mut Option<Act>) {
        let doc = &self.docs[at];
        let about = doc.words.get(&doc.about);
        let name = doc.file.rsplit('/').next().unwrap_or(&doc.file);
        ui.add_space(8.0);
        match about {
            Some(w) => {
                theme::muted(ui, name);
                theme::title(ui, if w.title.is_empty() { name } else { &w.title }, 27.0);
                ui.add(egui::Label::new(RichText::new(&w.say).size(17.0)).wrap());
            }
            None => {
                theme::title(ui, self.plain_name(&doc.file).unwrap_or(name), 27.0);
            }
        }
        ui.add_space(2.0);
        let p = theme::colors(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let ai = self.ai().map(|a| a.name());
            let busy = self.work.file == doc.file && (self.work.running > 0 || !self.work.left.is_empty());
            if let (Some(e), Some(ai)) = (&doc.failure, &ai) {
                let text = self.fill("ui_ai_failed", &[("ai", ai), ("why", e)]);
                ui.add(egui::Label::new(RichText::new(text).color(p.flag).size(13.0)).wrap());
                if ui.button(self.t("ui_try_again")).clicked() {
                    *act = Some(Act::Retry);
                }
            } else if let (true, Some(ai)) = (busy, &ai) {
                ui.add(egui::Spinner::new().size(13.0));
                let (done, all) = (self.work.done.to_string(), self.work.all.to_string());
                let text = self.fill("ui_translating", &[("ai", ai), ("done", &done), ("all", &all)]);
                ui.label(RichText::new(text).size(13.0).color(p.muted));
            } else if let Some(w) = about.or_else(|| doc.items.iter().find_map(|i| doc.words.get(&i.key))) {
                ui.label(RichText::new(self.fill("ui_translated", &[("ai", &w.by)])).size(13.0).color(p.muted));
                if self.work.more && ui.button(self.t("ui_rest")).clicked() {
                    *act = Some(Act::Rest);
                }
            } else {
                ui.label(RichText::new(self.t("ui_simple")).size(13.0).color(p.muted));
            }
        });
    }

    fn rows(&mut self, ui: &mut Ui, at: usize, shown: &[usize], width: f32, act: &mut Option<Act>) {
        if self.docs[at].heights_for != width {
            self.docs[at].heights.clear();
            self.docs[at].heights_for = width;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let clip = ui.clip_rect().expand(300.0);
        for &i in shown {
            // Rows far off the screen only need to take up their space.
            let key = format!(
                "{}{}{}",
                self.docs[at].items[i].key,
                self.is_open(at, i),
                self.docs[at].code_shown.contains(&self.docs[at].items[i].key)
            );
            let top = ui.cursor().top();
            if self.docs[at].show_picked && self.docs[at].picked == Some(i) {
                self.docs[at].show_picked = false;
                let h = self.docs[at].heights.get(&key).copied().unwrap_or(40.0);
                let place = egui::Rect::from_min_size(ui.cursor().min, vec2(width, h));
                ui.scroll_to_rect(place, Some(egui::Align::Center));
            }
            if let Some(h) = self.docs[at].heights.get(&key).copied()
                && (top > clip.bottom() || top + h < clip.top())
            {
                ui.allocate_space(vec2(width, h));
                continue;
            }
            self.row(ui, at, i, width, act);
            let h = ui.cursor().top() - top;
            self.docs[at].heights.insert(key, h);
        }
    }

    fn row(&self, ui: &mut Ui, at: usize, i: usize, width: f32, act: &mut Option<Act>) {
        let doc = &self.docs[at];
        let item = &doc.items[i];
        let words = doc.words.get(&item.key);
        let p = theme::colors(ui);
        let color = p.kind(ui.visuals().dark_mode, item.kind);
        let heading = item.is_heading();
        let depth = if self.find.trim().is_empty() { item.depth } else { 0 };
        let open = self.is_open(at, i);
        let flagged = self.flags.iter().any(|f| {
            f.file == doc.file && f.status != crate::store::Status::Done && f.start == item.start && f.end == item.end
        });
        let label = words
            .map_or_else(|| plain(&doc.said[i]), |w| if w.title.is_empty() { w.say.clone() } else { w.title.clone() });
        let builder = UiBuilder::new().id_salt(("row", &item.key)).sense(Sense::click());
        let r = ui.scope_builder(builder, |ui| {
            ui.set_width(width);
            let hot = ui.response().contains_pointer() || ui.response().has_focus();
            let behind = ui.painter().add(Shape::Noop);
            ui.add_space(if heading { 12.0 } else { 4.0 });
            ui.horizontal_top(|ui| {
                ui.add_space(depth as f32 * INDENT);
                let (spot, _) = ui.allocate_exact_size(vec2(22.0, if heading { 25.0 } else { 22.0 }), Sense::hover());
                if item.steps > 0 {
                    chevron(ui, spot, open, color);
                } else {
                    ui.painter().circle_filled(pos2(spot.center().x, spot.center().y), 3.0, color);
                }
                ui.vertical(|ui| {
                    // Room for the buttons, so text never moves when they appear.
                    ui.set_width((ui.available_width() - 34.0).max(120.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let text = |ui: &mut Ui, job: egui::text::LayoutJob| ui.add(egui::Label::new(job).wrap());
                    if heading {
                        ui.label(RichText::new(self.t(item.kind.key())).size(12.0).color(color));
                    }
                    match words {
                        Some(w) if heading => {
                            let name = if w.title.is_empty() { plain(&doc.said[i]) } else { w.title.clone() };
                            theme::title(ui, name, 18.0);
                            ui.add(egui::Label::new(RichText::new(&w.say).size(15.5)).wrap());
                        }
                        Some(w) => {
                            let note = item.kind == Kind::Note;
                            let rich = RichText::new(&w.say).size(15.5).color(if note { p.muted } else { p.ink });
                            ui.add(egui::Label::new(rich).wrap());
                        }
                        None if heading => {
                            text(ui, theme::sentence(ui, &doc.said[i], theme::strong(17.0)));
                        }
                        None if item.kind == Kind::Note => {
                            theme::muted(ui, plain(&doc.said[i]));
                        }
                        None => {
                            text(ui, theme::sentence(ui, &doc.said[i], egui::FontId::proportional(15.5)));
                        }
                    }
                    if heading && item.steps > 0 && !open {
                        let n = item.steps.to_string();
                        ui.label(RichText::new(self.fill("ui_steps", &[("n", &n)])).size(12.5).color(p.muted));
                    }
                    let code_open = doc.code_shown.contains(&item.key);
                    if code_open {
                        let code = doc.text.get(item.bytes.clone()).unwrap_or("");
                        egui::Frame::new().fill(p.panel).corner_radius(6).inner_margin(10).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let job = theme::code(ui, &dedent(code), doc.lang, None, 13.0);
                            ui.add(egui::Label::new(job).wrap().selectable(true));
                        });
                    }
                });
                if flagged {
                    let (spot, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                    flag_mark(ui, spot, p.flag);
                }
            });
            ui.add_space(if heading { 8.0 } else { 4.0 });
            let whole = ui.min_rect();
            let picked = doc.picked == Some(i);
            if hot || picked {
                self.actions(
                    ui,
                    whole,
                    doc.code_shown.contains(&item.key),
                    if picked { p.picked } else { p.page },
                    i,
                    act,
                );
            }
            let mut shapes = vec![];
            if doc.picked == Some(i) || ui.response().contains_pointer() {
                let fill = if doc.picked == Some(i) { p.picked } else { p.page };
                shapes.push(Shape::rect_filled(whole, 6.0, fill));
            }
            // One line for each block this step is inside.
            for d in 1..=depth {
                let x = whole.left() + (d as f32 - 1.0) * INDENT + 11.0;
                shapes.push(Shape::line_segment(
                    [pos2(x, whole.top()), pos2(x, whole.bottom())],
                    Stroke::new(1.0, p.line),
                ));
            }
            ui.painter().set(behind, Shape::Vec(shapes));
            hot
        });
        theme::button_like(&r.response, &label);
        let r = r.response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() && act.is_none() {
            *act = Some(if item.steps > 0 && doc.picked != Some(i) && !heading {
                Act::Pick(i)
            } else if item.steps > 0 {
                Act::Toggle(i, !open)
            } else {
                Act::Pick(i)
            });
        }
    }

    /// What can be done with a row. Drawn over its right end, so nothing moves when it appears.
    fn actions(&self, ui: &mut Ui, row: egui::Rect, code_open: bool, fill: Color32, i: usize, act: &mut Option<Act>) {
        let p = theme::colors(ui);
        let place = egui::Rect::from_min_max(row.min + vec2(0.0, 3.0), pos2(row.right() - 22.0, row.top() + 27.0));
        let mut ui =
            ui.new_child(UiBuilder::new().max_rect(place).layout(egui::Layout::right_to_left(egui::Align::Center)));
        egui::Frame::new().fill(fill).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 1)).show(
            &mut ui,
            |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.spacing_mut().button_padding = vec2(0.0, 1.0);
                ui.spacing_mut().interact_size.y = 20.0;
                let mut link = |ui: &mut Ui, key, color, then: Act| {
                    if ui
                        .add(egui::Button::new(RichText::new(self.t(key)).size(13.0).color(color)).frame(false))
                        .clicked()
                    {
                        *act = Some(then);
                    }
                };
                link(ui, if code_open { "ui_hide_code" } else { "ui_show_code" }, p.accent, Act::Code(i));
                link(ui, "ui_add_flag", p.flag, Act::Flag(i));
            },
        );
    }

    fn act(&mut self, act: Option<Act>) {
        let at = self.at.unwrap_or(usize::MAX);
        let Some(doc) = self.docs.get_mut(at) else { return };
        match act {
            None => {}
            Some(Act::Toggle(i, open)) => {
                doc.open.insert(doc.items[i].key.clone(), open);
                doc.picked = Some(i);
                doc.scroll_to_picked = true;
            }
            Some(Act::Pick(i)) => {
                doc.picked = Some(i);
                doc.scroll_to_picked = true;
            }
            Some(Act::Code(i)) => {
                let key = doc.items[i].key.clone();
                if !doc.code_shown.remove(&key) {
                    doc.code_shown.insert(key);
                }
            }
            Some(Act::Flag(i)) => {
                doc.picked = Some(i);
                self.add_flag(at, i);
            }
            Some(Act::Clash(load)) => self.settle_clash(load),
            Some(Act::All(open)) => {
                let keys: Vec<String> = doc.items.iter().filter(|i| i.steps > 0).map(|i| i.key.clone()).collect();
                doc.open = keys.into_iter().map(|k| (k, open)).collect();
            }
            Some(Act::Retry) => {
                doc.failure = None;
                self.plan();
            }
            Some(Act::Rest) => {
                doc.allowed += crate::translate::AT_ONCE;
                self.plan();
            }
        }
    }
}

fn chevron(ui: &Ui, spot: egui::Rect, open: bool, color: Color32) {
    let c = spot.center();
    let points = if open {
        vec![c + vec2(-5.0, -2.5), c + vec2(5.0, -2.5), c + vec2(0.0, 4.0)]
    } else {
        vec![c + vec2(-2.5, -5.0), c + vec2(4.0, 0.0), c + vec2(-2.5, 5.0)]
    };
    ui.painter().add(Shape::convex_polygon(points, color, Stroke::NONE));
}

pub(super) fn flag_mark(ui: &Ui, spot: egui::Rect, color: Color32) {
    let foot = spot.left_top() + vec2(4.0, 4.0);
    ui.painter().line_segment([foot, foot + vec2(0.0, 14.0)], Stroke::new(1.5, color));
    let cloth = vec![foot, foot + vec2(10.0, 3.5), foot + vec2(0.0, 7.5)];
    ui.painter().add(Shape::convex_polygon(cloth, color, Stroke::NONE));
}
