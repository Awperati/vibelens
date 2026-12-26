//! The column of flags beside a file, like comments beside a document.

use super::files::After;
use super::reading::flag_mark;
use super::{App, News, theme};
use crate::lang::Lang;
use crate::store::{Flag, Status, dedent};
use crate::work;
use eframe::egui::{self, RichText, Sense, Ui, vec2};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

enum Act {
    Ask,
    Leave,
    Delete,
    Accept,
    Reject,
    Done,
    Reopen,
    Show,
}

impl App {
    pub(super) fn add_flag(&mut self, at: usize, i: usize) {
        let (Some(p), Some(doc)) = (&self.project, self.docs.get(at)) else { return };
        let item = &doc.items[i];
        match p.add_flag(&doc.file, item.start, item.end, &doc.text, item.bytes.clone()) {
            Ok(f) => {
                self.focus_flag = Some(f.id);
                self.flags_seen = None;
                self.reload_flags();
            }
            Err(e) => self.problem = Some(e),
        }
    }

    pub(super) fn flag_list(&mut self, ui: &mut Ui) {
        theme::title(ui, self.t("ui_flags"), 13.0);
        let Some(file) = self.doc().map(|d| d.file.clone()) else { return };
        let mut flags: Vec<Flag> = self.flags.iter().filter(|f| f.file == file).cloned().collect();
        flags.sort_by_key(|f| (f.status == Status::Done, f.start, f.id));
        let mut act = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for f in &flags {
                ui.push_id(f.id, |ui| {
                    if let Some(a) = self.flag_card(ui, f) {
                        act = Some((f.clone(), a));
                    }
                });
                ui.add_space(4.0);
            }
        });
        if let Some((f, a)) = act {
            self.flag_act(ui.ctx(), f, a);
        }
    }

    fn flag_card(&mut self, ui: &mut Ui, f: &Flag) -> Option<Act> {
        let p = theme::colors(ui);
        let mut act = None;
        let done = f.status == Status::Done;
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let color = if done { p.muted } else { p.flag };
                let (spot, _) = ui.allocate_exact_size(vec2(16.0, 20.0), Sense::hover());
                flag_mark(ui, spot, color);
                ui.label(RichText::new(self.t(f.status.key())).size(13.0).color(color));
            });
            let source = self.doc().map(|d| d.text.clone()).unwrap_or_default();
            let place = f.locate(&source);
            // What the flag points at, in the same words as the page.
            if let Some(at) = &place {
                let words = self.doc().and_then(|d| {
                    let i = d.items.iter().position(|i| i.bytes == *at)?;
                    Some(d.words.get(&d.items[i].key).map_or_else(
                        || crate::words::plain(&d.said[i]),
                        |w| if w.title.is_empty() { w.say.clone() } else { w.title.clone() },
                    ))
                });
                if let Some(w) = words {
                    let short: String = w.chars().take(90).collect();
                    let text = RichText::new(short).size(13.0).color(p.muted);
                    if ui.add(egui::Label::new(text).wrap().sense(Sense::click())).clicked() {
                        act = Some(Act::Show);
                    }
                }
            } else if !done {
                theme::muted(ui, self.t("ui_flag_lost"));
            }

            if f.foreign {
                let text = RichText::new(self.t("ui_flag_foreign")).size(13.0).color(p.flag);
                ui.add(egui::Label::new(text).wrap());
            }
            if f.status == Status::Draft {
                let hint = self.t("ui_flag_hint");
                let mut text = self.typing.get(&f.id).unwrap_or(&f.prompt).clone();
                let field = ui.add(
                    egui::TextEdit::multiline(&mut text).hint_text(&hint).desired_rows(3).desired_width(f32::INFINITY),
                );
                let field = theme::named(field, &hint);
                if field.changed() {
                    self.typing.insert(f.id, text.clone());
                }
                if self.focus_flag == Some(f.id) {
                    field.request_focus();
                    self.focus_flag = None;
                }
                if field.lost_focus() {
                    self.keep_typing();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(!text.trim().is_empty(), |ui| {
                        if let Some(ai) = self.ai().filter(|a| a.is_ready())
                            && place.is_some()
                            && theme::primary(ui, self.fill("ui_ask_now", &[("ai", &ai.name())])).clicked()
                        {
                            act = Some(Act::Ask);
                        }
                        if ui.button(self.t("ui_leave")).clicked() {
                            act = Some(Act::Leave);
                        }
                    });
                    if theme::quiet(ui, self.t("ui_delete")).clicked() {
                        act = Some(Act::Delete);
                    }
                });
                self.talk(ui, f);
                return;
            }

            ui.add(egui::Label::new(&f.prompt).wrap().selectable(true));
            self.talk(ui, f);
            if f.status == Status::Working {
                ui.spinner();
            }
            if f.status == Status::Proposed && place.is_some() {
                self.compare(ui, f, &source);
            }
            ui.horizontal_wrapped(|ui| match f.status {
                Status::Proposed => {
                    if place.is_some() && theme::primary(ui, self.t("ui_accept")).clicked() {
                        act = Some(Act::Accept);
                    }
                    if ui.button(self.t("ui_reject")).clicked() {
                        act = Some(Act::Reject);
                    }
                }
                Status::Done => {
                    if theme::quiet(ui, self.t("ui_reopen")).clicked() {
                        act = Some(Act::Reopen);
                    }
                    if theme::quiet(ui, self.t("ui_delete")).clicked() {
                        act = Some(Act::Delete);
                    }
                }
                _ => {
                    if ui.button(self.t("ui_mark_done")).clicked() {
                        act = Some(Act::Done);
                    }
                    if theme::quiet(ui, self.t("ui_reopen")).clicked() {
                        act = Some(Act::Reopen);
                    }
                }
            });
        });
        act
    }

    fn talk(&self, ui: &mut Ui, f: &Flag) {
        let p = theme::colors(ui);
        for m in &f.messages {
            let who = if m.from == "you" { self.t("ui_you") } else { m.from.clone() };
            ui.label(RichText::new(who).size(12.5).color(p.accent));
            ui.add(egui::Label::new(&m.text).wrap().selectable(true));
        }
    }

    /// The marked part before and after a suggestion, in plain words.
    fn compare(&mut self, ui: &mut Ui, f: &Flag, source: &str) {
        let mut now = std::hash::DefaultHasher::new();
        (source, &f.code, f.start, &f.proposal, &self.book().name).hash(&mut now);
        let now = now.finish();
        if self.compared.get(&f.id).is_none_or(|(when, _)| *when != now) {
            let c = self.project.as_ref().and_then(|p| work::compare(p, f, source, self.book())).map(Arc::new);
            self.compared.insert(f.id, (now, c));
        }
        let Some(c) = self.compared.get(&f.id).and_then(|c| c.1.clone()) else { return };
        let colors = theme::colors(ui);
        for (key, rows) in [("ui_now", &c.before), ("ui_after", &c.after)] {
            ui.add_space(4.0);
            theme::title(ui, self.t(key), 13.0);
            for row in rows {
                let Some((depth, spans)) = row else {
                    ui.label(RichText::new("…").color(colors.muted));
                    continue;
                };
                ui.horizontal_top(|ui| {
                    ui.add_space(*depth as f32 * 12.0);
                    let job = theme::sentence(ui, spans, egui::FontId::proportional(14.0));
                    ui.add(egui::Label::new(job).wrap());
                });
            }
        }
        if c.after.is_empty() {
            theme::muted(ui, self.t("ui_change_removed"));
        }
        if c.unsaid {
            ui.add(egui::Label::new(RichText::new(self.t("ui_change_unsaid")).color(colors.flag)).wrap());
        }
        if c.broken {
            ui.add(egui::Label::new(RichText::new(self.t("ui_change_broken")).color(colors.flag)).wrap());
        }
        // Code that no sentence speaks of is there without asking.
        let shown = self.preview_code.contains(&f.id) != c.unsaid;
        if theme::quiet(ui, self.t(if shown { "ui_hide_code" } else { "ui_show_code" })).clicked()
            && !self.preview_code.remove(&f.id)
        {
            self.preview_code.insert(f.id);
        }
        if shown {
            egui::Frame::new().fill(colors.panel).corner_radius(6).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let lang = Lang::from_path(f.file.as_ref());
                let job = theme::code(ui, &dedent(&c.code), lang, None, 12.5);
                ui.add(egui::Label::new(job).wrap().selectable(true));
            });
        }
    }

    fn edit_flag(&mut self, id: u32, edit: impl FnOnce(&mut Flag)) {
        let Some(p) = &self.project else { return };
        let done = p.edit_flag(id, |f| {
            edit(f);
            Ok(())
        });
        if let Err(e) = done {
            self.problem = Some(e);
        }
        // Two changes in the same moment have the same time.
        self.flags_seen = None;
        self.reload_flags();
    }

    /// Writes down wishes that are still being typed. They must outlive the page and the window.
    pub(super) fn keep_typing(&mut self) {
        for (id, text) in std::mem::take(&mut self.typing) {
            if self.flags.iter().any(|f| f.id == id && f.status == Status::Draft && f.prompt != text) {
                self.edit_flag(id, |f| {
                    if f.status == Status::Draft {
                        f.prompt = text;
                    }
                });
            }
        }
    }

    fn flag_act(&mut self, ctx: &egui::Context, f: Flag, act: Act) {
        // Pressing a button takes the cursor out of the field, which may have saved the wish just now.
        let saved = self.flags.iter().find(|x| x.id == f.id).map_or(&f.prompt, |x| &x.prompt);
        let typed = self.typing.get(&f.id).unwrap_or(saved).clone();
        match act {
            Act::Show => {
                let Some(doc) = self.doc_mut() else { return };
                let place = f.locate(&doc.text);
                doc.picked = place.and_then(|at| doc.items.iter().position(|i| i.bytes == at));
                doc.scroll_to_picked = true;
                doc.show_picked = true;
                // Whatever hides it has to open.
                let mut depth = doc.picked.map_or(0, |i| doc.items[i].depth);
                for i in (0..doc.picked.unwrap_or(0)).rev() {
                    if doc.items[i].depth < depth {
                        depth = doc.items[i].depth;
                        doc.open.insert(doc.items[i].key.clone(), true);
                    }
                }
                self.find.clear();
            }
            Act::Delete => {
                if let Some(p) = &self.project
                    && let Err(e) = p.delete_flag(f.id)
                {
                    self.problem = Some(e);
                }
                self.typing.remove(&f.id);
                self.flags_seen = None;
                self.reload_flags();
            }
            Act::Leave => {
                self.typing.remove(&f.id);
                self.edit_flag(f.id, |x| {
                    x.prompt = typed;
                    x.status = Status::Waiting;
                });
            }
            Act::Ask => {
                self.typing.remove(&f.id);
                self.edit_flag(f.id, |x| {
                    x.prompt = typed.clone();
                    x.status = Status::Working;
                });
                let (Some(ai), Some(p), Some(doc)) = (self.ai(), self.project.clone(), self.doc()) else { return };
                let mut asked = f.clone();
                asked.prompt = typed;
                let source = doc.text.clone();
                let language = self.settings.prefs().language_name();
                self.background(ctx, move || {
                    let result = work::answer_flag(&p, &asked, &source, &ai, &language);
                    News::Changed(asked.id, result)
                });
            }
            Act::Accept => self.accept(f),
            Act::Reject | Act::Reopen => self.edit_flag(f.id, Flag::reopen),
            Act::Done => self.edit_flag(f.id, |x| x.status = Status::Done),
        }
    }

    pub(super) fn accept(&mut self, f: Flag) {
        if self.is_online() {
            return self.settle(After::Accept(f.id));
        }
        let at = self.at.unwrap_or(usize::MAX);
        let (Some(p), Some(doc)) = (&self.project, self.docs.get_mut(at)) else { return };
        let Some(placed) = p.with_proposal(&f, &doc.text) else { return };
        let before = std::mem::replace(&mut doc.text, placed.text.clone());
        if !self.save(at) {
            self.docs[at].text = before;
            return;
        }
        if let Some(Err(e)) = self.project.as_ref().map(|p| p.finish_flag(f.id, &before, &placed)) {
            self.problem = Some(e);
        }
        self.flags_seen = None;
        self.reload_flags();
    }
}
