//! The column of flags beside a file, like comments beside a document.

use super::reading::{dedent, flag_mark};
use super::{App, News, theme};
use crate::reader;
use crate::store::{Flag, Message, Status, broken};
use crate::translate;
use eframe::egui::{self, RichText, Sense, Ui, vec2};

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
        let code = doc.text.get(item.bytes.clone()).unwrap_or("");
        match p.add_flag(&doc.file, item.start, item.end, code) {
            Ok(f) => {
                self.focus_flag = Some(f.id);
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

            if f.status == Status::Draft {
                let hint = self.t("ui_flag_hint");
                let typed = self.typing.entry(f.id).or_insert_with(|| f.prompt.clone());
                let field = ui.add(
                    egui::TextEdit::multiline(typed).hint_text(&hint).desired_rows(3).desired_width(f32::INFINITY),
                );
                let field = theme::named(field, &hint);
                let text = typed.clone();
                if self.focus_flag == Some(f.id) {
                    field.request_focus();
                    self.focus_flag = None;
                }
                if field.lost_focus() && text != f.prompt {
                    self.edit_flag(f.id, |x| x.prompt = text.clone());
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
        let Some(lang) = self.doc().and_then(|d| d.lang) else { return };
        let (Some(at), Some(p)) = (f.locate(source), &self.project) else { return };
        let Some(after) = p.with_proposal(f, source) else { return };
        let new_end = after.len() - (source.len() - at.end);
        let colors = theme::colors(ui);
        let book = self.book();
        let say = |text: &str, part: std::ops::Range<usize>| -> Vec<(usize, Vec<crate::words::Span>)> {
            let reading = reader::read(text, lang);
            let inside: Vec<_> = reading
                .flat()
                .into_iter()
                .filter(|(_, s)| s.bytes.start >= part.start && s.bytes.end <= part.end && !s.bytes.is_empty())
                .map(|(d, s)| (d, book.say(&s.phrase)))
                .collect();
            let least = inside.iter().map(|x| x.0).min().unwrap_or(0);
            inside.into_iter().map(|(d, s)| (d - least, s)).collect()
        };
        let before = say(source, at.clone());
        let later = say(&after, at.start..new_end);
        for (key, mine, other) in [("ui_now", &before, &later), ("ui_after", &later, &before)] {
            ui.add_space(4.0);
            theme::title(ui, self.t(key), 13.0);
            let mut skipped = false;
            for (depth, spans) in mine {
                // Only what differs needs reading. The rest is one "…".
                if mine.len() > 3 && other.iter().any(|(_, o)| o == spans) {
                    if !skipped {
                        ui.label(RichText::new("…").color(colors.muted));
                    }
                    skipped = true;
                    continue;
                }
                skipped = false;
                ui.horizontal_top(|ui| {
                    ui.add_space(*depth as f32 * 12.0);
                    let job = theme::sentence(ui, spans, egui::FontId::proportional(14.0));
                    ui.add(egui::Label::new(job).wrap());
                });
            }
        }
        if broken(&after, lang) > broken(source, lang) {
            ui.add(egui::Label::new(RichText::new(self.t("ui_change_broken")).color(colors.flag)).wrap());
        }
        let shown = self.preview_code.contains(&f.id);
        if theme::quiet(ui, self.t(if shown { "ui_hide_code" } else { "ui_show_code" })).clicked()
            && !self.preview_code.remove(&f.id)
        {
            self.preview_code.insert(f.id);
        }
        if shown {
            egui::Frame::new().fill(colors.panel).corner_radius(6).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let job = theme::code(ui, &dedent(&after[at.start..new_end]), Some(lang), None, 12.5);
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
        self.reload_flags();
    }

    fn flag_act(&mut self, ctx: &egui::Context, f: Flag, act: Act) {
        let typed = self.typing.get(&f.id).cloned().unwrap_or_else(|| f.prompt.clone());
        match act {
            Act::Show => {
                let Some(doc) = self.doc_mut() else { return };
                let place = f.locate(&doc.text);
                doc.picked = place.and_then(|at| doc.items.iter().position(|i| i.bytes == at));
                doc.scroll_to_picked = true;
            }
            Act::Delete => {
                if let Some(p) = &self.project
                    && let Err(e) = p.delete_flag(f.id)
                {
                    self.problem = Some(e);
                }
                self.typing.remove(&f.id);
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
                let asked = Flag { prompt: typed, ..f.clone() };
                let question = translate::change_question(&asked, &doc.text, &self.settings.prefs().language_name());
                self.background(ctx, move || {
                    let answer = ai.ask(&question).and_then(|r| translate::change_answer(&r));
                    let failed = answer.as_ref().err().cloned();
                    let saved = p.edit_flag(asked.id, |x| {
                        // It may have been reopened or finished while the AI was thinking.
                        if x.status != Status::Working {
                            return Ok(());
                        }
                        match answer {
                            Ok(c) => {
                                x.messages.push(Message { from: ai.name(), text: c.reply });
                                x.status = if c.code.is_some() { Status::Proposed } else { Status::Answered };
                                x.proposal = c.code;
                            }
                            Err(_) => x.status = Status::Draft,
                        }
                        Ok(())
                    });
                    News::Changed(asked.id, failed.map_or(saved.map(drop), Err))
                });
            }
            Act::Accept => {
                let at = self.at.unwrap_or(usize::MAX);
                let (Some(p), Some(doc)) = (&self.project, self.docs.get_mut(at)) else { return };
                let (Some(place), Some(after)) = (f.locate(&doc.text), p.with_proposal(&f, &doc.text)) else { return };
                let end = after.len() - (doc.text.len() - place.end);
                let code = after[place.start..end].to_string();
                let before = std::mem::replace(&mut doc.text, after);
                if !self.save(at) {
                    self.docs[at].text = before;
                    return;
                }
                self.edit_flag(f.id, |x| {
                    x.end = x.start + code.matches('\n').count();
                    x.code = code;
                    x.proposal = None;
                    x.status = Status::Done;
                });
            }
            Act::Reject | Act::Reopen => self.edit_flag(f.id, |x| {
                x.proposal = None;
                x.status = Status::Draft;
                // What was asked before stays readable above the new request.
                if !x.prompt.is_empty() {
                    let at = x.messages.len().saturating_sub(1);
                    let old = Message { from: "you".into(), text: std::mem::take(&mut x.prompt) };
                    if x.messages.is_empty() { x.messages.push(old) } else { x.messages.insert(at, old) }
                }
            }),
            Act::Done => self.edit_flag(f.id, |x| x.status = Status::Done),
        }
    }
}
