//! The window.

mod back;
#[cfg(test)]
mod checks;
mod files;
mod finder;
mod flags;
mod glow;
mod link;
mod map;
mod news;
mod reading;
mod ribbon;
mod start;
mod theme;

use crate::ai::Ai;
use crate::github::Repo;
use crate::lang::Lang;
use crate::phone::{Host, Phone};
use crate::reader::{self, Reading};
use crate::settings::{self, Account, Settings};
use crate::store::{Flag, Project, Words};
use crate::translate::{self, Batch, Item};
use crate::words::{Phrasebook, Span};
use crate::work::{self, Tongue};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

/// Shown in the title bar and the task bar.
const LOGO: &[u8] = include_bytes!("../../assets/logo/vibelens-256.png");
const CHECK_DISK: Duration = Duration::from_millis(900);
const SETTLE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Words,
    Both,
    Code,
}

#[derive(Clone, PartialEq)]
enum Screen {
    ChooseAi,
    SetUp,
    Account,
    Welcome,
    Main,
}

/// News from work done in the background.
enum News {
    /// The first number says for which project, AI and language the question was asked.
    Words(u64, String, Result<(), String>),
    Checked(Stop, Ai, Result<(), String>),
    Servers(Vec<(&'static str, String, Vec<String>)>),
    Models(Ai, Result<Vec<String>, String>),
    MyRepos(Option<String>, Result<Vec<Repo>, String>),
    Repos(String, Result<Vec<Repo>, String>),
    GitLab(String, Result<Vec<Repo>, String>),
    Brought(Stop, Result<PathBuf, String>),
    Pulled(Result<(), String>),
    SignedIn(Result<(Option<Account>, Option<Ai>), String>),
    GitHubCode(crate::account::GitHubCode),
    Files(PathBuf, Vec<String>),
    Named {
        era: u64,
        root: PathBuf,
        language: String,
        topics: bool,
        result: Result<(), String>,
    },
    Links(PathBuf, Result<crate::links::Uses, String>),
    Fetched(PathBuf, String, Result<(), String>),
    Renewed(PathBuf),
    Settled(Stop, Result<PathBuf, String>),
    Nothing,
    Folder(Option<PathBuf>),
    Changed(u32, Result<(), String>),
    Version(news::Version),
}

/// An open file.
struct Doc {
    file: String,
    text: String,
    saved: String,
    modified: Option<SystemTime>,
    lang: Option<Lang>,
    reading: Reading,
    items: Vec<Item>,
    /// The offline sentence for each item.
    said: Vec<Vec<Span>>,
    words: BTreeMap<String, Words>,
    about: String,
    /// Blocks the person opened or closed, by key.
    open: HashMap<String, bool>,
    code_shown: HashSet<String>,
    picked: Option<usize>,
    scroll_to_picked: bool,
    /// The same for the page of words, which only moves when something else asks it to.
    show_picked: bool,
    heights: HashMap<String, f32>,
    heights_for: f32,
    edited: Option<Instant>,
    /// Someone else changed the file while it had unsaved edits.
    clash: bool,
    failure: Option<String>,
    /// How many segments may be translated before asking.
    allowed: usize,
}

impl Doc {
    fn new(file: &str, text: String, modified: Option<SystemTime>, book: &Phrasebook) -> Self {
        let mut doc = Self {
            file: file.into(),
            saved: text.clone(),
            text,
            modified,
            lang: Lang::from_path(file.as_ref()),
            reading: Reading::default(),
            items: vec![],
            said: vec![],
            words: BTreeMap::new(),
            about: String::new(),
            open: HashMap::new(),
            code_shown: HashSet::new(),
            picked: None,
            scroll_to_picked: false,
            show_picked: false,
            heights: HashMap::new(),
            heights_for: 0.0,
            edited: None,
            clash: false,
            failure: None,
            allowed: translate::AT_ONCE,
        };
        doc.read(book);
        doc
    }

    fn read(&mut self, book: &Phrasebook) {
        self.edited = None;
        let Some(lang) = self.lang else { return };
        self.reading = reader::read(&self.text, lang);
        self.items = translate::items(&self.reading, &self.text);
        self.about = translate::about_key(&self.reading);
        self.picked = None;
        self.say(book);
    }

    fn say(&mut self, book: &Phrasebook) {
        self.said = self.reading.flat().iter().map(|(_, s)| book.say(&s.phrase)).collect();
        self.heights.clear();
    }

    fn is_edited(&self) -> bool {
        self.text != self.saved
    }
}

/// Translation of the open file: what is left to ask and what is on its way.
#[derive(Default)]
struct Work {
    file: String,
    language: String,
    left: VecDeque<Batch>,
    running: usize,
    done: usize,
    all: usize,
    source: Arc<(String, Reading, Vec<Item>)>,
    /// More segments remain than were allowed in one go.
    more: bool,
}

pub struct App {
    settings: Settings,
    settings_seen: Option<SystemTime>,
    screen: Screen,
    set_up: start::SetUp,
    finder: finder::Finder,
    project: Option<Project>,
    files: Vec<String>,
    guide: files::Guide,
    map: map::Map,
    /// The way back, the last step at the end.
    trail: Vec<back::Step>,
    /// Where "Sign in" was pressed.
    before_account: Screen,
    /// A file on its way from GitHub.
    fetching: Option<String>,
    moving: Option<files::Moving>,
    docs: Vec<Doc>,
    at: Option<usize>,
    view: View,
    work: Work,
    /// Goes up when the project, the AI or the language changes. Older answers no longer count.
    era: u64,
    flags: Vec<Flag>,
    flags_seen: Option<SystemTime>,
    words_seen: Option<SystemTime>,
    /// Flag text that differs from what is on disk.
    typing: HashMap<u32, String>,
    focus_flag: Option<u32>,
    preview_code: HashSet<u32>,
    /// What suggestions change, worked out once for each version of the file.
    compared: HashMap<u32, (u64, Option<Arc<crate::work::Comparison>>)>,
    find: String,
    problem: Option<String>,
    /// The light or dark choice the window was drawn with.
    dark: Option<Option<bool>>,
    connect_open: bool,
    host: Arc<Host>,
    phones: Vec<Phone>,
    phone_open: bool,
    language_open: Option<String>,
    updates: news::Updates,
    leaving: bool,
    may_leave: bool,
    checked_disk: Instant,
    looked_for_files: Instant,
    picking_folder: bool,
    send: Sender<News>,
    news: Receiver<News>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, folder: Option<PathBuf>) -> Self {
        let ctx = &cc.egui_ctx;
        if let Some(state) = &cc.wgpu_render_state {
            ribbon::install(state);
        }
        theme::install(ctx);
        let (send, news) = channel();
        let (settings, problem) = match settings::load_or_set_aside() {
            Ok((s, None)) => (s, None),
            Ok((s, Some(old))) => {
                let text = s.prefs().book().fill("ui_settings_damaged", &[("file", &old.display().to_string())]);
                (s, Some(text))
            }
            Err(e) => (Settings::default(), Some(e)),
        };
        let prefs = settings.prefs();
        let mut app = Self {
            settings_seen: settings::modified(),
            screen: if prefs.asked { Screen::Welcome } else { Screen::ChooseAi },
            settings,
            set_up: start::SetUp::default(),
            finder: finder::Finder::default(),
            project: None,
            files: vec![],
            guide: files::Guide::default(),
            map: map::Map::default(),
            trail: vec![],
            before_account: Screen::Welcome,
            fetching: None,
            moving: None,
            docs: vec![],
            at: None,
            view: View::Words,
            work: Work::default(),
            era: 0,
            flags: vec![],
            flags_seen: None,
            words_seen: None,
            typing: HashMap::new(),
            focus_flag: None,
            preview_code: HashSet::new(),
            compared: HashMap::new(),
            find: String::new(),
            problem,
            dark: None,
            connect_open: false,
            host: Host::new(vibelens_phone::Reach::Anywhere, {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            }),
            phones: Host::phones(),
            phone_open: false,
            language_open: None,
            updates: news::Updates::default(),
            leaving: false,
            may_leave: false,
            checked_disk: Instant::now(),
            looked_for_files: Instant::now(),
            picking_folder: false,
            send,
            news,
        };
        if Host::is_on() {
            app.host.switch_on();
        }
        let last = prefs.folder.filter(|f| prefs.asked && f.is_dir());
        if let Some(f) = folder.or(last) {
            app.open_folder(&f);
        }
        // The project may have changed on GitHub since it was last open.
        if let Some(root) = app.project.as_ref().filter(|p| p.online.is_some()).map(|p| p.root.clone()) {
            app.background(ctx, move || match crate::online::refresh(&root) {
                Ok(true) => News::Renewed(root),
                _ => News::Nothing,
            });
        }
        app
    }

    fn book(&self) -> &'static Phrasebook {
        self.settings.prefs().book()
    }

    /// A label in the person's language.
    fn t(&self, key: &'static str) -> String {
        self.book().get(key).to_string()
    }

    fn fill(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.book().fill(key, args)
    }

    fn ai(&self) -> Option<Ai> {
        self.settings.prefs().ai
    }

    fn change_settings(&mut self, edit: impl FnOnce(&mut Settings)) {
        match settings::change(edit) {
            Ok(s) => {
                self.settings = s;
                self.settings_seen = settings::modified();
            }
            Err(e) => self.problem = Some(e),
        }
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.settings.prefs().dark {
            Some(true) => egui::ThemePreference::Dark,
            Some(false) => egui::ThemePreference::Light,
            None => egui::ThemePreference::System,
        });
    }

    /// Does something slow without freezing the window.
    fn background(&self, ctx: &egui::Context, job: impl FnOnce() -> News + Send + 'static) {
        let (send, ctx) = (self.send.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(job());
            ctx.request_repaint();
        });
    }

    // ------------------------------------------------------------ project and files

    /// `false` when it stays with the project that is open.
    fn open_folder(&mut self, folder: &std::path::Path) -> bool {
        // Whatever else was on its way has been overtaken.
        self.stop_getting();
        if self.docs.iter().any(Doc::is_edited) {
            self.problem = Some(self.t("ui_unsaved"));
            return false;
        }
        match Project::open(folder) {
            Ok(p) => {
                self.keep_typing();
                self.files = p.files();
                self.host.set_folder(&p.root);
                self.project = Some(p);
                self.docs.clear();
                self.at = None;
                self.fetching = None;
                self.trail.clear();
                self.typing.clear();
                self.focus_flag = None;
                self.compared.clear();
                self.work = Work::default();
                self.new_guide();
                self.new_era();
                self.flags_seen = None;
                self.reload_flags();
                if self.screen == Screen::Welcome {
                    self.screen = Screen::Main;
                }
                let folder = folder.to_path_buf();
                self.change_settings(|s| s.prefs_mut().folder = Some(folder));
                true
            }
            Err(e) => {
                self.problem = Some(e);
                false
            }
        }
    }

    /// Answers that are still on their way belong to another project, AI or language.
    fn new_era(&mut self) {
        self.era += 1;
        self.work.running = 0;
        self.guide.ask_anew();
    }

    fn pick_folder(&mut self, ctx: &egui::Context) {
        if self.picking_folder {
            return;
        }
        self.picking_folder = true;
        self.background(ctx, || News::Folder(rfd::FileDialog::new().pick_folder()));
    }

    /// Writes the example game to a folder of its own and opens it.
    fn open_example(&mut self, ctx: &egui::Context) {
        let Some(home) = settings::folder() else { return };
        let folder = home.join("example").join("coin-catcher");
        let files = [
            ("player.gd", include_str!("../../examples/coin-catcher/player.gd")),
            ("coin.gd", include_str!("../../examples/coin-catcher/coin.gd")),
            ("game.gd", include_str!("../../examples/coin-catcher/game.gd")),
        ];
        let wrote = std::fs::create_dir_all(&folder).and_then(|()| {
            files
                .iter()
                .filter(|(n, _)| !folder.join(n).exists())
                .try_for_each(|(n, t)| std::fs::write(folder.join(n), t))
        });
        match wrote {
            Ok(()) => {
                if self.open_folder(&folder) {
                    self.open_file(ctx, "player.gd");
                }
            }
            Err(e) => self.problem = Some(e.to_string()),
        }
    }

    /// Opens a file without adding to the way back.
    fn show_file(&mut self, ctx: &egui::Context, file: &str) {
        self.keep_typing();
        self.fetching = None;
        self.show_topic_of(file);
        if let Some(i) = self.docs.iter().position(|d| d.file == file) {
            self.at = Some(i);
        } else {
            let Some(p) = self.project.clone() else { return };
            if p.online.as_ref().is_some_and(|o| !o.has(file)) {
                self.fetching = Some(file.to_string());
                let file = file.to_string();
                return self.background(ctx, move || {
                    let result = p.read(&file).map(drop);
                    News::Fetched(p.root, file, result)
                });
            }
            match p.read(file) {
                Ok(text) => {
                    let doc = Doc::new(file, text, p.modified(file), self.book());
                    self.docs.push(doc);
                    self.at = Some(self.docs.len() - 1);
                }
                Err(e) => {
                    self.problem = Some(e);
                    return;
                }
            }
        }
        self.find.clear();
        self.load_words();
        self.plan();
    }

    fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.at?)
    }

    fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.at?)
    }

    fn save(&mut self, index: usize) -> bool {
        if self.is_online() {
            if let Some(d) = self.docs.get(index).filter(|d| d.is_edited()) {
                let file = d.file.clone();
                self.settle(files::After::Save(file));
            }
            return false;
        }
        let (Some(p), Some(doc)) = (&self.project, self.docs.get_mut(index)) else { return false };
        if !doc.is_edited() {
            return true;
        }
        // Another program may have written the file a moment ago.
        let modified = p.modified(&doc.file);
        if modified.is_some() && modified != doc.modified {
            doc.modified = modified;
            doc.clash |= !p.read(&doc.file).is_ok_and(|now| now == doc.saved || now == doc.text);
        }
        if doc.clash {
            // The page asks which version to keep.
            (self.at, self.screen) = (Some(index), Screen::Main);
            return false;
        }
        if let Err(e) = p.write(&doc.file, &doc.text) {
            self.problem = Some(e);
            return false;
        }
        doc.saved = doc.text.clone();
        doc.modified = p.modified(&doc.file);
        doc.clash = false;
        let book = self.settings.prefs().book();
        doc.read(book);
        self.load_words();
        self.plan();
        true
    }

    // ------------------------------------------------------------ translation

    fn load_words(&mut self) {
        let language = self.settings.prefs().language;
        let Some(p) = &self.project else { return };
        self.words_seen = p.words_modified(&language);
        match p.words(&language) {
            Ok(mut all) => {
                for d in &mut self.docs {
                    let fresh = all.remove(&d.file).unwrap_or_default();
                    if fresh != d.words {
                        d.words = fresh;
                        d.heights.clear();
                    }
                }
            }
            Err(e) => self.problem = Some(e),
        }
    }

    /// Lists what the chosen AI still has to translate in the open file.
    fn plan(&mut self) {
        let ready = self.screen == Screen::Main && self.ai().is_some_and(|a| a.is_ready());
        let language = self.settings.prefs().language;
        let running = self.work.running;
        let Some(doc) = self.docs.get_mut(self.at.unwrap_or(usize::MAX)) else { return };
        let mut work = Work { file: doc.file.clone(), language, running, ..Work::default() };
        if ready && doc.lang.is_some() && !doc.items.is_empty() && !doc.is_edited() {
            doc.failure = None;
            let missing = doc.items.iter().filter(|i| !doc.words.contains_key(&i.key)).count();
            let about = Some(doc.about.clone()).filter(|k| !doc.words.contains_key(k));
            work.left = translate::batches(&doc.items, about, |i| !doc.words.contains_key(&i.key), doc.allowed).into();
            work.all = work.left.len();
            work.more = missing > doc.allowed;
            work.source = Arc::new((doc.text.clone(), doc.reading.clone(), doc.items.clone()));
        }
        self.work = work;
    }

    /// Keeps a few questions on their way until nothing is left.
    fn pump(&mut self, ctx: &egui::Context) {
        while self.work.running < work::AT_A_TIME {
            let (Some(ai), Some(project)) = (self.ai(), self.project.clone()) else { return };
            let Some(batch) = self.work.left.pop_front() else { return };
            self.work.running += 1;
            let source = self.work.source.clone();
            let (era, file) = (self.era, self.work.file.clone());
            let tongue = Tongue { code: self.work.language.clone(), name: self.settings.prefs().language_name() };
            self.background(ctx, move || {
                let result = work::translate_part(&project, &file, &source, &batch, &ai, &tongue);
                News::Words(era, file, result)
            });
        }
    }

    // ------------------------------------------------------------ news

    fn hear(&mut self, ctx: &egui::Context) {
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Words(era, _, _) if era != self.era => {}
                News::Words(_, file, result) => {
                    self.work.running = self.work.running.saturating_sub(1);
                    let current = self.work.file == file;
                    match result {
                        Ok(()) => {
                            if current {
                                self.work.done += 1;
                            }
                            self.load_words();
                            // An AI may leave parts out. They can be asked for again.
                            if current && self.work.running == 0 && self.work.left.is_empty() {
                                self.work.more =
                                    self.doc().is_some_and(|d| d.items.iter().any(|i| !d.words.contains_key(&i.key)));
                            }
                        }
                        Err(e) => {
                            // One clear message is better than the same one for every part.
                            if current {
                                self.work.left.clear();
                            }
                            if let Some(d) = self.docs.iter_mut().find(|d| d.file == file) {
                                d.failure = Some(e);
                            }
                        }
                    }
                }
                News::Files(root, f) => {
                    if self.project.as_ref().is_some_and(|p| p.root == root) {
                        self.files_are(f);
                    }
                }
                News::Version(v) => self.updates.version = Some(v),
                News::Folder(f) => {
                    self.picking_folder = false;
                    if let Some(f) = f {
                        self.open_folder(&f);
                    }
                }
                News::Changed(id, result) => {
                    self.reload_flags();
                    if let Err(e) = result {
                        self.problem = Some(e);
                    }
                    // Someone who is typing elsewhere goes on typing there.
                    if !ctx.text_edit_focused() {
                        self.focus_flag = Some(id);
                    }
                }
                n @ (News::Named { .. }
                | News::Links(..)
                | News::Fetched(..)
                | News::Renewed(_)
                | News::Settled(..)) => self.hear_files(ctx, n),
                n @ (News::MyRepos(..) | News::Repos(..) | News::GitLab(..) | News::Brought(..)) => self.hear_github(n),
                News::Nothing => {}
                other => self.hear_set_up(ctx, other),
            }
        }
    }

    fn reload_flags(&mut self) {
        let Some(p) = &self.project else { return };
        let seen = p.data_modified("flags.json");
        if seen == self.flags_seen && seen.is_some() {
            return;
        }
        match p.flags() {
            Ok(f) => {
                self.flags = f;
                self.flags_seen = seen;
            }
            Err(e) => {
                self.flags_seen = seen;
                self.problem = Some(e);
            }
        }
    }

    /// Notices what other programs did: an AI editing files, answering flags, or finishing setup.
    fn watch(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(CHECK_DISK);
        if self.checked_disk.elapsed() < CHECK_DISK {
            return;
        }
        self.checked_disk = Instant::now();
        if self.phone_open {
            self.phones = Host::phones();
        }
        if settings::modified() != self.settings_seen {
            self.settings_seen = settings::modified();
            if let Ok(s) = settings::load() {
                let before = self.settings.prefs();
                self.settings = s;
                let now = self.settings.prefs();
                if self.screen == Screen::SetUp && now.ai != before.ai {
                    self.go_on();
                }
                if now.language != before.language || now.ai != before.ai {
                    self.language_changed();
                }
            }
        }
        let Some(p) = self.project.clone() else { return };
        self.reload_flags();
        if p.words_modified(&self.settings.prefs().language) != self.words_seen {
            self.load_words();
        }
        if let Some(o) = &p.online {
            // A change taken on the phone brings the project here too.
            if let Some(folder) = crate::github::here(&o.repo) {
                self.is_now_at(&folder);
            }
            return;
        }
        self.compare_disk();
        if self.looked_for_files.elapsed() > Duration::from_secs(8) {
            self.looked_for_files = Instant::now();
            self.background(ctx, move || News::Files(p.root.clone(), p.files()));
        }
    }

    fn compare_disk(&mut self) {
        let Some(p) = self.project.clone() else { return };
        let book = self.book();
        let mut again = false;
        for d in &mut self.docs {
            let modified = p.modified(&d.file);
            if modified.is_none() || modified == d.modified {
                continue;
            }
            d.modified = modified;
            let Ok(text) = p.read(&d.file) else {
                d.clash |= d.is_edited();
                continue;
            };
            if text == d.saved {
                continue;
            }
            if text == d.text {
                d.saved = text;
                d.clash = false;
            } else if d.is_edited() {
                d.clash = true;
            } else {
                d.text = text.clone();
                d.saved = text;
                d.read(book);
                again = true;
            }
        }
        if again {
            self.load_words();
            self.plan();
        }
    }

    fn language_changed(&mut self) {
        let book = self.book();
        for d in &mut self.docs {
            d.say(book);
            d.words.clear();
        }
        self.new_guide();
        self.new_era();
        self.load_words();
        self.plan();
    }

    // ------------------------------------------------------------ drawing

    fn main_screen(&mut self, ui: &mut Ui) {
        egui::Panel::top("top").frame(bar(ui)).show(ui, |ui| self.top_bar(ui));
        // On the way into a file the map is still there, until the file has taken its place.
        let entering = self.map.is_entering();
        let has_flags = !entering && self.doc().is_some_and(|d| self.flags.iter().any(|f| f.file == d.file));
        // The page itself needs the most room, also in a small window.
        let all = ui.available_width();
        egui::Panel::left("files")
            .default_size(230.0)
            .size_range(160.0..=(all * if has_flags { 0.22 } else { 0.32 }).clamp(160.0, 420.0))
            .frame(side(ui))
            .show(ui, |ui| self.file_list(ui));
        if has_flags {
            egui::Panel::right("flags")
                .default_size(330.0)
                .size_range(230.0..=(all * 0.32).clamp(230.0, 520.0))
                .frame(side(ui))
                .show(ui, |ui| self.flag_list(ui));
        }
        let page = egui::Frame::new().fill(theme::colors(ui).back);
        egui::CentralPanel::default_margins().frame(page).show(ui, |ui| {
            if entering {
                return self.map_view(ui);
            }
            if let Some(shown) = self.map.shown(ui) {
                ui.set_opacity(shown);
            }
            if self.fetching.is_some() || (self.at.is_none() && self.files.is_empty()) {
                ui.add_space(ui.available_height() * 0.35);
                ui.vertical_centered(|ui| match &self.fetching {
                    Some(_) => drop(ui.spinner()),
                    None => drop(theme::muted(ui, self.t("ui_no_files"))),
                });
                return;
            }
            let Some(doc) = self.doc() else { return self.map_view(ui) };
            let view = if doc.lang.is_none() { View::Code } else { self.view };
            match view {
                View::Words => self.reading(ui),
                View::Code => {
                    if let Some(load) = self.at.and_then(|at| self.clash_note(ui, at)) {
                        self.settle_clash(load);
                    }
                    self.editor(ui)
                }
                View::Both => {
                    let half = ui.available_width() * 0.52;
                    egui::Panel::left("words-half")
                        .default_size(half)
                        .size_range(280.0..=(ui.available_width() - 240.0).max(300.0))
                        .frame(egui::Frame::new())
                        .show(ui, |ui| self.reading(ui));
                    egui::CentralPanel::no_frame().show(ui, |ui| self.editor(ui));
                }
            }
        });
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        const GAP: f32 = 12.0;
        let name = self.project.as_ref().map(Project::name).unwrap_or_default();
        let ai = self.ai().map_or(self.t("ui_choose_ai"), |a| a.name());
        let views = if self.doc().is_some_and(|d| d.lang.is_some()) {
            vec![(View::Words, "ui_words"), (View::Both, "ui_both"), (View::Code, "ui_code")]
        } else {
            vec![]
        };
        let edited = self.at.filter(|i| self.docs[*i].is_edited());
        let update = matches!(self.updates.version, Some(news::Version::Ready(_)));

        // Buttons must never lie on top of each other. What does not fit goes into one menu.
        let font = egui::TextStyle::Button.resolve(ui.style());
        let around = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
        let text = |t: &str, font: &egui::FontId| {
            ui.painter().layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE).size().x
        };
        let button = |t: &str| text(t, &font) + around;
        let square = 34.0 + ui.spacing().item_spacing.x;
        let mut left = square + button(&self.t("ui_map")) + GAP;
        left += views.iter().map(|(_, key)| button(&self.t(key))).sum::<f32>();
        left += edited.map_or(0.0, |_| button(&self.t("ui_save")));
        let restart = if update { button(&self.t("ui_update_restart")) } else { 0.0 };
        let who = self.settings.account.as_ref().map_or(self.t("ui_sign_in"), |a| a.name.clone());
        let language = button(&self.settings.prefs().language_name()).max(110.0) + 30.0;
        let all = [&who, &ai, &self.t("ui_connect"), &self.t("ui_phone")].map(|t| button(t)).iter().sum::<f32>();
        let all = all + square + language + restart;
        let bold = theme::strong(14.0);
        let room = ui.available_width() - left - GAP;
        let named = text(&name, &bold) + around;
        let roomy = room >= named.min(200.0) + all;
        let few = square + button(&self.t("ui_more")) + 14.0;
        let restart_fits = room >= 90.0 + few + restart;
        let right = match (roomy, restart_fits) {
            (true, _) => all,
            (_, true) => few + restart,
            _ => few,
        };
        let mut shown = name.clone();
        while text(&shown, &bold) + around > (room - right).max(70.0) && shown.chars().count() > 2 {
            shown = shown.chars().take(shown.chars().count() - 2).collect::<String>() + "…";
        }

        ui.horizontal(|ui| {
            if back::arrow(ui, &self.t("ui_back")).clicked() {
                self.back(ui.ctx());
            }
            let hint = self.t("ui_open_folder");
            let hint = if shown == name { hint } else { format!("{name}\n{hint}") };
            let project = ui.button(RichText::new(shown).font(bold)).on_hover_text(hint);
            if theme::named(project, &name).clicked() {
                self.screen = Screen::Welcome;
            }
            let on_map = self.at.is_none() && self.fetching.is_none();
            if ui.selectable_label(on_map, self.t("ui_map")).clicked() {
                self.leave_file();
            }
            ui.add_space(GAP);
            for (v, key) in views {
                if ui.selectable_label(self.view == v, self.t(key)).clicked() {
                    self.view = v;
                }
            }
            if let Some(i) = edited.filter(|i| *i < self.docs.len())
                && theme::primary(ui, self.t("ui_save")).clicked()
            {
                self.save(i);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if roomy {
                    self.account_menu(ui);
                    self.language_menu(ui);
                    self.ways_out(ui, &ai);
                    self.update_button(ui);
                    return;
                }
                let more = RichText::new(self.t("ui_more"));
                let more = if update && !restart_fits { more.color(theme::colors(ui).accent) } else { more };
                ui.menu_button(more, |ui| {
                    if !restart_fits {
                        self.update_button(ui);
                    }
                    self.ways_out(ui, &ai);
                    let language = self.settings.prefs().language_name();
                    let menu = ui.menu_button(language, |ui| self.languages(ui)).response;
                    theme::named(menu, &self.t("ui_language"));
                    self.account_button(ui);
                });
                self.theme_button(ui);
                if restart_fits {
                    self.update_button(ui);
                }
            });
        });
    }

    /// The buttons that lead to an AI, another program or a phone.
    fn ways_out(&mut self, ui: &mut Ui, ai: &str) {
        if ui.button(ai).on_hover_text(self.t("ui_your_ai")).clicked() {
            self.screen = Screen::ChooseAi;
        }
        if ui.button(self.t("ui_connect")).clicked() {
            self.connect_open = true;
        }
        if ui.button(self.t("ui_phone")).clicked() {
            self.phone_open = true;
        }
    }

    fn language_menu(&mut self, ui: &mut Ui) {
        let shown = self.settings.prefs().language_name();
        let menu = egui::ComboBox::from_id_salt("language").selected_text(shown).width(110.0);
        let menu = menu.show_ui(ui, |ui| self.languages(ui));
        theme::named(menu.response, &self.t("ui_language"));
    }

    fn languages(&mut self, ui: &mut Ui) {
        let now = self.settings.prefs().language;
        let mut chosen = None;
        for (code, book) in crate::words::built_in() {
            if ui.selectable_label(*code == now, &book.name).clicked() {
                chosen = Some(code.clone());
            }
        }
        ui.separator();
        if ui.selectable_label(false, self.t("ui_other_language")).clicked() {
            self.language_open = Some(String::new());
        }
        if let Some(c) = chosen.filter(|c| *c != now) {
            self.change_settings(|s| s.prefs_mut().language = c);
            self.language_changed();
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let (hint, name) = (self.t("ui_cannot_read"), self.t("ui_code"));
        let Some(doc) = self.at.and_then(|i| self.docs.get_mut(i)) else { return };
        if doc.lang.is_none() {
            egui::Frame::new().inner_margin(14).show(ui, |ui| theme::muted(ui, hint));
        }
        let picked = doc.picked.map(|i| doc.items[i].bytes.clone());
        let lang = doc.lang;
        let mut scroll = egui::ScrollArea::both().id_salt(("code", &doc.file)).auto_shrink(false);
        if std::mem::take(&mut doc.scroll_to_picked)
            && let Some(i) = doc.picked
        {
            let line = ui.text_style_height(&egui::TextStyle::Monospace);
            scroll = scroll.vertical_scroll_offset(((doc.items[i].start as f32 - 5.0) * line).max(0.0));
        }
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
            // Colouring is worth doing once per change, not once per frame.
            let key = egui::Id::unique((text.as_str(), &picked, ui.visuals().dark_mode));
            let known = ui.data(|d| d.get_temp::<Arc<egui::Galley>>(key));
            known.unwrap_or_else(|| {
                let mut job = theme::code(ui, text.as_str(), lang, picked.clone(), 13.5);
                job.wrap.max_width = f32::INFINITY;
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                ui.data_mut(|d| {
                    d.remove_by_type::<Arc<egui::Galley>>();
                    d.insert_temp(key, galley.clone());
                });
                galley
            })
        };
        let changed = scroll
            .show(ui, |ui| {
                let field = ui.add(
                    egui::TextEdit::multiline(&mut doc.text)
                        .code_editor()
                        .frame(egui::Frame::new().inner_margin(12))
                        .desired_width(f32::INFINITY)
                        .layouter(&mut layouter),
                );
                theme::named(field, &name).changed()
            })
            .inner;
        if changed {
            doc.edited = Some(Instant::now());
            ui.ctx().request_repaint_after(SETTLE);
        }
    }

    fn leave(&mut self, ctx: &egui::Context) {
        self.may_leave = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn windows(&mut self, ctx: &egui::Context) {
        self.phone_window(ctx);
        self.moving_window(ctx);
        if self.connect_open {
            let program = crate::setup::program().display().to_string();
            let folder = self.project.as_ref().map(|p| p.root.display().to_string()).unwrap_or_default();
            let shell = |t: &str| {
                if t.contains([' ', '\'', '"', '\\']) {
                    format!("\"{}\"", t.replace('"', "\\\""))
                } else {
                    t.to_string()
                }
            };
            let claude = format!("claude mcp add vibelens -- {} mcp {}", shell(&program), shell(&folder));
            let json =
                serde_json::json!({ "mcpServers": { "vibelens": { "command": program, "args": ["mcp", folder] } } });
            let json = serde_json::to_string_pretty(&json).unwrap_or_default();
            let modal = window("connect", ctx).show(ctx, |ui| {
                ui.set_width(560.0);
                theme::title(ui, self.t("ui_connect"), 20.0);
                theme::muted(ui, self.t("ui_connect_body"));
                let steps = |ui: &mut Ui| {
                    for (label, text) in [("ui_connect_claude", &claude), ("ui_connect_json", &json)] {
                        ui.add_space(10.0);
                        ui.label(self.t(label));
                        theme::card(ui).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(RichText::new(text.as_str()).monospace().size(12.5))
                                    .wrap()
                                    .selectable(true),
                            );
                            if ui.button(self.t("ui_copy")).clicked() {
                                ui.ctx().copy_text(text.clone());
                            }
                        });
                    }
                };
                tall(ui, steps);
                ui.add_space(10.0);
                ui.label(self.t("ui_connect_after"));
                ui.add_space(6.0);
                theme::primary(ui, self.t("ui_close")).clicked()
            });
            if modal.inner || modal.should_close() {
                self.connect_open = false;
            }
        }
        if let Some(mut typed) = self.language_open.take() {
            let modal = window("language", ctx).show(ctx, |ui| {
                ui.set_width(380.0);
                theme::title(ui, self.t("ui_other_language"), 20.0);
                theme::muted(ui, self.t("ui_other_language_hint"));
                let field = ui.add(egui::TextEdit::singleline(&mut typed).desired_width(f32::INFINITY));
                let field = theme::named(field, &self.t("ui_other_language"));
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    let ok = theme::primary(ui, self.t("ui_continue")).clicked();
                    (ok || enter, ui.button(self.t("ui_cancel")).clicked())
                })
                .inner
            });
            let (ok, cancel) = modal.inner;
            let name = typed.trim().to_string();
            if ok && !name.is_empty() {
                self.change_settings(|s| s.prefs_mut().language = name);
                self.language_changed();
            } else if !cancel && !modal.should_close() {
                self.language_open = Some(typed);
            }
        }
        if self.leaving {
            let modal = window("leaving", ctx).show(ctx, |ui| {
                ui.set_width(380.0);
                theme::title(ui, self.t("ui_unsaved"), 18.0);
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let save = theme::primary(ui, self.t("ui_save_close")).clicked();
                    (save, ui.button(self.t("ui_close_anyway")).clicked(), ui.button(self.t("ui_cancel")).clicked())
                })
                .inner
            });
            let (save, leave, stay) = modal.inner;
            let edited: Vec<usize> = (0..self.docs.len()).filter(|i| self.docs[*i].is_edited()).collect();
            if save && self.is_online() {
                self.leaving = false;
                self.settle(files::After::Leave);
            } else if leave || (save && edited.into_iter().all(|i| self.save(i))) {
                self.leave(ctx);
            } else if stay || save || modal.should_close() {
                self.leaving = false;
                self.updates.start_again = false;
            }
        }
        if let Some(why) = self.problem.clone() {
            let modal = window("problem", ctx).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.add(egui::Label::new(self.fill("ui_problem", &[("why", &why)])).wrap().selectable(true));
                ui.add_space(8.0);
                theme::primary(ui, self.t("ui_close")).clicked()
            });
            if modal.inner || modal.should_close() {
                self.problem = None;
            }
        }
    }
}

/// Scrolls what does not fit into the window, with room for what is above and below it.
fn tall<R>(ui: &mut Ui, show: impl FnOnce(&mut Ui) -> R) -> R {
    let most = (ui.ctx().content_rect().height() - 260.0).max(120.0);
    egui::ScrollArea::vertical().max_height(most).auto_shrink([false, true]).show(ui, show).inner
}

fn window(name: &str, ctx: &egui::Context) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(name)).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(22))
}

fn bar(ui: &Ui) -> egui::Frame {
    egui::Frame::new().fill(theme::colors(ui).panel).inner_margin(egui::Margin::symmetric(12, 8))
}

fn side(ui: &Ui) -> egui::Frame {
    egui::Frame::new().fill(theme::colors(ui).panel).inner_margin(12)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.hear(&ctx);
        self.watch(&ctx);
        self.pump(&ctx);
        let dark = self.settings.prefs().dark;
        if self.dark != Some(dark) {
            self.dark = Some(dark);
            self.apply_theme(&ctx);
        }
        let book = self.book();
        if let Some(d) = self.doc_mut()
            && d.edited.is_some_and(|t| t.elapsed() > SETTLE)
        {
            d.read(book);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
            && let Some(i) = self.at
        {
            self.save(i);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.may_leave && self.docs.iter().any(Doc::is_edited) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leaving = true;
        }
        self.back_keys(&ctx);
        match self.screen.clone() {
            Screen::Main => self.main_screen(ui),
            _ => self.start_screen(ui),
        }
        self.windows(&ctx);
        self.learn(&ctx);
        self.look_for_update(&ctx);
    }

    fn on_exit(&mut self) {
        self.set_up.stop.store(true, Ordering::Relaxed);
        self.keep_typing();
        // The questions end with this program, so nobody is working on these flags any more.
        crate::work::give_up();
        if self.updates.start_again
            && let Some(place) = crate::update::place()
            && let Err(e) = crate::update::start(&place)
        {
            eprintln!("{e}");
        }
    }
}

pub fn run(folder: Option<PathBuf>) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VibeLens")
            .with_app_id("vibelens")
            .with_icon(eframe::icon_data::from_png_bytes(LOGO).unwrap_or_default())
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "vibelens",
        options,
        Box::new(|cc| {
            let mut app = App::new(cc, folder);
            app.keep_updated();
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

type Stop = Arc<AtomicBool>;
