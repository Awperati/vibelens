//! Opening a project: a folder on this computer, or one found on GitHub or GitLab.

use super::start::{field, row, step};
use super::{App, News, Stop, theme};
use crate::github::{self, Repo};
use crate::{gitlab, online};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Typing pauses this long before a search.
const PAUSE: Duration = Duration::from_millis(450);
const SHOWN: usize = 12;
/// GitLab answers more slowly. Its projects come below, so nothing moves that is already there.
const BEFORE_GITLAB: usize = 8;

#[derive(Default)]
pub struct Finder {
    words: String,
    typed_at: Option<Instant>,
    /// The words of the last search.
    asked: String,
    /// Searches that have no answer yet.
    searching: usize,
    found: Vec<Repo>,
    found_gitlab: Vec<Repo>,
    /// The person's own projects. `None` until this computer's sign-in has been looked for.
    mine: Option<Vec<Repo>>,
    looking: bool,
    key: Option<String>,
    problem: Option<String>,
    pub getting: Option<String>,
    pub stop: Stop,
    /// The key being typed, while its steps are open.
    typing_key: Option<String>,
}

impl App {
    /// The first screen after choosing an AI, and the way to another project later.
    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        theme::title(ui, self.t("ui_tagline"), 44.0);
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(self.t("ui_welcome")).size(17.0)).wrap());
        ui.add_space(24.0);
        let wide = (ui.available_width() - 14.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            if tile(ui, wide, Picture::Folder, &self.t("ui_open_folder"), &self.t("ui_folder_about")) {
                self.pick_folder(ui.ctx());
            }
            if tile(ui, wide, Picture::Play, &self.t("ui_try_example"), &self.t("ui_example_about")) {
                self.open_example(ui.ctx());
            }
        });
        ui.add_space(24.0);
        self.find_online(ui);
        ui.add_space(20.0);
        self.version_line(ui);
    }

    fn find_online(&mut self, ui: &mut Ui) {
        theme::title(ui, self.t("ui_repo_title"), 17.0);
        if let Some(name) = self.finder.getting.clone() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(self.fill("ui_opening", &[("name", &name)]));
                if ui.button(self.t("ui_cancel")).clicked() {
                    self.stop_getting();
                }
            });
            return;
        }
        let hint = self.t("ui_repo_hint");
        let room = egui::Margin { left: 44, right: 14, top: 12, bottom: 12 };
        let text = FontId::proportional(17.0);
        let r = ui.add(field(&mut self.finder.words, &hint).font(text).margin(room));
        let r = theme::named(r, &hint);
        magnifier(ui, r.rect.left_center() + vec2(22.0, -1.0));
        if r.changed() {
            self.finder.typed_at = Some(Instant::now());
        }
        if r.has_focus() && self.finder.mine.is_none() && !self.finder.looking {
            self.look_for_mine(ui.ctx());
        }
        self.search_online(ui.ctx());

        let words = self.finder.words.trim().to_string();
        let mut list: Vec<Repo> =
            self.finder.mine.iter().flatten().filter(|x| github::fits(x, &words)).take(SHOWN).cloned().collect();
        if self.finder.asked == words {
            let more: Vec<_> = self.finder.found.iter().filter(|x| !list.contains(x)).cloned().collect();
            list.extend(more);
            list.truncate(BEFORE_GITLAB);
            list.extend(self.finder.found_gitlab.iter().take(SHOWN - list.len()).cloned());
        }
        let mut chosen = None;
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        for (i, repo) in list.iter().enumerate() {
            let mut tags = vec![];
            let on_gitlab = gitlab::path(&repo.name);
            if on_gitlab.is_some() {
                tags.push(gitlab::NAME.to_string());
            }
            if github::here(&repo.name).is_some() {
                tags.push(self.t("ui_repo_here"));
            } else if repo.private {
                tags.push(self.t("ui_repo_private"));
            }
            let about = short(&repo.about, 120);
            let name = on_gitlab.unwrap_or(&repo.name);
            // The same name can exist on both.
            let pressed = ui.push_id(&repo.name, |ui| row(ui, name, &about, &tags.join(" · "), false)).inner;
            if pressed || (enter && i == 0 && !words.is_empty()) {
                chosen = Some(repo.name.clone());
            }
        }
        let busy = self.finder.searching > 0 || self.finder.looking || self.finder.typed_at.is_some();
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

    fn search_online(&mut self, ctx: &egui::Context) {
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
        self.finder.found_gitlab.clear();
        self.finder.searching = 0;
        if words.chars().count() >= 2 {
            self.finder.searching = 2;
            let (key, same) = (self.finder.key.clone(), words.clone());
            self.background(ctx, move || {
                let list = github::search(&words, key.as_deref());
                News::Repos(words, list)
            });
            self.background(ctx, move || {
                let list = gitlab::search(&same);
                News::GitLab(same, list)
            });
        }
    }

    /// A project that is still on its way will not be opened any more.
    pub(super) fn stop_getting(&mut self) {
        self.finder.stop.store(true, Ordering::Relaxed);
        self.finder.getting = None;
    }

    fn bring(&mut self, ctx: &egui::Context, name: String) {
        if let Some(folder) = github::here(&name) {
            self.finder = Finder::default();
            self.open_folder(&folder);
            return;
        }
        self.finder.problem = None;
        self.finder.getting = Some(name.clone());
        self.finder.stop = Stop::default();
        let stop = self.finder.stop.clone();
        self.background(ctx, move || News::Brought(stop, online::open(&name)));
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
                self.finder.searching = self.finder.searching.saturating_sub(1);
                match list {
                    Ok(l) => self.finder.found = l,
                    Err(e) => self.finder.problem = Some(e),
                }
            }
            News::GitLab(words, list) if words == self.finder.asked => {
                self.finder.searching = self.finder.searching.saturating_sub(1);
                match list {
                    Ok(l) => self.finder.found_gitlab = l,
                    Err(e) => self.finder.problem = Some(e),
                }
            }
            News::Brought(stop, _) if stop.load(Ordering::Relaxed) => {}
            News::Brought(_, result) => {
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

/// The start of a long text, up to a whole word.
fn short(text: &str, most: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(most) else { return text.to_string() };
    let cut = &text[..end];
    // Some languages have no spaces between words.
    let cut = cut.rsplit_once(' ').map_or(cut, |(whole, _)| whole);
    format!("{}…", cut.trim_end_matches([' ', ',', '.', '-', ':']))
}

#[derive(Clone, Copy)]
enum Picture {
    Folder,
    Play,
}

/// A large button with a picture, a name and a line about it.
fn tile(ui: &mut Ui, wide: f32, picture: Picture, name: &str, about: &str) -> bool {
    let p = theme::colors(ui);
    let (r, response) = ui.allocate_exact_size(vec2(wide, 92.0), Sense::click());
    let hot = response.hovered() || response.has_focus();
    let near = ui.ctx().animate_bool(response.id, hot);
    let edge = p.line.lerp_to_gamma(p.accent, near);
    let light = egui::Shadow { offset: [0, 0], blur: 22, spread: 0, color: p.accent.gamma_multiply(0.45 * near) };
    ui.painter().add(light.as_shape(r, 14));
    let fill = p.page.lerp_to_gamma(p.picked, near).gamma_multiply(0.94);
    ui.painter().rect(r, 14, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let spot = Rect::from_center_size(r.left_center() + vec2(46.0, 0.0), Vec2::splat(52.0));
    ui.painter().rect_filled(spot, 12, p.accent.gamma_multiply(0.16));
    let (c, ink) = (spot.center(), Stroke::new(2.0, p.accent));
    match picture {
        Picture::Folder => {
            let shape = [(-12.0, -9.0), (-3.0, -9.0), (0.0, -5.5), (12.0, -5.5), (12.0, 9.5), (-12.0, 9.5)];
            let points = shape.map(|(x, y)| c + vec2(x, y)).to_vec();
            ui.painter().add(Shape::closed_line(points, ink));
            ui.painter().line_segment([c + vec2(-12.0, -1.0), c + vec2(12.0, -1.0)], ink);
        }
        Picture::Play => {
            let points = [(-7.0, -10.0), (11.0, 0.0), (-7.0, 10.0)].map(|(x, y)| c + vec2(x, y)).to_vec();
            ui.painter().add(Shape::closed_line(points, ink));
        }
    }
    let room = r.right() - spot.right() - 28.0;
    let write = |text: &str, font: FontId, ink| {
        let mut job = LayoutJob::simple(text.into(), font, ink, room);
        job.wrap.max_rows = 2;
        ui.painter().layout_job(job)
    };
    let name_ = write(name, theme::strong(16.5), p.ink);
    let about = write(about, FontId::proportional(13.5), p.muted);
    let top = r.center().y - (name_.size().y + about.size().y + 2.0) / 2.0;
    let below = top + name_.size().y + 2.0;
    ui.painter().galley(pos2(spot.right() + 16.0, top), name_, p.ink);
    ui.painter().galley(pos2(spot.right() + 16.0, below), about, p.muted);
    theme::button_like(&response, name);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn magnifier(ui: &Ui, c: Pos2) {
    let ink = Stroke::new(2.0, theme::colors(ui).muted);
    ui.painter().circle_stroke(c, 6.0, ink);
    ui.painter().line_segment([c + Vec2::splat(4.4), c + Vec2::splat(9.0)], ink);
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_texts_end_with_a_whole_word() {
        assert_eq!(super::short("A small tool", 12), "A small tool");
        assert_eq!(super::short("A small tool, and more", 16), "A small tool…");
        assert_eq!(super::short("音楽プレーヤー", 3), "音楽プ…");
    }
}
