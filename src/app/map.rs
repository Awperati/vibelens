//! The map: every topic of the project as an island of files, with lines between what is
//! connected. It can be moved, zoomed and pressed.

use super::back::Step;
use super::glow::{Beam, Glow};
use super::{App, theme};
use crate::lang::Lang;
use crate::links::Uses;
use crate::names::Group;
use eframe::egui::{
    self, Align2, Color32, FontId, Id, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

const CARD: Vec2 = vec2(178.0, 46.0);
const GAP: f32 = 16.0;
const EDGE: f32 = 18.0;
const HEAD: f32 = 48.0;
/// Room between islands.
const SEA: f32 = 130.0;
/// More cards than this would hide the rest of the map. The list on the left has them all.
const MOST_CARDS: usize = 48;
/// From this zoom on, names can be read.
const READABLE: f32 = 0.55;
/// Below this, a topic shows what it is instead of its files.
const FAR: f32 = 0.36;
/// In a project with many topics, none is too small to be labelled from far away.
const LEAST: Vec2 = vec2(820.0, 400.0);
const CLOSEST: f32 = 2.2;
/// What the card in the corner takes from the width.
const CARD_ROOM: f32 = 350.0;
/// How fast the map moves to where it should be.
const PACE: f32 = 11.0;
/// The part of a dive that is too small to be seen.
const REST: f32 = 0.03;
/// Seconds in which the text of a file appears.
const APPEAR: f64 = 0.16;

#[derive(Clone, PartialEq)]
enum Pick {
    Topic(usize),
    File(String),
}

struct Island {
    name: String,
    say: String,
    count: usize,
    rect: Rect,
    /// Files that have no card.
    more: usize,
}

/// A place on the map to come back to.
pub struct Spot {
    layout: u64,
    at: (Pos2, f32),
    untouched: bool,
    picked: Option<Pick>,
}

/// The way into a file, where its card grows into the page, or out of it again.
struct Dive {
    file: String,
    card: Rect,
    from: (Pos2, f32),
    to: (Pos2, f32),
    /// Where the map stays when this is over.
    after: (Pos2, f32),
    /// Falls from 1 to 0.
    left: f32,
    inward: bool,
}

impl Dive {
    /// The zoom changes evenly and the card moves in a straight line on the screen.
    fn now(&self) -> (Pos2, f32) {
        let zoom = self.to.1 * (self.from.1 / self.to.1).powf(self.left);
        let card = self.card.center();
        let (a, b) = ((card - self.from.0) * self.from.1, (card - self.to.0) * self.to.1);
        (card - (b + (a - b) * self.left) / zoom, zoom)
    }

    /// How much of the page the card has become, from 0 to 1.
    fn page(&self) -> f32 {
        let gone = ((1.0 - self.left) / (1.0 - REST)).clamp(0.0, 1.0);
        if self.inward { gone * gone } else { (1.0 - gone) * (1.0 - gone) }
    }
}

struct Card {
    file: String,
    island: usize,
    rect: Rect,
}

#[derive(Default)]
pub struct Map {
    built: bool,
    islands: Vec<Island>,
    cards: Vec<Card>,
    /// Card numbers that are connected.
    lines: Vec<(usize, usize)>,
    /// Islands that are connected, and by how many files.
    ties: BTreeMap<(usize, usize), usize>,
    /// The strongest of them.
    main_ties: BTreeSet<(usize, usize)>,
    /// Which way most of a tie goes. More than 0 is from the first island to the second.
    ways: HashMap<(usize, usize), isize>,
    /// How many lines each card has.
    counts: Vec<usize>,
    used_by: HashMap<String, Vec<String>>,
    centre: Pos2,
    zoom: f32,
    goal: Option<(Pos2, f32)>,
    /// The person has not moved the map, so it may be fitted again.
    untouched: bool,
    seen: Vec2,
    picked: Option<Pick>,
    /// Which island each file is on, also those without a card.
    home: HashMap<String, usize>,
    /// Differs when things are in other places than before.
    layout: u64,
    dive: Option<Dive>,
    /// The file that was just left. The map comes out of it when it is drawn.
    leaving: Option<String>,
    /// When a file took the place of the map.
    landed: Option<f64>,
}

impl Map {
    pub fn changed(&mut self) {
        self.built = false;
    }

    pub fn is_entering(&self) -> bool {
        self.dive.as_ref().is_some_and(|d| d.inward)
    }

    /// Whether something nearer than the whole map is shown, or something is chosen.
    pub fn is_inside(&self) -> bool {
        self.built && (!self.untouched || self.picked.is_some())
    }

    /// How visible a file is that was just entered. `None` when it is there.
    pub fn shown(&mut self, ui: &Ui) -> Option<f32> {
        let part = (ui.input(|i| i.time) - self.landed?) / APPEAR;
        if part >= 1.0 {
            self.landed = None;
            return None;
        }
        ui.ctx().request_repaint();
        Some(part.max(0.0) as f32)
    }

    /// Where the map is, or will be once it stops moving.
    pub fn spot(&self) -> Spot {
        let at = self.dive.as_ref().map(|d| d.after).or(self.goal).unwrap_or((self.centre, self.zoom));
        Spot { layout: self.layout, at, untouched: self.untouched, picked: self.picked.clone() }
    }

    fn card_or_island(&self, file: &str) -> Option<Rect> {
        self.card_of(file).map(|c| c.rect).or_else(|| Some(self.islands.get(*self.home.get(file)?)?.rect))
    }

    /// The view in which a card is as wide as the page.
    fn filled(&self, card: Rect) -> (Pos2, f32) {
        (card.center(), (self.seen.x / card.width()).max(0.02))
    }

    pub fn enter(&mut self, file: &str) {
        self.leaving = None;
        let Some(card) = self.card_or_island(file).filter(|_| self.built && self.zoom > 0.0) else { return };
        let after = self.spot().at;
        self.goal = None;
        self.dive = Some(Dive {
            file: file.into(),
            card,
            from: (self.centre, self.zoom),
            to: self.filled(card),
            after,
            left: 1.0,
            inward: true,
        });
    }

    /// To a place from before, or to the whole map. `file` is what was open until now.
    pub fn go_to(&mut self, spot: Option<Spot>, file: Option<String>) {
        let entering = self.dive.take().is_some_and(|d| d.inward);
        self.landed = None;
        self.picked = None;
        let at = match spot {
            Some(s) => {
                let same = s.layout == self.layout;
                self.untouched = s.untouched || !same;
                // The whole map is shown the way it is at first.
                let keep = |p: &Pick| !self.untouched && (same || matches!(p, Pick::File(_)));
                self.picked = s.picked.filter(keep);
                (!self.untouched).then_some(s.at)
            }
            None => {
                self.untouched = true;
                None
            }
        };
        let at = at.unwrap_or_else(|| self.fit(self.whole(), self.seen, 1.15));
        if file.is_none() || entering {
            self.goal = self.built.then_some(at);
        } else {
            (self.centre, self.zoom) = at;
            self.goal = None;
            self.leaving = file;
        }
    }

    /// Starts the way out of the file that was open.
    fn leave(&mut self) {
        let Some(file) = self.leaving.take() else { return };
        let Some(card) = self.card_or_island(&file) else { return };
        let to = (self.centre, self.zoom);
        let from = self.filled(card);
        self.dive = Some(Dive { file, card, from, to, after: to, left: 1.0, inward: false });
        (self.centre, self.zoom) = from;
    }

    /// One frame of a dive.
    fn dive(&mut self, ui: &Ui) {
        let Some(d) = &mut self.dive else { return };
        d.left *= (-ui.input(|i| i.stable_dt).min(0.05) * PACE).exp();
        (self.centre, self.zoom) = d.now();
        if d.left < REST {
            (self.centre, self.zoom) = d.after;
            self.landed = d.inward.then(|| ui.input(|i| i.time));
            self.dive = None;
        }
        ui.ctx().request_repaint();
    }

    fn build(&mut self, groups: &[Group], uses: Option<&Uses>) {
        let old: Vec<String> = self.islands.iter().map(|i| i.name.clone()).collect();
        // Things may move, so a dive ends where it would have ended.
        let landed = self.dive.as_ref().filter(|d| d.inward).map_or(self.landed, |_| Some(f64::MIN));
        let (centre, zoom) = self.dive.as_ref().map_or((self.centre, self.zoom), |d| d.after);
        *self = Map {
            built: true,
            centre,
            zoom,
            seen: self.seen,
            untouched: self.untouched,
            picked: self.picked.take(),
            leaving: self.leaving.take(),
            landed,
            home: groups.iter().enumerate().flat_map(|(i, g)| g.files.iter().map(move |f| (f.clone(), i))).collect(),
            ..Map::default()
        };
        let home: HashMap<&str, usize> =
            groups.iter().enumerate().flat_map(|(i, g)| g.files.iter().map(move |f| (f.as_str(), i))).collect();
        let mut weight: HashMap<&str, usize> = HashMap::new();
        for (from, to) in uses.into_iter().flatten().flat_map(|(f, all)| all.iter().map(move |t| (f, t))) {
            self.used_by.entry(to.clone()).or_default().push(from.clone());
            *weight.entry(from).or_default() += 1;
            *weight.entry(to).or_default() += 1;
            if let (Some(&a), Some(&b)) = (home.get(from.as_str()), home.get(to.as_str()))
                && a != b
            {
                *self.ties.entry((a.min(b), a.max(b))).or_default() += 1;
                *self.ways.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        for i in 0..groups.len() {
            let mut own: Vec<_> = self.ties.iter().filter(|((a, b), _)| *a == i || *b == i).collect();
            own.sort_by_key(|(t, n)| (std::cmp::Reverse(**n), **t));
            self.main_ties.extend(own.into_iter().take(2).map(|(t, _)| *t));
        }
        let mut sizes = vec![];
        let mut shown: Vec<Vec<&String>> = vec![];
        for g in groups {
            let mut files: Vec<&String> = g.files.iter().collect();
            if files.len() > MOST_CARDS {
                files.sort_by_key(|f| std::cmp::Reverse(weight.get(f.as_str()).copied().unwrap_or(0)));
                files.truncate(MOST_CARDS - 1);
                files.sort();
            }
            let spots = files.len() + usize::from(files.len() < g.files.len());
            let across = ((spots as f32 * 1.35 * CARD.y / CARD.x).sqrt().ceil() as usize).clamp(1, spots.max(1));
            let down = spots.div_ceil(across);
            sizes.push((
                across,
                vec2(
                    across as f32 * (CARD.x + GAP) - GAP + 2.0 * EDGE,
                    down as f32 * (CARD.y + GAP) - GAP + 2.0 * EDGE + HEAD,
                ),
            ));
            shown.push(files);
            if groups.len() > 4
                && let Some((_, size)) = sizes.last_mut()
            {
                *size = size.max(LEAST);
            }
        }
        let places = place(&sizes.iter().map(|s| s.1).collect::<Vec<_>>(), &self.ties);
        let mut number: HashMap<&str, usize> = HashMap::new();
        for (i, g) in groups.iter().enumerate() {
            let rect = Rect::from_center_size(places[i], sizes[i].1);
            for (n, f) in shown[i].iter().enumerate() {
                let at = vec2((n % sizes[i].0) as f32 * (CARD.x + GAP), (n / sizes[i].0) as f32 * (CARD.y + GAP));
                let rect = Rect::from_min_size(rect.min + vec2(EDGE, EDGE + HEAD) + at, CARD);
                number.insert(f, self.cards.len());
                self.cards.push(Card { file: f.to_string(), island: i, rect });
            }
            let more = g.files.len() - shown[i].len();
            self.islands.push(Island { name: g.name.clone(), say: g.say.clone(), count: g.files.len(), rect, more });
        }
        for (from, to) in uses.into_iter().flatten().flat_map(|(f, all)| all.iter().map(move |t| (f, t))) {
            if let (Some(&a), Some(&b)) = (number.get(from.as_str()), number.get(to.as_str())) {
                self.lines.push((a, b));
            }
        }
        self.counts = vec![0; self.cards.len()];
        for &(a, b) in &self.lines {
            self.counts[a] += 1;
            self.counts[b] += 1;
        }
        let new = self.islands.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        if new != old {
            self.picked = self.picked.take().filter(|p| matches!(p, Pick::File(_)));
            self.untouched = true;
        }
        let mut layout = DefaultHasher::new();
        for i in &self.islands {
            (&i.name, format!("{:?}", i.rect)).hash(&mut layout);
        }
        self.layout = layout.finish();
    }

    fn whole(&self) -> Rect {
        self.islands.iter().fold(Rect::NOTHING, |r, i| r.union(i.rect))
    }

    /// The view that shows an area as large as possible.
    fn fit(&self, area: Rect, view: Vec2, closest: f32) -> (Pos2, f32) {
        let room = (view - vec2(70.0, 110.0)).max(vec2(50.0, 50.0));
        let zoom = (room.x / area.width().max(1.0)).min(room.y / area.height().max(1.0)).clamp(0.02, closest);
        (area.center(), zoom)
    }

    /// The same, but next to the card that says what was chosen.
    fn beside_card(&self, area: Rect, view: Vec2) -> (Pos2, f32) {
        let taken = if view.x > 2.2 * CARD_ROOM { CARD_ROOM } else { 0.0 };
        let (centre, zoom) = self.fit(area, view - vec2(taken, 0.0), 1.3);
        (centre - vec2(taken / 2.0 / zoom, 0.0), zoom)
    }

    fn card_of(&self, file: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.file == file)
    }
}

/// Finds room for islands. The most connected one is in the middle and the others are around it,
/// next to what they are connected to, so that the lines between them can be seen.
fn place(sizes: &[Vec2], ties: &BTreeMap<(usize, usize), usize>) -> Vec<Pos2> {
    let tie = |a: usize, b: usize| ties.get(&(a.min(b), a.max(b))).copied().unwrap_or(0) as f32;
    let n = sizes.len();
    let mut around: Vec<usize> = (0..n).collect();
    let mut at = vec![Pos2::ZERO; n];
    if n > 4 {
        let known = |a: usize| (0..n).filter(|b| *b != a).map(|b| (1.0 + tie(a, b)).ln()).sum::<f32>();
        let middle = (0..n).max_by(|a, b| known(*a).total_cmp(&known(*b)).then(b.cmp(a))).unwrap_or(0);
        around.retain(|i| *i != middle);
    }
    // Each place in the ring goes to whatever is connected most to the one before it.
    let mut ring: Vec<usize> = vec![];
    while !around.is_empty() {
        let last = ring.last().copied();
        let best = (0..around.len())
            .max_by(|a, b| {
                let to = |i: &usize| last.map_or(0.0, |l| tie(l, around[*i]));
                to(a).total_cmp(&to(b)).then(b.cmp(a))
            })
            .unwrap_or(0);
        ring.push(around.remove(best));
    }
    if n == 2 || n == 3 {
        // A few stand side by side.
        let mut x = 0.0;
        for &i in &ring {
            at[i] = pos2(x + sizes[i].x / 2.0, 0.0);
            x += sizes[i].x + SEA;
        }
        return at;
    }
    if n == 1 {
        return at;
    }
    let angle = |k: usize| k as f32 / ring.len() as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let clash = |at: &[Pos2]| {
        let rect = |i: usize| Rect::from_center_size(at[i], sizes[i] + Vec2::splat(SEA));
        (0..n).any(|a| (a + 1..n).any(|b| rect(a).intersects(rect(b))))
    };
    // The ring grows until nothing touches.
    let mut reach = 200.0;
    loop {
        for (k, &i) in ring.iter().enumerate() {
            at[i] = pos2(angle(k).cos() * reach * 1.55, angle(k).sin() * reach);
        }
        if !clash(&at) {
            return at;
        }
        reach *= 1.03;
    }
}

fn colour(i: usize, dark: bool) -> Color32 {
    let hue = (0.61 + i as f32 * 0.381_966).fract();
    let (s, v) = if dark { (0.42, 0.88) } else { (0.62, 0.66) };
    egui::ecolor::Hsva::new(hue, s, v, 1.0).into()
}

fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    a.lerp_to_gamma(b, part)
}

fn curve(a: Pos2, b: Pos2, stroke: Stroke) -> Shape {
    let d = b - a;
    let bend = if d.x.abs() > d.y.abs() { vec2(d.x * 0.45, 0.0) } else { vec2(0.0, d.y * 0.45) };
    egui::epaint::CubicBezierShape::from_points_stroke([a, a + bend, b - bend, b], false, Color32::TRANSPARENT, stroke)
        .into()
}

impl App {
    pub(super) fn map_view(&mut self, ui: &mut Ui) {
        // Drawing needs the names, which belong to the rest of the window.
        let mut map = std::mem::take(&mut self.map);
        let read = self.draw_map(ui, &mut map);
        self.map = map;
        if let Some(f) = read {
            self.open_file(ui.ctx(), &f);
        }
    }

    /// Returns the file the person wants to read.
    fn draw_map(&mut self, ui: &mut Ui, map: &mut Map) -> Option<String> {
        let (p, dark) = (theme::colors(ui), ui.visuals().dark_mode);
        let view = ui.available_rect_before_wrap();
        if !map.built {
            map.build(&self.guide.groups.clone(), self.guide.uses.clone().as_deref());
        }
        let sea = ui.interact(view, Id::unique("map"), Sense::click_and_drag());
        if map.zoom == 0.0 || (map.untouched && map.goal.is_none() && map.dive.is_none()) || map.seen != view.size() {
            let resized = map.seen != view.size() && !map.untouched && map.zoom > 0.0;
            if !resized {
                (map.centre, map.zoom) = map.fit(map.whole(), view.size(), 1.15);
                map.untouched = true;
            }
            map.seen = view.size();
        }
        map.leave();
        self.move_map(ui, map, &sea, view);

        let (centre, zoom) = (map.centre, map.zoom);
        let to = |q: Pos2| view.center() + (q - centre) * zoom;
        let area = |r: Rect| Rect::from_min_max(to(r.min), to(r.max));
        let painter = ui.painter_at(view);
        let glow = Glow { on: self.settings.prefs().quality, dark, time: ui.input(|i| i.time) };
        // Everything floats around its place. A card floats with its island.
        let far = if zoom < FAR { 6.0 } else { 3.5 };
        let isles: Vec<Rect> =
            map.islands.iter().enumerate().map(|(i, x)| area(x.rect).translate(glow.drift(i, far))).collect();
        let spots: Vec<Rect> = (map.cards.iter().enumerate())
            .map(|(i, c)| area(c.rect).translate(glow.drift(c.island, far) + glow.drift(i + 100, 1.6)))
            .collect();
        if glow.on {
            // Someone who looks at another window needs fewer pictures.
            let wait = if ui.input(|i| i.focused) { 16 } else { 40 };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(wait));
            glow.stars(&painter, view, centre, zoom, p.accent);
            for (i, r) in isles.iter().enumerate() {
                let strong = if dark { 0.13 } else { 0.10 } + 0.05 * glow.breath(i, 0.7);
                glow.cloud(&painter, r.expand2(r.size() * 0.45), colour(i, dark), strong);
            }
        }
        let mut next: Option<Option<Pick>> = sea.clicked().then_some(None);
        let mut read = None;

        // What is chosen, or under the pointer, stands out.
        let chosen = map.picked.clone();
        let mut hot = match &chosen {
            Some(Pick::File(f)) => map.cards.iter().position(|c| c.file == *f),
            _ => None,
        };
        let readable = zoom >= READABLE;

        for (&(a, b), &n) in &map.ties {
            let on = matches!(chosen, Some(Pick::Topic(t)) if t == a || t == b);
            let main = map.main_ties.contains(&(a, b));
            if glow.on {
                let other = matches!(chosen, Some(Pick::Topic(_))) && !on;
                let strong = match (on, main) {
                    (true, _) => 1.0,
                    (_, true) => 0.7,
                    _ => 0.16,
                } * if other || readable { 0.35 } else { 1.0 };
                let (a, b) = if map.ways.get(&(a, b)).is_some_and(|w| *w < 0) { (b, a) } else { (a, b) };
                let wide = (1.0 + (1.0 + n as f32).ln() * 0.55).min(4.0);
                let colours = (colour(a, dark), colour(b, dark));
                let (from, to) = (isles[a].center(), isles[b].center());
                glow.beam(&painter, &Beam { from, to, colours, wide, strong, seed: a * 64 + b });
                continue;
            }
            // All lines at once would be a tangle. The strongest of each topic are always there.
            if !on && !main {
                continue;
            }
            let wide = (1.0 + (1.0 + n as f32).ln() * 1.1).min(7.0);
            let ink = if on { p.accent } else { mix(p.back, p.muted, if readable { 0.25 } else { 0.55 }) };
            let ends = (to(map.islands[a].rect.center()), to(map.islands[b].rect.center()));
            painter.add(curve(ends.0, ends.1, Stroke::new(wide, ink)));
        }

        for (i, island) in map.islands.iter().enumerate() {
            let r = isles[i];
            if !r.intersects(view) {
                continue;
            }
            let own = colour(i, dark);
            let response = ui.interact(r.intersect(view), Id::unique(("island", i)), Sense::click());
            theme::button_like(&response, &island.name);
            let on = chosen == Some(Pick::Topic(i));
            let edge = if on || response.hovered() || response.has_focus() { 2.5 } else { 1.2 };
            let round = (14.0 * zoom).clamp(if glow.on { 9.0 } else { 4.0 }, 18.0);
            if glow.on {
                let near = ui.ctx().animate_bool(response.id, on || response.hovered());
                let strong = 0.22 + 0.10 * glow.breath(i, 0.9) + 0.3 * near;
                let light = own.gamma_multiply(strong);
                painter.add(egui::Shadow { offset: [0, 0], blur: 26, spread: 1, color: light }.as_shape(r, round));
            }
            glow.block(&painter, r, round, mix(p.back, own, 0.10), Stroke::new(edge, mix(p.back, own, 0.75)));
            if response.clicked() {
                next = Some(Some(Pick::Topic(i)));
                if !on {
                    self.trail.push(Step::Map(map.spot()));
                }
                map.goal = Some(map.beside_card(island.rect, view.size()));
                map.untouched = false;
            }
            if !island.say.is_empty() {
                response.on_hover_text(&island.say);
            }
        }

        // Files that are on the screen can be pressed.
        let mut near = vec![];
        for (i, c) in map.cards.iter().enumerate() {
            let r = spots[i];
            if !r.intersects(view) {
                continue;
            }
            if zoom < FAR {
                // From far away the files are small lights. The more connected, the larger.
                if glow.on {
                    let size = 1.6 + (1.0 + map.counts[i] as f32).ln() * 1.1;
                    let strong = 0.16 + 0.22 * glow.breath(i, 1.1);
                    glow.orb(&painter, r.center(), size * 2.0, colour(c.island, dark), strong);
                }
                continue;
            }
            near.push((i, r));
            if !readable {
                continue;
            }
            let response = ui.interact(r.intersect(view), Id::unique(("card", &c.file)), Sense::click());
            theme::button_like(&response, &format!("{} ({})", self.name_of(&c.file), c.file));
            if response.hovered() || response.has_focus() {
                hot = Some(i);
            }
            if response.double_clicked() {
                read = Some(c.file.clone());
            } else if response.clicked() {
                next = Some(Some(Pick::File(c.file.clone())));
            }
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }

        let few = map.cards.len() <= 120 && zoom >= FAR;
        let mut drawn = 0;
        for &(a, b) in &map.lines {
            let (from, to_) = (spots[a], spots[b]);
            // In a large project, lines that lead off the screen are only shown for what is chosen.
            let seen = from.intersects(view) && to_.intersects(view) || few;
            if !seen || !(few || readable) || drawn > 1500 || hot.is_some_and(|h| h == a || h == b) {
                continue;
            }
            drawn += 1;
            if glow.on && drawn <= 260 {
                let colours = (colour(map.cards[a].island, dark), colour(map.cards[b].island, dark));
                let strong = if hot.is_some() { 0.14 } else { 0.42 };
                let (from, to) = (from.center(), to_.center());
                glow.beam(&painter, &Beam { from, to, colours, wide: 1.2, strong, seed: drawn });
                continue;
            }
            let ink = mix(p.back, p.muted, if hot.is_some() { 0.2 } else { 0.5 });
            painter.add(curve(from.center(), to_.center(), Stroke::new(1.0, ink)));
        }
        if let Some(h) = hot {
            for &(a, b) in map.lines.iter().filter(|(a, b)| h == *a || h == *b) {
                let ends = (spots[a].center(), spots[b].center());
                if glow.on {
                    let (from, to) = ends;
                    let colours = (p.accent, mix(p.accent, Color32::WHITE, if dark { 0.35 } else { 0.0 }));
                    glow.beam(&painter, &Beam { from, to, colours, wide: 2.4, strong: 1.0, seed: a * 7 + b });
                    continue;
                }
                painter.add(curve(ends.0, ends.1, Stroke::new(2.2, p.accent)));
            }
        }

        let beside: BTreeSet<usize> = hot
            .into_iter()
            .flat_map(|h| map.lines.iter().filter_map(move |&(a, b)| (a == h).then_some(b).or((b == h).then_some(a))))
            .collect();
        for (i, r) in near {
            let c = &map.cards[i];
            let own = colour(c.island, dark);
            let round = (8.0 * zoom).clamp(1.5, 10.0);
            if !readable {
                let fill = if hot == Some(i) { p.accent } else { mix(p.back, own, 0.55) };
                glow.block(&painter, r, round, fill, Stroke::NONE);
                continue;
            }
            let on = hot == Some(i) || beside.contains(&i);
            if glow.on {
                let light = if on { p.accent.gamma_multiply(0.55) } else { own.gamma_multiply(0.22) };
                let blur = (14.0 * zoom).clamp(6.0, 30.0) as u8;
                painter.add(egui::Shadow { offset: [0, 0], blur, spread: 0, color: light }.as_shape(r, round));
            }
            let edge = if on { Stroke::new(2.0, p.accent) } else { Stroke::new(1.0, mix(p.back, own, 0.6)) };
            glow.block(&painter, r, round, if hot == Some(i) { p.picked } else { p.page }, edge);
            let ink = if Lang::from_path(c.file.as_ref()).is_some() { p.ink } else { p.muted };
            if glow.on {
                // The topic's colour at the side, and a light for each connection.
                let bar = Rect::from_center_size(
                    pos2(r.left() + 3.6 * zoom, r.center().y),
                    vec2(2.4 * zoom, r.height() - 16.0 * zoom),
                );
                glow.block(&painter, bar, 1.2 * zoom, mix(p.page, own, 0.85), Stroke::NONE);
                for k in 0..map.counts[i].min(8) {
                    let at = r.right_bottom() - vec2((9.0 + 7.0 * k as f32) * zoom, 9.0 * zoom);
                    glow.orb(&painter, at, 3.6 * zoom, own, 0.45 + 0.5 * glow.breath(i * 3 + k, 1.6));
                }
            }
            if zoom > CLOSEST * 1.2 {
                continue;
            }
            let name = self.name_of(&c.file);
            let real = c.file.rsplit('/').next().unwrap_or(&c.file);
            let wide = r.width() - 20.0 * zoom;
            let left = r.left() + 10.0 * zoom;
            if self.plain() {
                glow.line(&painter, pos2(left, r.top() + 14.5 * zoom), &name, 13.5 * zoom, ink, wide);
                glow.line(&painter, pos2(left, r.top() + 32.5 * zoom), real, 11.0 * zoom, p.muted, wide);
            } else {
                glow.line(&painter, pos2(left, r.center().y), &name, 13.5 * zoom, ink, wide);
            }
        }

        for (i, island) in map.islands.iter().enumerate() {
            let r = isles[i];
            if !r.expand(40.0).intersects(view) {
                continue;
            }
            if zoom < FAR {
                let own = colour(i, dark);
                let inks = [mix(p.ink, own, 0.35), p.muted, mix(p.back, own, 0.10)];
                self.far_topic(&glow, &painter, island, r, inks);
                continue;
            }
            let size = quarter((21.0 * zoom).clamp(13.5, 24.0));
            let text = format!("{}  {}", island.name, island.count);
            let galley = painter.layout_no_wrap(text, theme::strong(size), mix(p.ink, colour(i, dark), 0.35));
            // Seen from far away, a title is taller than its place and moves above the island.
            let fits = HEAD * zoom > galley.size().y && r.width() > galley.size().x;
            let at = if fits {
                r.min + vec2(EDGE * zoom, (HEAD + EDGE * 0.6) * zoom / 2.0 - galley.size().y / 2.0)
            } else {
                pos2(r.center().x - galley.size().x / 2.0, r.top() - galley.size().y - 3.0)
            };
            if !fits {
                let back = Rect::from_min_size(at, galley.size()).expand2(vec2(5.0, 1.0));
                painter.rect_filled(back, 4.0, p.back.gamma_multiply(0.85));
            }
            glow.words(&painter, at, galley);
            if island.more > 0 && readable && zoom <= CLOSEST * 1.2 {
                let last = map.cards.iter().rev().find(|c| c.island == i).map(|c| c.rect);
                let spot = last.map(|l| {
                    let right = l.translate(vec2(CARD.x + GAP, 0.0));
                    let down = Rect::from_min_size(pos2(island.rect.left() + EDGE, l.bottom() + GAP), CARD);
                    if right.right() < island.rect.right() { right } else { down }
                });
                if let Some(s) = spot {
                    let text = self.fill("ui_map_more", &[("count", &island.more.to_string())]);
                    let font = FontId::proportional(quarter(13.0 * zoom));
                    painter.text(area(s).center(), Align2::CENTER_CENTER, text, font, p.muted);
                }
            }
        }

        if let Some(d) = &map.dive {
            // The card becomes the page, or the page becomes the card.
            let page = d.page();
            let card = area(d.card);
            let edge = |a: f32, b: f32| a + (b - a) * page;
            let r = Rect::from_min_max(
                pos2(edge(card.left(), view.left()), edge(card.top(), view.top())),
                pos2(edge(card.right(), view.right()), edge(card.bottom(), view.bottom())),
            );
            let round = (8.0 * zoom).clamp(1.5, 14.0) * (1.0 - page);
            let stroke = Stroke::new(2.0, p.accent.gamma_multiply(1.0 - page));
            if glow.on {
                let light = p.accent.gamma_multiply(0.7 * (1.0 - page));
                painter.add(egui::Shadow { offset: [0, 0], blur: 40, spread: 0, color: light }.as_shape(r, round));
            }
            glow.block(&painter, r, round, mix(p.picked, p.back, page), stroke);
            let size = (13.5 * zoom).clamp(8.0, 26.0);
            let ink = p.ink.gamma_multiply(1.0 - page);
            let name = self.name_of(&d.file);
            glow.line(&painter, pos2(r.left() + size * 0.75, r.center().y), &name, size, ink, r.width() - size * 1.5);
            return None;
        }

        self.map_buttons(ui, map, view);
        if let Some(n) = next {
            map.picked = n;
        }
        if let Some(go) = self.map_card(ui, map, view) {
            match go {
                Go::Read(f) => read = Some(f),
                Go::To(f) => {
                    self.trail.push(Step::Map(map.spot()));
                    if let Some(c) = map.card_of(&f) {
                        map.goal = Some((c.rect.center(), map.zoom.max(0.9)));
                        map.untouched = false;
                    }
                    map.picked = Some(Pick::File(f));
                }
                Go::Topic(i) => {
                    self.trail.push(Step::Map(map.spot()));
                    map.goal = Some(map.beside_card(map.islands[i].rect, view.size()));
                    map.untouched = false;
                    map.picked = Some(Pick::Topic(i));
                }
                Go::Close => map.picked = None,
            }
        }
        if let Some(f) = read {
            map.picked = Some(Pick::File(f.clone()));
            return Some(f);
        }
        None
    }

    /// A topic seen from far away: its name, what it does and how many files it has.
    fn far_topic(&self, glow: &Glow, painter: &egui::Painter, island: &Island, r: Rect, inks: [Color32; 3]) {
        let [ink, muted, under] = inks;
        let inside = r.shrink(8.0);
        let centred = |text: &str, font: FontId, ink: Color32, rows: usize| {
            let mut job = egui::text::LayoutJob::simple(text.into(), font, ink, inside.width().max(90.0));
            job.halign = egui::Align::Center;
            job.wrap.max_rows = rows;
            painter.layout_job(job)
        };
        let name = centred(&island.name, theme::strong(15.0), ink, 2);
        let count = self.fill("ui_map_count", &[("count", &island.count.to_string())]);
        let count = centred(&count, FontId::proportional(12.0), muted, 1);
        let say = centred(&island.say, FontId::proportional(12.0), muted, 4);
        let mut parts = vec![name, count];
        let tall = |p: &[std::sync::Arc<egui::Galley>]| p.iter().map(|g| g.size().y + 3.0).sum::<f32>();
        if !island.say.is_empty() && self.plain() && tall(&parts) + say.size().y < inside.height() {
            parts.insert(1, say);
        }
        let mut y = r.center().y - tall(&parts) / 2.0;
        if glow.on {
            // The lights of the files stay clear of the words.
            let wide = parts.iter().map(|g| g.size().x).fold(0.0, f32::max);
            let spot = Rect::from_center_size(r.center(), vec2(wide, tall(&parts))).intersect(inside);
            painter.add(egui::Shadow { offset: [0, 0], blur: 14, spread: 5, color: under }.as_shape(spot, 8));
        }
        for g in parts {
            let high = g.size().y;
            glow.words(painter, pos2(r.center().x, y), g);
            y += high + 3.0;
        }
    }

    fn move_map(&self, ui: &Ui, map: &mut Map, sea: &egui::Response, view: Rect) {
        if map.is_entering() {
            return map.dive(ui);
        }
        let before = (map.centre, map.zoom);
        if sea.dragged() {
            map.centre -= sea.drag_delta() / map.zoom;
            map.goal = None;
            map.untouched = false;
        }
        if sea.contains_pointer() {
            let (wheel, pinch, at) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta(), i.pointer.hover_pos()));
            let by = pinch * (wheel * 0.0035).exp();
            if let Some(at) = at
                && (by - 1.0).abs() > 1e-4
            {
                // What is under the pointer stays under it.
                let from = at - view.center();
                let zoom = (map.zoom * by).clamp(0.03, CLOSEST);
                map.centre += from / map.zoom - from / zoom;
                map.zoom = zoom;
                map.goal = None;
                map.untouched = false;
            }
        }
        if (map.centre, map.zoom) != before {
            // The person took over.
            map.dive = None;
        }
        map.dive(ui);
        if let Some((centre, zoom)) = map.goal {
            let t = 1.0 - (-ui.input(|i| i.stable_dt).min(0.05) * PACE).exp();
            map.centre += (centre - map.centre) * t;
            map.zoom *= (zoom / map.zoom).powf(t);
            if (centre - map.centre).length() * map.zoom < 0.5 && (zoom / map.zoom - 1.0).abs() < 0.002 {
                (map.centre, map.zoom, map.goal) = (centre, zoom, None);
            }
            ui.ctx().request_repaint();
        }
    }

    fn map_buttons(&mut self, ui: &mut Ui, map: &mut Map, view: Rect) {
        let corner = egui::Area::new(Id::unique("map-buttons"))
            .fixed_pos(view.right_bottom() - vec2(14.0, 14.0))
            .pivot(Align2::RIGHT_BOTTOM)
            .constrain_to(view);
        corner.show(ui.ctx(), |ui| {
            ui.horizontal(|ui| {
                let mut by = 1.0;
                ui.menu_button(self.t("ui_graphics"), |ui| {
                    ui.horizontal(|ui| self.graphics_choice(ui));
                });
                if ui.button("−").on_hover_text(self.t("ui_map_out")).clicked() {
                    by = 1.0 / 1.5;
                }
                if ui.button("+").on_hover_text(self.t("ui_map_in")).clicked() {
                    by = 1.5;
                }
                if by != 1.0 {
                    map.goal = Some((map.centre, (map.zoom * by).clamp(0.03, CLOSEST)));
                    map.untouched = false;
                }
                if ui.button(self.t("ui_map_all")).clicked() {
                    map.goal = Some(map.fit(map.whole(), view.size(), 1.15));
                    map.untouched = true;
                    map.picked = None;
                    self.trail.clear();
                }
            });
        });
        let note = if self.guide.sorting {
            Some("ui_map_sorting")
        } else if self.guide.tracing {
            Some("ui_map_tracing")
        } else {
            None
        };
        let top = egui::Area::new(Id::unique("map-note"))
            .fixed_pos(view.min + vec2(14.0, 10.0))
            .default_width(view.width() - 28.0)
            .interactable(false);
        top.show(ui.ctx(), |ui| {
            let back = theme::colors(ui).back.gamma_multiply(0.85);
            egui::Frame::new().fill(back).corner_radius(6).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if note.is_some() {
                        ui.spinner();
                    }
                    let muted = theme::colors(ui).muted;
                    let text = RichText::new(self.t(note.unwrap_or("ui_map_hint"))).color(muted);
                    ui.add(egui::Label::new(text).extend());
                })
            });
            if let Some(why) = &self.guide.no_links {
                theme::muted(ui, self.fill("ui_map_no_lines", &[("why", why)]));
            }
        });
    }

    /// What is chosen, in words, and where to go from there.
    fn map_card(&mut self, ui: &mut Ui, map: &Map, view: Rect) -> Option<Go> {
        const MOST: usize = 6;
        let picked = map.picked.clone()?;
        let mut go = None;
        let place = egui::Area::new(Id::unique("map-card"))
            .fixed_pos(view.left_bottom() + vec2(14.0, -14.0))
            .pivot(Align2::LEFT_BOTTOM)
            .constrain_to(view);
        place.show(ui.ctx(), |ui| {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(310.0);
                let muted = theme::colors(ui).muted;
                match &picked {
                    Pick::Topic(i) => {
                        let Some(island) = map.islands.get(*i) else { return };
                        theme::title(ui, &island.name, 17.0);
                        if !island.say.is_empty() {
                            ui.add(egui::Label::new(&island.say).wrap());
                        }
                        theme::muted(ui, self.fill("ui_map_count", &[("count", &island.count.to_string())]));
                        let mut beside: Vec<(usize, usize)> = map
                            .ties
                            .iter()
                            .filter_map(|(&(a, b), &n)| (a == *i).then_some((n, b)).or((b == *i).then_some((n, a))))
                            .collect();
                        beside.sort_by_key(|(n, t)| (std::cmp::Reverse(*n), *t));
                        if !beside.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(self.t("ui_map_connected")).small().color(muted));
                            ui.horizontal_wrapped(|ui| {
                                for (_, t) in beside.into_iter().take(MOST) {
                                    if theme::quiet(ui, &map.islands[t].name).clicked() {
                                        go = Some(Go::Topic(t));
                                    }
                                }
                            });
                        }
                    }
                    Pick::File(f) => {
                        let name = self.name_of(f);
                        theme::title(ui, name, 16.0);
                        ui.add(egui::Label::new(RichText::new(f).small().color(muted)).wrap().selectable(true));
                        let none = BTreeSet::new();
                        let uses = self.guide.uses.clone();
                        let to: Vec<String> =
                            uses.as_ref().and_then(|u| u.get(f)).unwrap_or(&none).iter().cloned().collect();
                        let from = map.used_by.get(f).cloned().unwrap_or_default();
                        for (label, list) in [("ui_map_uses", to), ("ui_map_used", from)] {
                            if list.is_empty() {
                                continue;
                            }
                            ui.add_space(4.0);
                            ui.label(RichText::new(self.t(label)).small().color(muted));
                            for other in list.iter().take(MOST) {
                                let name = self.name_of(other);
                                if theme::quiet(ui, name).on_hover_text(other).clicked() {
                                    go = Some(Go::To(other.clone()));
                                }
                            }
                            if list.len() > MOST {
                                let more = (list.len() - MOST).to_string();
                                theme::muted(ui, self.fill("ui_map_more", &[("count", &more)]));
                            }
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if theme::primary(ui, self.t("ui_map_read")).clicked() {
                                go = Some(Go::Read(f.clone()));
                            }
                            if ui.button(self.t("ui_close")).clicked() {
                                go = Some(Go::Close);
                            }
                        });
                    }
                }
            });
        });
        go
    }
}

enum Go {
    Read(String),
    To(String),
    Topic(usize),
    Close,
}

/// Letters are drawn once per size, so sizes go in small steps.
pub fn quarter(size: f32) -> f32 {
    (size * 2.0).round() / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dive_goes_from_the_map_to_the_page() {
        let card = Rect::from_center_size(pos2(900.0, -400.0), CARD);
        let (from, to) = ((pos2(0.0, 0.0), 0.1), (card.center(), 5.6));
        let mut d = Dive { file: String::new(), card, from, to, after: from, left: 1.0, inward: true };
        let close = |a: (Pos2, f32), b: (Pos2, f32)| (a.0 - b.0).length() < 0.1 && (a.1 - b.1).abs() < 0.001;
        assert!(close(d.now(), from) && d.page() == 0.0);
        // The card comes nearer to the middle all the time.
        let mut far = f32::INFINITY;
        while d.left > REST {
            let (centre, zoom) = d.now();
            let now = (card.center() - centre).length() * zoom;
            assert!(now <= far + 0.01, "{now} after {far}");
            far = now;
            d.left *= 0.8;
        }
        assert!(d.page() > 0.99);
        d.left = 0.0;
        assert!(close(d.now(), to));
    }

    #[test]
    fn islands_never_cover_each_other() {
        let groups: Vec<Group> = (0..13)
            .map(|i| Group {
                name: format!("t{i}"),
                say: String::new(),
                files: (0..(i * i * 11 + 1)).map(|f| format!("{i}/{f}.ts")).collect(),
            })
            .collect();
        let uses: Uses = (1..13).map(|i| (format!("{i}/0.ts"), ["0/0.ts".to_string()].into())).collect();
        let mut map = Map::default();
        map.build(&groups, Some(&uses));
        for (i, a) in map.islands.iter().enumerate() {
            assert!(map.islands[i + 1..].iter().all(|b| !a.rect.expand(SEA / 3.0).intersects(b.rect)), "{}", a.name);
            assert!(map.cards.iter().filter(|c| c.island == i).all(|c| a.rect.contains_rect(c.rect)));
        }
        assert_eq!(map.ties.len(), 12);
        assert_eq!(map.used_by["0/0.ts"].len(), 12);
        assert_eq!(map.islands[12].more + MOST_CARDS - 1, map.islands[12].count);
        let whole = map.whole();
        assert!(whole.width() > whole.height() * 0.8, "{whole:?}");
    }
}
