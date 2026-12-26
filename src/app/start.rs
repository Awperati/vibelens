//! The first question, which AI and how to connect it, and the page for signing in.

use super::{App, News, Screen, Stop, back, ribbon, theme};
use crate::account::{self, BrowserSignIn, GITHUB_CLIENT_ID, GitHubCode};
use crate::ai::{self, Ai, Kind, Way};
use crate::settings::{Account, AccountKind};
use crate::setup;
use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke, Ui, UiBuilder};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const SMALL_MODEL: &str = "llama3.2";

/// The models to choose from, and the AI that was asked for them.
#[derive(Default)]
enum Models {
    #[default]
    Unknown,
    Loading(Ai),
    Here(Ai, Vec<String>),
    Failed(Ai, String),
}

impl Models {
    fn of(&self) -> Option<&Ai> {
        match self {
            Models::Unknown => None,
            Models::Loading(ai) | Models::Here(ai, _) | Models::Failed(ai, _) => Some(ai),
        }
    }
}

fn same_place(a: &Ai, b: &Ai) -> bool {
    (a.kind, a.way, &a.address, &a.key) == (b.kind, b.way, &b.address, &b.key)
}

#[derive(Default)]
pub struct SetUp {
    pub ai: Option<Ai>,
    pub checking: bool,
    pub error: Option<String>,
    /// `None` until this computer has been searched.
    servers: Option<Vec<(&'static str, String, Vec<String>)>>,
    models: Models,
    /// What is typed to narrow the list down. `None` while no list is on screen.
    find_model: Option<String>,
    pulling: bool,
    waiting: bool,
    github: Option<GitHubCode>,
    local_name: Option<String>,
    show_rest: bool,
    pub stop: Stop,
}

impl App {
    pub(super) fn start_screen(&mut self, ui: &mut Ui) {
        let frame = egui::Frame::new().fill(theme::colors(ui).back).inner_margin(16);
        let home = self.screen == Screen::Welcome;
        let rich = self.settings.prefs().quality;
        egui::CentralPanel::default_margins().frame(frame).show(ui, |ui| {
            // Pages with much to read keep it in the background.
            ribbon::paint(ui, ui.max_rect().expand(16.0), if home { 0.85 } else { 0.3 }, rich);
            ui.ctx().request_repaint_after(Duration::from_millis(if rich { 16 } else { 33 }));
            let strip = egui::vec2(ui.available_width(), 32.0);
            ui.allocate_ui_with_layout(strip, Layout::right_to_left(Align::Center), |ui| {
                self.language_menu(ui);
                if home {
                    self.account_menu(ui);
                }
                if matches!(self.screen, Screen::Welcome | Screen::ChooseAi) {
                    ui.add_space(10.0);
                    self.graphics_choice(ui);
                    // The ribbon behind it can be bright.
                    let back = theme::colors(ui).back.gamma_multiply(0.75);
                    egui::Frame::new()
                        .fill(back)
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| ui.label(self.t("ui_graphics")));
                }
            });
            let high = ui.available_height();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let wide = if home { 680.0 } else { 600.0 };
                let side = ((ui.available_width() - wide) / 2.0).max(0.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().min(wide));
                        ui.add_space(if home { ((high - 520.0) * 0.4).clamp(12.0, 160.0) } else { 12.0 });
                        if self.can_go_back() {
                            let pressed = back::arrow(ui, &self.t("ui_back")).clicked();
                            ui.add_space(10.0);
                            if pressed {
                                return self.back(ui.ctx());
                            }
                        }
                        match self.screen {
                            Screen::ChooseAi => self.choose_ai(ui),
                            Screen::SetUp => self.set_up_ai(ui),
                            Screen::Account => self.choose_account(ui),
                            _ => self.welcome(ui),
                        }
                        ui.add_space(30.0);
                    });
                });
            });
        });
    }

    /// How the map looks: calm, or with light and movement.
    pub(super) fn graphics_choice(&mut self, ui: &mut Ui) {
        let now = self.settings.prefs().quality;
        for (rich, name, about) in
            [(true, "ui_quality", "ui_quality_about"), (false, "ui_performance", "ui_performance_about")]
        {
            // Without this, a choice that is not taken would be text on the ribbon.
            let look = egui::Button::selectable(now == rich, self.t(name)).frame_when_inactive(true);
            if ui.add(look).on_hover_text(self.t(about)).clicked() && now != rich {
                self.change_settings(|s| s.prefs_mut().quality = rich);
            }
        }
    }

    fn after_start(&self) -> Screen {
        if self.project.is_some() { Screen::Main } else { Screen::Welcome }
    }

    /// Into the app. An account is never asked for: "Sign in" is there for whoever wants one.
    pub(super) fn go_on(&mut self) {
        self.stop_waiting();
        self.screen = self.after_start();
        self.plan();
    }

    pub(super) fn stop_waiting(&mut self) {
        self.set_up.stop.store(true, Ordering::Relaxed);
        self.set_up.stop = Stop::default();
        self.set_up.waiting = false;
        self.set_up.checking = false;
        self.set_up.github = None;
    }

    // ------------------------------------------------------------ which AI

    fn choose_ai(&mut self, ui: &mut Ui) {
        theme::title(ui, self.t("ui_first_title"), 26.0);
        theme::muted(ui, self.t("ui_choose_ai_body"));
        ui.add_space(10.0);
        let mut chosen = None;
        for k in Kind::FIRST {
            if self.ai_row(ui, k) {
                chosen = Some(k);
            }
        }
        ui.add_space(12.0);
        theme::title(ui, self.t("ui_frontier"), 14.0);
        for k in Kind::FRONTIER {
            if self.ai_row(ui, k) {
                chosen = Some(k);
            }
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(self.t("ui_not_now")).clicked() {
                self.change_settings(|s| {
                    s.prefs_mut().ai = None;
                    s.prefs_mut().asked = true;
                });
                self.go_on();
            }
            if theme::quiet(ui, self.t("ui_something_else")).clicked() {
                self.set_up.show_rest = !self.set_up.show_rest;
            }
        });
        if self.set_up.show_rest {
            for k in Kind::REST {
                if self.ai_row(ui, k) {
                    chosen = Some(k);
                }
            }
        }
        if let Some(k) = chosen {
            self.begin(ui.ctx(), k);
        }
    }

    fn ai_row(&self, ui: &mut Ui, kind: Kind) -> bool {
        let about = match kind {
            Kind::OpenRouter => "d_openrouter",
            Kind::OpenCode => "d_opencode",
            Kind::DeepSeek => "d_deepseek",
            Kind::Local => "d_local",
            Kind::HuggingFace => "d_huggingface",
            Kind::Claude => "d_claude",
            Kind::ChatGpt => "d_chatgpt",
            Kind::Gemini => "d_gemini",
            Kind::Other => "d_other",
            Kind::Command => "d_command",
        };
        let name = match kind {
            Kind::Local => self.t("ui_local_ai"),
            Kind::Other => self.t("ui_other_ai"),
            Kind::Command => self.t("ui_other_program"),
            k => k.name().to_string(),
        };
        let program = if kind == Kind::Local { Some("ollama") } else { kind.program() };
        // Looking through the disk on every frame would be wasteful.
        let found = program.is_some_and(|p| {
            let id = egui::Id::unique(("found", p));
            ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_else(|| {
                let there = ai::find(p).is_some();
                ui.data_mut(|d| d.insert_temp(id, there));
                there
            })
        });
        let chosen = self.ai().is_some_and(|a| a.kind == kind);
        let tag = if found { self.t("ui_ai_installed") } else { String::new() };
        row(ui, &name, &self.t(about), &tag, chosen)
    }

    pub(super) fn begin(&mut self, ctx: &egui::Context, kind: Kind) {
        let ai = self.ai().filter(|a| a.kind == kind).unwrap_or_else(|| Ai::easiest(kind));
        self.stop_waiting();
        self.set_up = SetUp { ai: Some(ai), show_rest: self.set_up.show_rest, ..SetUp::default() };
        self.screen = Screen::SetUp;
        if kind == Kind::Local {
            self.background(ctx, || News::Servers(ai::local_servers()));
        }
    }

    // ------------------------------------------------------------ connecting it

    fn set_up_ai(&mut self, ui: &mut Ui) {
        let Some(mut ai) = self.set_up.ai.clone() else {
            self.screen = Screen::ChooseAi;
            return;
        };
        let name = match ai.kind {
            Kind::Local => self.t("ui_local_ai"),
            Kind::Other => self.t("ui_other_ai"),
            Kind::Command => self.t("ui_other_program"),
            k => k.name().to_string(),
        };
        theme::title(ui, self.fill("ui_set_up", &[("ai", &name)]), 26.0);
        ui.add_space(8.0);

        match (ai.kind, ai.way) {
            (Kind::Command, _) => {
                theme::muted(ui, self.t("d_command"));
                input(ui, &self.t("ui_ai_command"), field(&mut ai.command, "my-ai --quiet"));
            }
            (_, Way::Program) => {
                let program = match ai.kind {
                    Kind::Claude => "Claude Code",
                    Kind::ChatGpt => "Codex",
                    Kind::Gemini => "Gemini CLI",
                    k => k.name(),
                };
                theme::card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(self.fill("s_ready", &[("ai", program)])).wrap());
                });
                ui.add_space(4.0);
                self.model_field(ui, &mut ai);
            }
            (Kind::Local, _) => self.local_steps(ui, &mut ai),
            (Kind::Other, _) => {
                theme::muted(ui, self.t("d_other"));
                input(ui, &self.t("ui_ai_address"), field(&mut ai.address, "https://example.com/v1"));
                input(ui, &self.t("ui_ai_key"), field(&mut ai.key, "").password(true));
                self.model_field(ui, &mut ai);
            }
            _ => self.key_steps(ui, &mut ai),
        }
        // Everything typed here is worth keeping, whatever happens next.
        if self.set_up.ai.as_ref() != Some(&ai) {
            self.set_up.error = None;
        }
        self.set_up.ai = Some(ai.clone());

        ui.add_space(8.0);
        let ready = ai.is_ready() && !self.set_up.checking && !self.set_up.pulling;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(ready, |ui| {
                if theme::primary(ui, self.t("ui_check_use")).clicked() {
                    self.set_up.checking = true;
                    self.set_up.error = None;
                    let (ai, stop) = (ai.clone(), self.set_up.stop.clone());
                    self.background(ui.ctx(), move || {
                        let result = ai.check();
                        News::Checked(stop, ai, result)
                    });
                }
            });
            if self.set_up.checking {
                ui.spinner();
                ui.label(self.fill("ui_checking", &[("ai", &name)]));
            }
        });
        if let Some(e) = &self.set_up.error {
            let flag = theme::colors(ui).flag;
            ui.add(egui::Label::new(RichText::new(self.fill("ui_problem", &[("why", e)])).color(flag)).wrap());
        }
        if ai.kind.program().is_some() {
            let other = if ai.way == Way::Program {
                self.t("ui_use_key")
            } else {
                self.fill("ui_use_program", &[("program", ai.kind.program().unwrap_or(""))])
            };
            let there = ai.way == Way::Program || ai.kind.program().is_some_and(|p| ai::find(p).is_some());
            if there && theme::quiet(ui, other).clicked() {
                let way = if ai.way == Way::Program { Way::Key } else { Way::Program };
                self.set_up.ai = Some(Ai::new(ai.kind, way));
                self.set_up.models = Models::Unknown;
                self.set_up.error = None;
            }
        }
        if ai.way == Way::Key && !matches!(ai.kind, Kind::Other | Kind::Command) {
            self.helper(ui, ai.kind);
        }
    }

    fn load_models(&mut self, ctx: &egui::Context, ai: &Ai) {
        let ai = ai.clone();
        self.set_up.models = Models::Loading(ai.clone());
        self.background(ctx, move || {
            let list = ai.models();
            News::Models(ai, list)
        });
    }

    fn model_field(&mut self, ui: &mut Ui, ai: &mut Ai) {
        // A list belongs to one key and one address.
        if self.set_up.models.of().is_some_and(|of| !same_place(of, ai)) {
            self.set_up.models = Models::Unknown;
        }
        let unknown = matches!(self.set_up.models, Models::Unknown);
        // A program can take seconds to answer, and asking it needs no key.
        if unknown && ai.way == Way::Program {
            self.load_models(ui.ctx(), ai);
        }
        let usual = ai.kind.model(ai.way);
        let auto = match usual {
            "" => self.t("ui_model_auto"),
            m => format!("{}: {m}", self.t("ui_model_auto")),
        };
        // Another service has no usual model, so there one must be picked.
        let must_pick = ai.kind == Kind::Other;
        let shown = match ai.model.as_str() {
            "" if must_pick => self.t("ui_choose_model"),
            m if m == usual || m.is_empty() => auto.clone(),
            m => m.to_string(),
        };
        let name = self.t("ui_ai_model");
        ui.label(&name);
        ui.add_enabled_ui(!ai.address.trim().is_empty() || ai.way == Way::Program, |ui| {
            let button = drop_down(ui, &name, &shown);
            let menu = egui::Popup::menu(&button)
                .width(button.rect.width())
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(ui.available_width());
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
                    if unknown && ai.way == Way::Key {
                        self.load_models(ui.ctx(), ai);
                    }
                    self.model_list(ui, ai, (!must_pick).then_some((usual, auto.as_str())));
                });
            if menu.is_none() {
                self.set_up.find_model = None;
            }
        });
    }

    /// What drops down: the usual model first, then everything this AI offers.
    fn model_list(&mut self, ui: &mut Ui, ai: &mut Ai, usual: Option<(&str, &str)>) {
        const LONG: usize = 12;
        let just_opened = self.set_up.find_model.is_none();
        let mut find = self.set_up.find_model.take().unwrap_or_default();
        if matches!(&self.set_up.models, Models::Here(_, all) if all.len() > LONG) {
            let hint = self.t("ui_find_model");
            let r = theme::named(ui.add(field(&mut find, &hint)), &hint);
            if just_opened {
                r.request_focus();
            }
        }
        let typed = find.to_lowercase();
        let fits = |m: &str| typed.split_whitespace().all(|w| m.to_lowercase().contains(w));
        let mut picked = None;
        let mut any = false;
        // Without a least height, the menu would stay as small as it was while loading.
        egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, |ui| {
            if let Some((model, label)) = usual.filter(|(_, label)| fits(label)) {
                any = true;
                if ui.selectable_label(ai.model == model || ai.model.is_empty(), label).clicked() {
                    picked = Some(model.to_string());
                }
            }
            if let Models::Here(_, all) = &self.set_up.models {
                for m in all.iter().filter(|m| usual.is_none_or(|(u, _)| u != *m) && fits(m)) {
                    any = true;
                    let chosen = *m == ai.model;
                    let r = ui.selectable_label(chosen, m);
                    if chosen && just_opened {
                        r.scroll_to_me(Some(Align::Center));
                    }
                    if r.clicked() {
                        picked = Some(m.clone());
                    }
                }
                if !any {
                    theme::muted(ui, self.t("ui_no_match"));
                }
            }
        });
        let mut again = false;
        match &self.set_up.models {
            Models::Unknown | Models::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(self.t("ui_loading_models"));
                });
            }
            Models::Failed(_, why) => {
                theme::muted(ui, self.fill("ui_problem", &[("why", why)]));
                again = ui.button(self.t("ui_try_again")).clicked();
                // Without a list, a service that needs a model could not be used at all.
                if usual.is_none() {
                    input(ui, &self.t("ui_type_model"), field(&mut ai.model, ""));
                }
            }
            Models::Here(..) => {}
        }
        if again {
            self.load_models(ui.ctx(), ai);
        }
        if let Some(m) = picked {
            ai.model = m;
            ui.close();
        }
        // The list may arrive after the menu opened, and only then is there something to search.
        self.set_up.find_model = matches!(self.set_up.models, Models::Here(..)).then_some(find);
    }

    fn key_steps(&mut self, ui: &mut Ui, ai: &mut Ai) {
        let name = ai.kind.name();
        if matches!(ai.kind, Kind::OpenRouter | Kind::HuggingFace) {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(self.t("s_connect_body")).wrap());
                ui.horizontal(|ui| {
                    if self.set_up.waiting {
                        ui.spinner();
                        ui.label(self.t("s_waiting"));
                        if ui.button(self.t("ui_cancel")).clicked() {
                            self.stop_waiting();
                        }
                    } else if theme::primary(ui, self.t("s_connect")).clicked() {
                        self.connect_in_browser(ui.ctx(), ai.kind);
                    }
                });
            });
            ui.add_space(8.0);
            theme::title(ui, self.t("s_or_key"), 14.0);
        }
        step(ui, 1, &self.fill("s_key_1", &[("ai", name)]), |ui| {
            if ui.button(self.t("ui_open_website")).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(ai.kind.website()));
            }
        });
        step(ui, 2, &self.t("s_key_2"), |_| {});
        step(ui, 3, &self.t("s_key_3"), |ui| {
            theme::named(ui.add(field(&mut ai.key, "").password(true)), &self.t("ui_ai_key"));
            theme::muted(ui, self.t("ui_ai_key_note"));
        });
        if !ai.key.trim().is_empty() {
            self.model_field(ui, ai);
        }
    }

    fn local_steps(&mut self, ui: &mut Ui, ai: &mut Ai) {
        let Some(servers) = self.set_up.servers.clone() else {
            ui.spinner();
            return;
        };
        let look = |app: &mut Self, ui: &mut Ui| {
            if ui.button(app.t("ui_look_again")).clicked() {
                app.set_up.servers = None;
                app.background(ui.ctx(), || News::Servers(ai::local_servers()));
            }
        };
        if servers.is_empty() {
            step(ui, 1, &self.t("s_local_1"), |ui| {
                ui.horizontal(|ui| {
                    if ui.button(self.t("ui_open_website")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(Kind::Local.website()));
                    }
                    look(self, ui);
                });
            });
            step(ui, 2, &self.fill("s_local_2", &[("model", SMALL_MODEL)]), |_| {});
            step(ui, 3, &self.t("s_local_3"), |_| {});
            return;
        }
        for (name, address, models) in &servers {
            ui.label(self.fill("s_local_running", &[("name", name)]));
            if models.is_empty() && *name == "Ollama" {
                step(ui, 2, &self.fill("s_local_2", &[("model", SMALL_MODEL)]), |ui| {
                    if self.set_up.pulling {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(self.fill("ui_downloading", &[("model", SMALL_MODEL)]));
                        });
                    } else if theme::primary(ui, self.fill("ui_download", &[("model", SMALL_MODEL)])).clicked() {
                        self.set_up.pulling = true;
                        self.background(ui.ctx(), || News::Pulled(ai::pull(SMALL_MODEL)));
                    }
                });
            }
            for m in models {
                let chosen = ai.model == *m && ai.address == *address;
                if row(ui, m, "", "", chosen) {
                    ai.model = m.clone();
                    ai.address = address.clone();
                }
            }
        }
        look(self, ui);
    }

    /// Offers to hand the setup to an AI that can use a terminal.
    fn helper(&mut self, ui: &mut Ui, kind: Kind) {
        ui.add_space(18.0);
        ui.separator();
        ui.add_space(6.0);
        theme::title(ui, self.t("ui_helper_title"), 15.0);
        let helpers = ui
            .data(|d| d.get_temp::<Vec<(&'static str, std::path::PathBuf)>>(egui::Id::unique("helpers")))
            .unwrap_or_else(|| {
                let found = setup::helpers();
                ui.data_mut(|d| d.insert_temp(egui::Id::unique("helpers"), found.clone()));
                found
            });
        theme::muted(ui, self.t(if helpers.is_empty() { "ui_helper_none" } else { "ui_helper_body" }));
        let brief = setup::brief(kind, &self.settings.prefs().language_name());
        ui.horizontal_wrapped(|ui| {
            for (name, path) in &helpers {
                if ui.button(self.fill("ui_helper_button", &[("ai", name)])).clicked()
                    && let Err(e) = setup::start_helper(name, path, brief.clone())
                {
                    self.problem = Some(e);
                }
            }
            if theme::quiet(ui, self.t("ui_helper_copy")).clicked() {
                ui.ctx().copy_text(brief.clone());
            }
        });
    }

    fn connect_in_browser(&mut self, ctx: &egui::Context, kind: Kind) {
        let flow = match BrowserSignIn::new() {
            Ok(f) => f,
            Err(e) => {
                self.problem = Some(e);
                return;
            }
        };
        self.stop_waiting();
        self.set_up.waiting = true;
        let stop = self.set_up.stop.clone();
        let page = if kind == Kind::OpenRouter { flow.openrouter_page() } else { flow.huggingface_page() };
        ctx.open_url(egui::OpenUrl::new_tab(page));
        self.background(ctx, move || {
            News::SignedIn(if kind == Kind::OpenRouter {
                flow.finish_openrouter(&stop).map(|ai| (None, Some(ai)))
            } else {
                flow.finish_huggingface(&stop).map(|(who, ai)| (Some(who), Some(ai)))
            })
        });
    }

    pub(super) fn keep_ai(&mut self, ai: Ai) {
        self.change_settings(|s| {
            let p = s.prefs_mut();
            p.ai = Some(ai);
            p.asked = true;
        });
        self.new_era();
    }

    pub(super) fn hear_set_up(&mut self, ctx: &egui::Context, news: News) {
        match news {
            // The person may have gone back in the meantime, and even begun with another AI.
            News::Checked(stop, ..) if !Arc::ptr_eq(&stop, &self.set_up.stop) => {}
            News::Checked(_, ai, result) => {
                self.set_up.checking = false;
                if self.screen != Screen::SetUp || self.set_up.ai.as_ref() != Some(&ai) {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.keep_ai(ai);
                        self.go_on();
                    }
                    Err(e) => self.set_up.error = Some(e),
                }
            }
            News::Servers(s) => {
                if let Some(ai) = self.set_up.ai.as_mut().filter(|a| a.kind == Kind::Local && a.model.is_empty())
                    && let Some((_, address, models)) = s.iter().find(|x| !x.2.is_empty())
                {
                    ai.address = address.clone();
                    ai.model = models[0].clone();
                }
                self.set_up.servers = Some(s);
            }
            News::Models(asked, list) => {
                // The key or the address may have changed while the list was on its way.
                if self.set_up.ai.as_ref().is_some_and(|ai| same_place(ai, &asked)) {
                    self.set_up.models = match list {
                        Ok(all) if all.is_empty() => Models::Failed(asked, self.t("ui_no_models")),
                        Ok(all) => Models::Here(asked, all),
                        Err(why) => Models::Failed(asked, why),
                    };
                }
            }
            News::Pulled(result) => {
                self.set_up.pulling = false;
                match result {
                    Ok(()) => self.background(ctx, || News::Servers(ai::local_servers())),
                    Err(e) => self.set_up.error = Some(e),
                }
            }
            News::GitHubCode(code) => {
                ctx.open_url(egui::OpenUrl::new_tab(&code.page));
                self.set_up.github = Some(code.clone());
                let stop = self.set_up.stop.clone();
                if let Some(client) = GITHUB_CLIENT_ID {
                    self.background(ctx, move || {
                        News::SignedIn(account::github_finish(client, &code, &stop).map(|who| (Some(who), None)))
                    });
                }
            }
            News::SignedIn(Err(e)) => {
                if e != "cancelled" {
                    self.set_up.waiting = false;
                    self.set_up.github = None;
                    self.problem = Some(e);
                }
            }
            News::SignedIn(Ok((who, ai))) => {
                self.set_up.waiting = false;
                self.set_up.github = None;
                let connecting = self.screen == Screen::SetUp;
                if let Some(who) = who {
                    self.change_settings(|s| s.sign_in(who));
                }
                if let Some(ai) = ai
                    && (connecting || self.ai().is_none())
                {
                    self.keep_ai(ai);
                }
                self.language_changed();
                self.go_on();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ accounts

    /// Takes back what was begun on the account page. `false` if there was nothing.
    pub(super) fn close_account_step(&mut self) -> bool {
        let begun = self.set_up.waiting || self.set_up.github.is_some();
        self.stop_waiting();
        begun | self.set_up.local_name.take().is_some()
    }

    fn choose_account(&mut self, ui: &mut Ui) {
        theme::title(ui, self.t("ui_sign_in_title"), 26.0);
        theme::muted(ui, self.t("ui_sign_in_body"));
        ui.add_space(10.0);
        if let Some(code) = self.set_up.github.clone() {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(self.t("ui_github_code"));
                ui.add(egui::Label::new(RichText::new(&code.code).monospace().size(30.0)).selectable(true));
                ui.horizontal(|ui| {
                    if ui.button(self.t("ui_copy")).clicked() {
                        ui.ctx().copy_text(code.code.clone());
                    }
                    if ui.button(self.t("ui_open_website")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&code.page));
                    }
                    if ui.button(self.t("ui_cancel")).clicked() {
                        self.stop_waiting();
                    }
                    ui.spinner();
                });
            });
            return;
        }
        if self.set_up.waiting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(self.t("s_waiting"));
                if ui.button(self.t("ui_cancel")).clicked() {
                    self.stop_waiting();
                }
            });
            return;
        }
        for who in self.settings.accounts.clone() {
            if row(ui, &who.name, kind_name(who.kind, self), "", false) {
                self.change_settings(|s| s.sign_in(who));
                self.language_changed();
                return self.go_on();
            }
        }
        let github_note = if GITHUB_CLIENT_ID.is_some() { String::new() } else { self.t("ui_github_off") };
        ui.add_enabled_ui(GITHUB_CLIENT_ID.is_some(), |ui| {
            if row(ui, &self.t("ui_with_github"), &github_note, "", false)
                && let Some(client) = GITHUB_CLIENT_ID
            {
                self.stop_waiting();
                self.set_up.waiting = true;
                self.background(ui.ctx(), move || match account::github_start(client) {
                    Ok(code) => News::GitHubCode(code),
                    Err(e) => News::SignedIn(Err(e)),
                });
            }
        });
        if row(ui, &self.t("ui_with_huggingface"), &self.t("ui_huggingface_note"), "", false) {
            self.connect_in_browser(ui.ctx(), Kind::HuggingFace);
        }
        match self.set_up.local_name.take() {
            None => {
                if row(ui, &self.t("ui_local_account"), &self.t("ui_local_note"), "", false) {
                    self.set_up.local_name = Some(String::new());
                }
            }
            Some(mut typed) => {
                let made = theme::card(ui)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let f = input(ui, &self.t("ui_your_name"), field(&mut typed, ""));
                        let enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        theme::muted(ui, self.t("ui_local_note"));
                        theme::primary(ui, self.t("ui_create")).clicked() || enter
                    })
                    .inner;
                if made && !typed.trim().is_empty() {
                    self.change_settings(|s| s.sign_in(Account::new(AccountKind::Local, &typed)));
                    return self.go_on();
                }
                self.set_up.local_name = Some(typed);
            }
        }
        ui.add_space(10.0);
        if ui.button(self.t("ui_no_account")).clicked() {
            self.go_on();
        }
    }

    pub(super) fn account_menu(&mut self, ui: &mut Ui) {
        self.account_button(ui);
        self.theme_button(ui);
    }

    pub(super) fn account_button(&mut self, ui: &mut Ui) {
        let Some(who) = self.settings.account.clone() else {
            if ui.button(self.t("ui_sign_in")).clicked() {
                self.set_up.local_name = None;
                self.before_account = std::mem::replace(&mut self.screen, Screen::Account);
            }
            return;
        };
        ui.menu_button(&who.name, |ui| {
            theme::muted(ui, kind_name(who.kind, self));
            if ui.button(self.t("ui_sign_out")).clicked() {
                self.change_settings(|s| s.sign_out());
                self.language_changed();
            }
            if ui.button(self.t("ui_forget_account")).clicked() {
                self.change_settings(|s| s.forget(&who));
                self.language_changed();
            }
        });
    }

    pub(super) fn theme_button(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        let r = ui.add(egui::Button::new("").min_size(egui::vec2(34.0, 30.0)));
        let ink = theme::colors(ui).ink;
        let c = r.rect.center();
        ui.painter().circle_stroke(c, 6.5, Stroke::new(1.5, ink));
        let half = (0..=12).map(|i| c + 6.5 * egui::Vec2::angled(std::f32::consts::PI * (i as f32 / 12.0 - 0.5)));
        ui.painter().add(egui::Shape::convex_polygon(half.collect(), ink, Stroke::NONE));
        let r = theme::named(r, &self.t("ui_theme")).on_hover_text(self.t("ui_theme"));
        if r.clicked() {
            self.change_settings(|s| s.prefs_mut().dark = Some(!dark));
        }
    }
}

fn kind_name(kind: AccountKind, app: &App) -> &'static str {
    match kind {
        AccountKind::GitHub => "GitHub",
        AccountKind::HuggingFace => "Hugging Face",
        AccountKind::Local => app.book().get("ui_local_account"),
    }
}

pub(super) fn field<'t>(text: &'t mut String, hint: &str) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text).hint_text(hint.to_string()).desired_width(f32::INFINITY)
}

fn input(ui: &mut Ui, name: &str, field: egui::TextEdit) -> egui::Response {
    ui.label(name);
    theme::named(ui.add(field), name)
}

/// The closed form of a list. egui's own one opens a menu that stays as small as it was at
/// first, which is one row high when the list still has to be fetched.
fn drop_down(ui: &mut Ui, name: &str, shown: &str) -> egui::Response {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    let r = ui.add(egui::Button::new(shown).right_text("  ").truncate().min_size(size));
    let c = r.rect.right_center() - egui::vec2(18.0, 0.0);
    let corners = [(-5.0, -3.0), (5.0, -3.0), (0.0, 3.5)].map(|(x, y)| c + egui::vec2(x, y));
    let ink = ui.style().interact(&r).fg_stroke.color;
    ui.painter().add(egui::Shape::convex_polygon(corners.to_vec(), ink, Stroke::NONE));
    r.ctx.accesskit_node_builder(r.id, |n| {
        n.set_role(egui::accesskit::Role::ComboBox);
        n.set_label(name);
        n.set_value(shown);
    });
    r
}

pub(super) fn step(ui: &mut Ui, n: usize, text: &str, more: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let p = theme::colors(ui);
        let (spot, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), Sense::hover());
        ui.painter().circle(spot.center(), 12.0, p.page, Stroke::new(1.5, p.accent));
        ui.painter().text(spot.center(), egui::Align2::CENTER_CENTER, n, theme::strong(13.0), p.accent);
        ui.vertical(|ui| {
            ui.add_space(3.0);
            ui.add(egui::Label::new(text).wrap());
            more(ui);
            ui.add_space(6.0);
        });
    });
}

/// A wide choice with a name and a line about it.
pub(super) fn row(ui: &mut Ui, name: &str, about: &str, tag: &str, chosen: bool) -> bool {
    let p = theme::colors(ui);
    let builder = UiBuilder::new().id_salt(name).sense(Sense::click());
    let r = ui.scope_builder(builder, |ui| {
        let hot = ui.response().hovered() || ui.response().has_focus();
        let edge = if hot || chosen { p.accent } else { p.line };
        egui::Frame::new()
            .fill(if hot { p.picked } else { p.page })
            .stroke(Stroke::new(1.0, edge))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 20.0;
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).font(theme::strong(15.5)));
                    if !tag.is_empty() {
                        ui.label(RichText::new(tag).small().color(p.accent));
                    }
                });
                if !about.is_empty() {
                    ui.add(egui::Label::new(RichText::new(about).color(p.muted).size(13.5)).wrap());
                }
            });
    });
    theme::button_like(&r.response, name);
    r.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
