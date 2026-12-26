//! Opening a project: a folder on this computer, or one found on GitHub.

use super::start::{field, row, step};
use super::{App, News, Screen, Stop, theme};
use crate::github::{self, Repo};
use crate::online;
use eframe::egui::{self, RichText, Ui};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Typing pauses this long before GitHub is asked.
const PAUSE: Duration = Duration::from_millis(450);
const SHOWN: usize = 12;

#[derive(Default)]
pub struct Finder {
    words: String,
    typed_at: Option<Instant>,
    /// The words GitHub was last asked about.
    asked: String,
    searching: bool,
    found: Vec<Repo>,
    /// The person's own projects. `None` until this computer's sign-in has been looked for.
    mine: Option<Vec<Repo>>,
    looking: bool,
    key: Option<String>,
    problem: Option<String>,
    getting: Option<String>,
    stop: Stop,
    /// The key being typed, while its steps are open.
    typing_key: Option<String>,
}

impl App {
    /// The first screen after choosing an AI, and the way to another project later.
    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        if self.project.is_some() && theme::quiet(ui, format!("‹ {}", self.t("ui_back"))).clicked() {
            self.screen = Screen::Main;
            return;
        }
        ui.add_space(if self.project.is_some() { 20.0 } else { 50.0 });
        theme::title(ui, self.t("ui_tagline"), 30.0);
        ui.add_space(6.0);
        theme::muted(ui, self.t("ui_welcome"));
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if theme::primary(ui, self.t("ui_open_folder")).clicked() {
                self.pick_folder(ui.ctx());
            }
            if ui.button(self.t("ui_try_example")).clicked() {
                self.open_example(ui.ctx());
            }
        });
        ui.add_space(22.0);
        self.find_on_github(ui);
    }

    fn find_on_github(&mut self, ui: &mut Ui) {
        theme::title(ui, self.t("ui_repo_title"), 17.0);
        if let Some(name) = self.finder.getting.clone() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(self.fill("ui_opening", &[("name", &name)]));
                if ui.button(self.t("ui_cancel")).clicked() {
                    self.finder.stop.store(true, Ordering::Relaxed);
                    self.finder.getting = None;
                }
            });
            return;
        }
        let hint = self.t("ui_repo_hint");
        let r = theme::named(ui.add(field(&mut self.finder.words, &hint)), &hint);
        if r.changed() {
            self.finder.typed_at = Some(Instant::now());
        }
        if r.has_focus() && self.finder.mine.is_none() && !self.finder.looking {
            self.look_for_mine(ui.ctx());
        }
        self.ask_github(ui.ctx());

        let words = self.finder.words.trim().to_string();
        let mut list: Vec<Repo> =
            self.finder.mine.iter().flatten().filter(|x| github::fits(x, &words)).take(SHOWN).cloned().collect();
        if self.finder.asked == words {
            let more: Vec<_> = self.finder.found.iter().filter(|x| !list.contains(x)).cloned().collect();
            list.extend(more);
            list.truncate(SHOWN);
        }
        let mut chosen = None;
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        for (i, repo) in list.iter().enumerate() {
            let tag = match (github::here(&repo.name).is_some(), repo.private) {
                (true, _) => self.t("ui_repo_here"),
                (_, true) => self.t("ui_repo_private"),
                _ => String::new(),
            };
            let about: String = repo.about.chars().take(120).collect();
            if row(ui, &repo.name, &about, &tag, false) || (enter && i == 0 && !words.is_empty()) {
                chosen = Some(repo.name.clone());
            }
        }
        let busy = self.finder.searching || self.finder.looking || self.finder.typed_at.is_some();
        if busy {
            ui.spinner();
        } else if list.is_empty() && !words.is_empty() && self.finder.problem.is_none() {
            theme::muted(ui, self.t("ui_no_match"));
        }
        if let Some(e) = &self.finder.problem {
            let flag = theme::colors(ui).flag;
            ui.add(egui::Label::new(RichText::new(self.fill("ui_problem", &[("why", e)])).color(flag)).wrap());
        }
        if let Some(name) = chosen {
            self.bring(ui.ctx(), name);
        }
        self.github_key(ui);
    }

    /// Private projects need a key when this computer is not signed in to GitHub.
    fn github_key(&mut self, ui: &mut Ui) {
        let saved = !self.settings.prefs().github.is_empty();
        if saved {
            if theme::quiet(ui, self.t("ui_repo_forget")).clicked() {
                self.change_settings(|s| s.prefs_mut().github.clear());
                online::forget_key();
                self.finder = Finder::default();
            }
            return;
        }
        if self.finder.mine.is_none() || self.finder.key.is_some() {
            return;
        }
        ui.add_space(4.0);
        let Some(mut typed) = self.finder.typing_key.take() else {
            if theme::quiet(ui, self.t("ui_repo_more")).clicked() {
                self.finder.typing_key = Some(String::new());
            }
            return;
        };
        step(ui, 1, &self.t("ui_repo_key_1"), |ui| {
            if ui.button(self.t("ui_open_website")).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(github::KEY_PAGE));
            }
        });
        step(ui, 2, &self.t("ui_repo_key_2"), |_| {});
        let mut done = false;
        step(ui, 3, &self.t("s_key_3"), |ui| {
            theme::named(ui.add(field(&mut typed, "").password(true)), &self.t("ui_ai_key"));
            theme::muted(ui, self.t("ui_ai_key_note"));
            ui.add_enabled_ui(!typed.trim().is_empty(), |ui| {
                done = theme::primary(ui, self.t("ui_continue")).clicked();
            });
        });
        if done {
            self.change_settings(|s| s.prefs_mut().github = typed.trim().to_string());
            online::forget_key();
            self.finder.problem = None;
            self.look_for_mine(ui.ctx());
        } else {
            self.finder.typing_key = Some(typed);
        }
    }

    fn look_for_mine(&mut self, ctx: &egui::Context) {
        self.finder.looking = true;
        let typed = self.settings.prefs().github;
        self.background(ctx, move || {
            let key = github::key(&typed);
            let list = key.as_deref().map_or(Ok(vec![]), github::mine);
            News::MyRepos(key, list)
        });
    }

    fn ask_github(&mut self, ctx: &egui::Context) {
        let Some(at) = self.finder.typed_at else { return };
        // Without knowing about a sign-in, the first search could miss private projects.
        if at.elapsed() < PAUSE || self.finder.looking {
            ctx.request_repaint_after(PAUSE);
            return;
        }
        self.finder.typed_at = None;
        self.finder.problem = None;
        let words = self.finder.words.trim().to_string();
        self.finder.asked = words.clone();
        self.finder.found.clear();
        self.finder.searching = words.chars().count() >= 2;
        if self.finder.searching {
            let key = self.finder.key.clone();
            self.background(ctx, move || {
                let list = github::search(&words, key.as_deref());
                News::Repos(words, list)
            });
        }
    }

    fn bring(&mut self, ctx: &egui::Context, name: String) {
        if let Some(folder) = github::here(&name) {
            self.finder = Finder::default();
            return self.open_folder(&folder);
        }
        self.finder.problem = None;
        self.finder.getting = Some(name.clone());
        self.finder.stop = Stop::default();
        let stop = self.finder.stop.clone();
        self.background(ctx, move || {
            let folder = online::open(&name);
            News::Brought(if stop.load(Ordering::Relaxed) { Err("cancelled".into()) } else { folder })
        });
    }

    pub(super) fn hear_github(&mut self, news: News) {
        match news {
            News::MyRepos(key, list) => {
                self.finder.looking = false;
                match list {
                    Ok(l) => (self.finder.key, self.finder.mine) = (key, Some(l)),
                    // Public projects can still be found, and a wrong key can be replaced.
                    Err(e) => {
                        self.finder.mine = Some(vec![]);
                        self.finder.problem = Some(e);
                    }
                }
            }
            News::Repos(words, list) if words == self.finder.asked => {
                self.finder.searching = false;
                match list {
                    Ok(l) => self.finder.found = l,
                    Err(e) => self.finder.problem = Some(e),
                }
            }
            News::Brought(Err(e)) if e == "cancelled" => {}
            News::Brought(result) => {
                self.finder.getting = None;
                match result {
                    Ok(folder) => {
                        self.finder = Finder::default();
                        self.open_folder(&folder);
                    }
                    Err(e) => self.finder.problem = Some(e),
                }
            }
            _ => {}
        }
    }
}
