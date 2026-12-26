//! The map: every topic of the project as an island of files, with lines between what is
//! connected. It can be moved, zoomed and pressed.

use super::{App, theme};
use crate::lang::Lang;
use crate::links::Uses;
use crate::names::Group;
use eframe::egui::{
    self, Align2, Color32, FontId, Id, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    used_by: HashMap<String, Vec<String>>,
    centre: Pos2,
    zoom: f32,
    goal: Option<(Pos2, f32)>,
    /// The person has not moved the map, so it may be fitted again.
    untouched: bool,
    seen: Vec2,
    picked: Option<Pick>,
}

impl Map {
    pub fn changed(&mut self) {
        self.built = false;
    }

    fn build(&mut self, groups: &[Group], uses: Option<&Uses>) {
        let old: Vec<String> = self.islands.iter().map(|i| i.name.clone()).collect();
        *self = Map {
            built: true,
            centre: self.centre,
            zoom: self.zoom,
            seen: self.seen,
            untouched: self.untouched,
            picked: self.picked.take(),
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
        let new = self.islands.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        if new != old {
            self.picked = self.picked.take().filter(|p| matches!(p, Pick::File(_)));
            self.untouched = true;
        }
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
        self.draw_map(ui, &mut map);
        self.map = map;
    }

    fn draw_map(&mut self, ui: &mut Ui, map: &mut Map) {
        let (p, dark) = (theme::colors(ui), ui.visuals().dark_mode);
        let view = ui.available_rect_before_wrap();
        if !map.built {
            map.build(&self.guide.groups.clone(), self.guide.uses.clone().as_deref());
        }
        let sea = ui.interact(view, Id::unique("map"), Sense::click_and_drag());
        if map.zoom == 0.0 || (map.untouched && map.goal.is_none()) || map.seen != view.size() {
            let resized = map.seen != view.size() && !map.untouched && map.zoom > 0.0;
            if !resized {
                (map.centre, map.zoom) = map.fit(map.whole(), view.size(), 1.15);
                map.untouched = true;
            }
            map.seen = view.size();
        }
        self.move_map(ui, map, &sea, view);

        let (centre, zoom) = (map.centre, map.zoom);
        let to = |q: Pos2| view.center() + (q - centre) * zoom;
        let area = |r: Rect| Rect::from_min_max(to(r.min), to(r.max));
        let painter = ui.painter_at(view);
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
            // All lines at once would be a tangle. The strongest of each topic are always there.
            if !on && !map.main_ties.contains(&(a, b)) {
                continue;
            }
            let wide = (1.0 + (1.0 + n as f32).ln() * 1.1).min(7.0);
            let ink = if on { p.accent } else { mix(p.back, p.muted, if readable { 0.25 } else { 0.55 }) };
            let ends = (to(map.islands[a].rect.center()), to(map.islands[b].rect.center()));
            painter.add(curve(ends.0, ends.1, Stroke::new(wide, ink)));
        }

        for (i, island) in map.islands.iter().enumerate() {
            let r = area(island.rect);
            if !r.intersects(view) {
                continue;
            }
            let own = colour(i, dark);
            let response = ui.interact(r.intersect(view), Id::unique(("island", i)), Sense::click());
            theme::button_like(&response, &island.name);
            let on = chosen == Some(Pick::Topic(i));
            let edge = if on || response.hovered() || response.has_focus() { 2.5 } else { 1.2 };
            let round = (14.0 * zoom).clamp(4.0, 18.0);
            painter.rect(
                r,
                round,
                mix(p.back, own, 0.10),
                Stroke::new(edge, mix(p.back, own, 0.75)),
                StrokeKind::Inside,
            );
            if response.clicked() {
                next = Some(Some(Pick::Topic(i)));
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
            let r = area(c.rect);
            if !r.intersects(view) || zoom < FAR {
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
            let (from, to_) = (area(map.cards[a].rect), area(map.cards[b].rect));
            // In a large project, lines that lead off the screen are only shown for what is chosen.
            let seen = from.intersects(view) && to_.intersects(view) || few;
            if !seen || !(few || readable) || drawn > 1500 || hot.is_some_and(|h| h == a || h == b) {
                continue;
            }
            drawn += 1;
            let ink = mix(p.back, p.muted, if hot.is_some() { 0.2 } else { 0.5 });
            painter.add(curve(from.center(), to_.center(), Stroke::new(1.0, ink)));
        }
        if let Some(h) = hot {
            for &(a, b) in map.lines.iter().filter(|(a, b)| h == *a || h == *b) {
                let ends = (area(map.cards[a].rect).center(), area(map.cards[b].rect).center());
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
                painter.rect_filled(r, round, fill);
                continue;
            }
            let on = hot == Some(i) || beside.contains(&i);
            let edge = if on { Stroke::new(2.0, p.accent) } else { Stroke::new(1.0, mix(p.back, own, 0.6)) };
            painter.rect(r, round, if hot == Some(i) { p.picked } else { p.page }, edge, StrokeKind::Inside);
            let ink = if Lang::from_path(c.file.as_ref()).is_some() { p.ink } else { p.muted };
            let name = self.name_of(&c.file);
            let real = c.file.rsplit('/').next().unwrap_or(&c.file);
            let wide = r.width() - 20.0 * zoom;
            let left = r.left() + 10.0 * zoom;
            if self.plain() {
                line(ui, &painter, pos2(left, r.top() + 14.5 * zoom), &name, 13.5 * zoom, ink, wide);
                line(ui, &painter, pos2(left, r.top() + 32.5 * zoom), real, 11.0 * zoom, p.muted, wide);
            } else {
                line(ui, &painter, pos2(left, r.center().y), &name, 13.5 * zoom, ink, wide);
            }
        }

        for (i, island) in map.islands.iter().enumerate() {
            let r = area(island.rect);
            if !r.expand(40.0).intersects(view) {
                continue;
            }
            if zoom < FAR {
                self.far_topic(&painter, island, r, mix(p.ink, colour(i, dark), 0.35), p.muted);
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
            painter.galley(at, galley, p.ink);
            if island.more > 0 && readable {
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

        self.map_buttons(ui, map, view);
        if let Some(n) = next {
            map.picked = n;
        }
        if let Some(go) = self.map_card(ui, map, view) {
            match go {
                Go::Read(f) => read = Some(f),
                Go::To(f) => {
                    if let Some(c) = map.card_of(&f) {
                        map.goal = Some((c.rect.center(), map.zoom.max(0.9)));
                        map.untouched = false;
                    }
                    map.picked = Some(Pick::File(f));
                }
                Go::Topic(i) => {
                    map.goal = Some(map.beside_card(map.islands[i].rect, view.size()));
                    map.untouched = false;
                    map.picked = Some(Pick::Topic(i));
                }
                Go::Close => map.picked = None,
            }
        }
        if let Some(f) = read {
            map.picked = Some(Pick::File(f.clone()));
            self.open_file(ui.ctx(), &f);
        }
    }

    /// A topic seen from far away: its name, what it does and how many files it has.
    fn far_topic(&self, painter: &egui::Painter, island: &Island, r: Rect, ink: Color32, muted: Color32) {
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
        for g in parts {
            let high = g.size().y;
            painter.galley(pos2(r.center().x, y), g, ink);
            y += high + 3.0;
        }
    }

    fn move_map(&self, ui: &Ui, map: &mut Map, sea: &egui::Response, view: Rect) {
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
        if let Some((centre, zoom)) = map.goal {
            let t = 1.0 - (-ui.input(|i| i.stable_dt).min(0.05) * 11.0).exp();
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
                    map.picked = None;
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
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    theme::muted(ui, self.t(note.unwrap_or("ui_map_hint")));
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
fn quarter(size: f32) -> f32 {
    (size * 2.0).round() / 2.0
}

fn line(ui: &Ui, painter: &egui::Painter, left: Pos2, text: &str, size: f32, ink: Color32, wide: f32) {
    let font = FontId::proportional(quarter(size));
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    painter.galley(left - vec2(0.0, galley.size().y / 2.0), galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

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
