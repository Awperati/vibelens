//! The list of files: by topic with plain names, or as they really are. Also what the
//! window learns about a project as a whole.

use super::{App, Doc, News, Screen, Stop, theme, window};
use crate::github;
use crate::lang::Lang;
use crate::links::{self, Uses};
use crate::names::{self, Group, Names, Topic};
use crate::online;
use crate::store::{Project, Status};
use crate::work::Tongue;
use eframe::egui::{self, Align, Layout, RichText, Sense, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Below this, every topic starts open.
const FEW: usize = 40;
/// Scrolling pauses this long before names are asked for.
const PAUSE: Duration = Duration::from_millis(350);

#[derive(Default)]
pub struct Guide {
    names: Names,
    topics: Vec<Topic>,
    pub groups: Arc<Vec<Group>>,
    pub uses: Option<Arc<Uses>>,
    /// Files on the screen that have no plain name yet.
    pub wanted: Vec<String>,
    wanted_since: Option<(String, Instant)>,
    asked: HashSet<String>,
    asking: usize,
    pub sorting: bool,
    pub tracing: bool,
    /// The AI could not name or sort. It is not asked again until the project is opened anew.
    failed: Option<String>,
    pub no_links: Option<String>,
    open: HashMap<String, bool>,
    find: String,
}

/// A download that has to happen before something can be saved.
pub struct Moving {
    pub after: After,
    pub stop: Stop,
    pub started: bool,
    pub no_git: bool,
}

pub enum After {
    Save(String),
    /// Save everything and close the window.
    Leave,
    Accept(u32),
}

impl Guide {
    /// Another AI may do better, and answers that are still on their way no longer count.
    pub fn ask_anew(&mut self) {
        (self.asking, self.sorting, self.failed) = (0, false, None);
        self.asked.clear();
    }
}

impl App {
    pub(super) fn plain(&self) -> bool {
        !self.settings.prefs().real_names
    }

    /// Forgets the last project and loads what is known about this one.
    pub(super) fn new_guide(&mut self) {
        self.guide = Guide::default();
        self.map = super::map::Map::default();
        self.load_names();
    }

    pub(super) fn load_names(&mut self) {
        let Some(p) = &self.project else { return };
        (self.guide.names, self.guide.topics) = names::load(p, &self.settings.prefs().language);
        self.regroup();
    }

    pub(super) fn regroup(&mut self) {
        let Some(p) = &self.project else { return };
        let groups = if self.plain() && !self.guide.topics.is_empty() {
            names::group(&self.files, &self.guide.topics, &self.t("ui_other_files"))
        } else {
            names::by_folder(&self.files, &p.name())
        };
        if groups != *self.guide.groups {
            self.guide.groups = Arc::new(groups);
            self.map.changed();
        }
    }

    pub(super) fn files_are(&mut self, files: Vec<String>) {
        if files != self.files {
            self.files = files;
            self.guide.uses = None;
            self.regroup();
        }
    }

    /// The AI's name for a file, if there is one and plain names are wanted.
    pub(super) fn plain_name(&self, file: &str) -> Option<&str> {
        self.guide.names.get(file).filter(|_| self.plain()).map(String::as_str)
    }

    /// The name to show for a file. Asks for a better one if there is none yet.
    pub(super) fn name_of(&mut self, file: &str) -> String {
        if !self.plain() {
            return file.rsplit('/').next().unwrap_or(file).to_string();
        }
        if let Some(n) = self.guide.names.get(file) {
            return n.clone();
        }
        self.guide.wanted.push(file.to_string());
        names::split(file)
    }

    /// Asks the AI for topics and names, and finds what is connected, when the screen needs it.
    pub(super) fn learn(&mut self, ctx: &egui::Context) {
        let wanted = std::mem::take(&mut self.guide.wanted);
        let Some(project) = self.project.clone().filter(|_| self.screen == Screen::Main) else { return };
        if self.at.is_none() && self.guide.uses.is_none() && !self.guide.tracing && self.guide.no_links.is_none() {
            self.guide.tracing = true;
            let p = project.clone();
            self.background(ctx, move || News::Links(p.root.clone(), links::all(&p)));
        }
        let Some(ai) = self.ai().filter(|a| a.is_ready() && self.plain() && self.guide.failed.is_none()) else {
            return;
        };
        let prefs = self.settings.prefs();
        let tongue = Tongue { code: prefs.language.clone(), name: prefs.language_name() };
        let era = self.era;
        if self.guide.topics.is_empty() && !self.guide.sorting && self.files.len() > 1 {
            self.guide.sorting = true;
            let (p, files, ai, tongue) = (project.clone(), self.files.clone(), ai.clone(), tongue.clone());
            self.background(ctx, move || {
                let result = names::sort(&p, &files, &ai, &tongue);
                News::Named { era, root: p.root, language: tongue.code, topics: true, result }
            });
        }
        const AT_A_TIME: usize = 2;
        let mut batch: Vec<String> = wanted.into_iter().filter(|w| !self.guide.asked.contains(w)).collect();
        let Some(first) = batch.first().cloned().filter(|_| self.guide.asking < AT_A_TIME) else { return };
        match &self.guide.wanted_since {
            Some((f, since)) if *f == first => {
                if since.elapsed() < PAUSE {
                    return ctx.request_repaint_after(PAUSE);
                }
            }
            _ => {
                self.guide.wanted_since = Some((first, Instant::now()));
                return ctx.request_repaint_after(PAUSE);
            }
        }
        // The next files of the same topic are likely to be looked at soon.
        let seen: HashSet<String> = batch.iter().cloned().collect();
        let groups = self.guide.groups.clone();
        if let Some(g) = groups.iter().find(|g| g.files.contains(&first)) {
            let new = |f: &&String| {
                !seen.contains(*f) && !self.guide.asked.contains(*f) && !self.guide.names.contains_key(*f)
            };
            batch.extend(g.files.iter().skip_while(|f| **f != first).filter(new).take(names::AT_ONCE).cloned());
        }
        batch.truncate(names::AT_ONCE);
        self.guide.asked.extend(batch.iter().cloned());
        self.guide.asking += 1;
        self.background(ctx, move || {
            let result = names::ask(&project, &batch, &ai, &tongue);
            News::Named { era, root: project.root, language: tongue.code, topics: false, result }
        });
    }

    pub(super) fn hear_files(&mut self, ctx: &egui::Context, news: News) {
        let here = self.project.as_ref().map(|p| p.root.clone());
        match news {
            News::Named { era, root, language, topics, result }
                if Some(&root) == here.as_ref() && language == self.settings.prefs().language =>
            {
                // What an AI found out before another one was chosen is still worth having.
                if era != self.era {
                    if result.is_ok() {
                        self.load_names();
                    }
                    return;
                }
                if topics {
                    self.guide.sorting = false;
                } else {
                    self.guide.asking = self.guide.asking.saturating_sub(1);
                }
                match result {
                    Ok(()) => self.load_names(),
                    Err(e) => self.guide.failed = Some(e),
                }
            }
            News::Links(root, result) if Some(&root) == here.as_ref() => {
                self.guide.tracing = false;
                match result {
                    Ok(u) => self.guide.uses = Some(Arc::new(u)),
                    Err(e) => self.guide.no_links = Some(e),
                }
                self.map.changed();
            }
            News::Fetched(root, file, result) if Some(&root) == here.as_ref() => {
                if self.fetching.as_ref() == Some(&file) {
                    self.fetching = None;
                    match result {
                        Ok(()) => self.show_file(ctx, &file),
                        Err(e) => self.problem = Some(e),
                    }
                }
            }
            // Something newer is on GitHub. Open files are shown anew the next time they are opened.
            News::Renewed(root) if Some(&root) == here.as_ref() => {
                if let Ok(p) = Project::open(&root) {
                    self.files_are(p.files());
                    self.project = Some(p);
                    let at = self.at.and_then(|i| self.docs.get(i)).map(|d| d.file.clone());
                    self.docs.retain(Doc::is_edited);
                    self.at = at.as_ref().and_then(|f| self.docs.iter().position(|d| d.file == *f));
                    if let Some(f) = at.filter(|_| self.at.is_none()) {
                        self.show_file(ctx, &f);
                    }
                }
            }
            News::Settled(stop, result) => {
                // One that was cancelled may answer when another has begun.
                if self.moving.as_ref().is_none_or(|m| !Arc::ptr_eq(&m.stop, &stop)) {
                    return;
                }
                let Some(m) = self.moving.take() else { return };
                match result {
                    Ok(folder) => {
                        self.is_now_at(&folder);
                        self.go_through(ctx, m.after);
                    }
                    Err(e) => {
                        self.updates.start_again = false;
                        if e != "cancelled" {
                            self.problem = Some(e);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ from GitHub to this computer

    pub(super) fn is_online(&self) -> bool {
        self.project.as_ref().is_some_and(|p| p.online.is_some())
    }

    pub(super) fn settle(&mut self, after: After) {
        self.keep_typing();
        if self.moving.is_none() {
            let no_git = crate::ai::find("git").is_none();
            self.moving = Some(Moving { after, stop: Stop::default(), started: false, no_git });
        }
    }

    /// Goes on with the same project after it was downloaded, here or by the phone link.
    pub(super) fn is_now_at(&mut self, folder: &Path) {
        if !self.is_online() {
            return;
        }
        let p = match Project::open(folder) {
            Ok(p) => p,
            Err(e) => return self.problem = Some(e),
        };
        self.files_are(p.files());
        self.host.set_folder(&p.root);
        let folder: PathBuf = p.root.clone();
        self.project = Some(p);
        self.fetching = None;
        self.new_era();
        self.guide.tracing = false;
        self.change_settings(|s| s.prefs_mut().folder = Some(folder));
        self.flags_seen = None;
        self.reload_flags();
        self.compare_disk();
        self.load_words();
        self.load_names();
        self.plan();
    }

    fn go_through(&mut self, ctx: &egui::Context, after: After) {
        match after {
            After::Leave => {
                let edited: Vec<usize> = (0..self.docs.len()).filter(|i| self.docs[*i].is_edited()).collect();
                if edited.into_iter().all(|i| self.save(i)) {
                    self.leave(ctx);
                } else {
                    self.updates.start_again = false;
                }
            }
            After::Save(file) => {
                // If GitHub had something newer, the person chooses first.
                if let Some(i) = self.docs.iter().position(|d| d.file == file && !d.clash) {
                    self.save(i);
                }
            }
            After::Accept(id) => {
                let Some(f) = self.flags.iter().find(|f| f.id == id).cloned() else { return };
                if let Some(i) = self.docs.iter().position(|d| d.file == f.file) {
                    self.at = Some(i);
                    self.accept(f);
                }
            }
        }
    }

    fn site(&self) -> &'static str {
        self.project.as_ref().and_then(|p| p.online.as_ref()).map_or("GitHub", |o| o.site())
    }

    pub(super) fn moving_window(&mut self, ctx: &egui::Context) {
        let Some(p) = self.project.clone() else { return };
        let Some(m) = &mut self.moving else { return };
        if !m.started && !m.no_git {
            m.started = true;
            let stop = m.stop.clone();
            self.background(ctx, move || {
                let result = online::settled(&p, &stop).map(|p| p.root);
                News::Settled(stop, result)
            });
        }
        let Some(m) = &self.moving else { return };
        let modal = window("moving", ctx).show(ctx, |ui| {
            ui.set_width(420.0);
            theme::title(ui, self.t("ui_moving"), 18.0);
            ui.add_space(6.0);
            if m.no_git {
                theme::muted(ui, self.t("ui_repo_need_git"));
                if ui.button(self.t("ui_open_website")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(github::GIT_PAGE));
                }
            } else {
                theme::muted(ui, self.fill("ui_moving_body", &[("site", self.site())]));
                ui.spinner();
            }
            ui.add_space(8.0);
            ui.button(self.t("ui_cancel")).clicked()
        });
        if modal.inner {
            m.stop.store(true, Ordering::Relaxed);
            self.moving = None;
            self.updates.start_again = false;
        }
    }

    // ------------------------------------------------------------ the list

    pub(super) fn file_list(&mut self, ui: &mut Ui) {
        let (title, plain_names) = (self.t("ui_files"), self.t("ui_plain_names"));
        let wide = |t: &str| {
            ui.painter().layout_no_wrap(t.into(), egui::FontId::proportional(15.0), egui::Color32::WHITE).size().x
        };
        let together = wide(&title) + wide(&plain_names) + 40.0 < ui.available_width();
        let mut plain = self.plain();
        let choice = |ui: &mut Ui| ui.checkbox(&mut plain, plain_names).changed();
        let changed = if together {
            ui.horizontal(|ui| {
                theme::title(ui, title, 13.0);
                ui.with_layout(Layout::right_to_left(Align::Center), choice).inner
            })
            .inner
        } else {
            theme::title(ui, title, 13.0);
            choice(ui)
        };
        if changed {
            self.change_settings(|s| s.prefs_mut().real_names = !plain);
            self.regroup();
        }
        if self.is_online() {
            theme::muted(ui, self.fill("ui_online", &[("site", self.site())]));
        }
        if self.files.len() > 12 {
            let hint = self.t("ui_find_file");
            let field = egui::TextEdit::singleline(&mut self.guide.find).hint_text(&hint).desired_width(f32::INFINITY);
            theme::named(ui.add(field), &hint);
        }
        if let Some(why) = self.guide.failed.clone().filter(|_| self.plain()) {
            let short: String = why.chars().take(120).collect();
            theme::muted(ui, self.fill("ui_no_plain_names", &[("why", &short)])).on_hover_text(why);
            if theme::quiet(ui, self.t("ui_try_again")).clicked() {
                self.guide.failed = None;
                self.guide.asked.clear();
            }
        }
        ui.add_space(4.0);
        let words: Vec<String> = self.guide.find.to_lowercase().split_whitespace().map(String::from).collect();
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.plain() {
                let groups = self.guide.groups.clone();
                for g in groups.iter() {
                    let files: Vec<&String> = g.files.iter().filter(|f| self.fits(f, &words)).collect();
                    if files.is_empty() {
                        continue;
                    }
                    let usual = self.files.len() <= FEW || groups.len() == 1;
                    let is_open = !words.is_empty() || *self.guide.open.get(&key(g)).unwrap_or(&usual);
                    if topic_row(ui, &g.name, files.len(), is_open).on_hover_text(&g.say).clicked() {
                        self.guide.open.insert(key(g), !is_open);
                    }
                    for f in files.into_iter().filter(|_| is_open) {
                        if self.file_row(ui, f) {
                            open = Some(f.clone());
                        }
                    }
                }
            } else {
                let muted = theme::colors(ui).muted;
                let mut folder = String::new();
                let files: Vec<String> = self.files.iter().filter(|f| self.fits(f, &words)).cloned().collect();
                for f in &files {
                    let dir = f.rsplit_once('/').map_or("", |(d, _)| d);
                    if dir != folder {
                        folder = dir.to_string();
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(dir).small().color(muted)).truncate());
                    }
                    if self.file_row(ui, f) {
                        open = Some(f.clone());
                    }
                }
            }
        });
        if let Some(f) = open {
            self.open_file(ui.ctx(), &f);
        }
    }

    fn fits(&self, file: &str, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let name = self.guide.names.get(file).filter(|_| self.plain()).map_or(String::new(), |n| n.to_lowercase());
        let file = file.to_lowercase();
        words.iter().all(|w| file.contains(w) || name.contains(w))
    }

    pub(super) fn show_topic_of(&mut self, file: &str) {
        if let Some(g) = self.guide.groups.iter().find(|g| g.files.iter().any(|f| f == file)) {
            self.guide.open.insert(key(g), true);
        }
    }

    fn file_row(&mut self, ui: &mut Ui, file: &str) -> bool {
        let plain = self.plain();
        let size = vec2(ui.available_width(), if plain { 42.0 } else { 30.0 });
        let (r, response) = ui.allocate_exact_size(size, Sense::click());
        if !ui.is_rect_visible(r) {
            return false;
        }
        let p = theme::colors(ui);
        let real = file.rsplit('/').next().unwrap_or(file);
        let name = self.name_of(file);
        let here = self.doc().is_some_and(|d| d.file == file) || self.fetching.as_deref() == Some(file);
        let edited = self.docs.iter().any(|d| d.file == file && d.is_edited());
        let flags = self.flags.iter().filter(|x| x.file == file && x.status != Status::Done).count();
        if here || response.hovered() || response.has_focus() {
            ui.painter().rect_filled(r, 6.0, if here { p.picked } else { p.page });
        }
        let readable = Lang::from_path(file.as_ref()).is_some();
        let left = if plain { 20.0 } else { 12.0 };
        let mut width = size.x - left - 6.0;
        if flags > 0 {
            let at = r.right_center() - vec2(8.0, 0.0);
            let font = theme::strong(12.5);
            ui.painter().text(at, egui::Align2::RIGHT_CENTER, flags.to_string(), font, p.flag);
            width -= 22.0;
        }
        let ink = if readable { p.ink } else { p.muted };
        let line = |ui: &Ui, text: String, size: f32, ink| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, egui::FontId::proportional(size), ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let top = line(ui, format!("{name}{}", if edited { " •" } else { "" }), 14.0, ink);
        if plain {
            ui.painter().galley(r.min + vec2(left, 4.0), top, ink);
            let under = line(ui, real.to_string(), 11.5, p.muted);
            ui.painter().galley(r.min + vec2(left, 23.0), under, p.muted);
        } else {
            ui.painter().galley(r.left_center() + vec2(left, -top.size().y / 2.0), top, ink);
        }
        theme::button_like(&response, &if plain { format!("{name} ({real})") } else { real.to_string() });
        response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(file).clicked()
    }
}

/// Two folders may have the same name in different places.
fn key(g: &Group) -> String {
    format!("{}\n{}", g.name, g.say)
}

fn topic_row(ui: &mut Ui, name: &str, count: usize, open: bool) -> egui::Response {
    let p = theme::colors(ui);
    ui.add_space(2.0);
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 6.0, p.page);
    }
    // A small triangle, down when open.
    let c = r.left_center() + vec2(9.0, 0.0);
    let (a, b) = (4.5, 3.0);
    let points = if open {
        vec![c + vec2(-a, -b), c + vec2(a, -b), c + vec2(0.0, a)]
    } else {
        vec![c + vec2(-b, -a), c + vec2(a, 0.0), c + vec2(-b, a)]
    };
    ui.painter().add(egui::Shape::convex_polygon(points, p.muted, egui::Stroke::NONE));
    let count = ui.painter().text(
        r.right_center() - vec2(8.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        count.to_string(),
        egui::FontId::proportional(12.0),
        p.muted,
    );
    let mut job = egui::text::LayoutJob::simple_singleline(name.into(), theme::strong(14.0), p.ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((count.left() - r.left() - 26.0).max(20.0));
    let text = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(r.left_center() + vec2(20.0, -text.size().y / 2.0), text, p.ink);
    theme::button_like(&response, name);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
