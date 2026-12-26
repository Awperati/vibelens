//! What makes the map look alive with "Quality" graphics: light, and small movements.

use super::map::quarter;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    Color32, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, epaint::RectShape, vec2,
};
use std::f32::consts::TAU;
use std::sync::Arc;

/// Points along a line.
const FINE: usize = 26;

#[derive(Clone, Copy)]
pub struct Glow {
    pub on: bool,
    pub dark: bool,
    /// Seconds.
    pub time: f64,
}

/// A curved line of light. The light runs from `from` to `to`.
pub struct Beam {
    pub from: Pos2,
    pub to: Pos2,
    pub colours: (Color32, Color32),
    pub wide: f32,
    pub strong: f32,
    /// Makes lines that belong together move apart.
    pub seed: usize,
}

impl Glow {
    /// Something that floats around its place, each thing in its own way.
    pub fn drift(&self, seed: usize, far: f32) -> Vec2 {
        if !self.on {
            return Vec2::ZERO;
        }
        let s = seed as f64 * 2.399;
        let x = (self.time * (0.5 + 0.13 * s.sin()) + s).sin();
        let y = (self.time * (0.42 + 0.11 * (s * 1.7).cos()) + s * 1.9).cos();
        vec2(x as f32, y as f32) * far
    }

    pub fn block(&self, painter: &Painter, r: Rect, round: f32, fill: Color32, edge: Stroke) {
        // Something that floats must not jump from pixel to pixel.
        painter.add(RectShape::new(r, round, fill, edge, StrokeKind::Inside).with_round_to_pixels(!self.on));
    }

    /// Writes one line, starting at the middle of its left side.
    pub fn line(&self, painter: &Painter, left: Pos2, text: &str, size: f32, ink: Color32, wide: f32) {
        let mut job = LayoutJob::simple_singleline(text.into(), FontId::proportional(quarter(size)), ink);
        job.wrap = TextWrapping::truncate_at_width(wide);
        let galley = painter.layout_job(job);
        self.words(painter, left - vec2(0.0, galley.size().y / 2.0), galley);
    }

    /// Text is always put on whole pixels. Floating text is drawn as a picture of itself instead.
    pub fn words(&self, painter: &Painter, at: Pos2, galley: Arc<Galley>) {
        if !self.on {
            painter.galley(at, galley, Color32::WHITE);
            return;
        }
        let [w, h] = painter.fonts_mut(|f| f.font_image_resolution());
        let part = vec2(1.0 / w as f32, 1.0 / h as f32);
        let mut mesh = Mesh::default();
        for row in &galley.rows {
            let first = mesh.vertices.len() as u32;
            let own = &row.visuals.mesh;
            mesh.indices.extend(own.indices.iter().map(|i| i + first));
            mesh.vertices.extend(own.vertices.iter().map(|v| {
                let mut v = *v;
                v.pos += at.to_vec2() + row.pos.to_vec2();
                v.uv = (v.uv.to_vec2() * part).to_pos2();
                v
            }));
        }
        painter.add(Shape::mesh(mesh));
    }

    /// Goes up and down between 0 and 1.
    pub fn breath(&self, seed: usize, speed: f64) -> f32 {
        (0.5 + 0.5 * (self.time * speed + seed as f64 * 1.7).sin()) as f32
    }

    /// On a dark background light is added. On a light one it is mixed in.
    fn light(&self, c: Color32, strong: f32) -> Color32 {
        let c = c.gamma_multiply(strong.clamp(0.0, 1.0));
        if self.dark { c.additive() } else { c }
    }

    /// A round, soft light.
    pub fn orb(&self, painter: &Painter, at: Pos2, reach: f32, colour: Color32, strong: f32) {
        self.cloud(painter, Rect::from_center_size(at, Vec2::splat(2.0 * reach)), colour, strong);
    }

    pub fn cloud(&self, painter: &Painter, area: Rect, colour: Color32, strong: f32) {
        if !painter.clip_rect().intersects(area) {
            return;
        }
        let around = if area.width() < 30.0 { 10 } else { 40 };
        let mut mesh = Mesh::default();
        mesh.colored_vertex(area.center(), self.light(colour, strong));
        for (reach, part) in [(0.4, 0.55), (0.7, 0.17), (1.0, 0.0)] {
            for k in 0..around {
                let d = Vec2::angled(k as f32 / around as f32 * TAU) * area.size() * 0.5 * reach;
                mesh.colored_vertex(area.center() + d, self.light(colour, strong * part));
            }
        }
        let n = around as u32;
        for k in 0..n {
            let next = (k + 1) % n;
            mesh.add_triangle(0, 1 + k, 1 + next);
            for ring in 0..2 {
                let (a, b) = (1 + ring * n, 1 + (ring + 1) * n);
                mesh.add_triangle(a + k, b + k, b + next);
                mesh.add_triangle(a + k, b + next, a + next);
            }
        }
        painter.add(Shape::mesh(mesh));
    }

    pub fn beam(&self, painter: &Painter, b: &Beam) {
        let d = b.to - b.from;
        let bend = if d.x.abs() > d.y.abs() { vec2(d.x * 0.45, 0.0) } else { vec2(0.0, d.y * 0.45) };
        let sway = (d.length() * 0.05).min(26.0);
        let (one, two) = (b.from + bend + self.drift(b.seed + 11, sway), b.to - bend + self.drift(b.seed + 47, sway));
        let spread = Rect::from_points(&[b.from, one, two, b.to]).expand(30.0);
        if !painter.clip_rect().intersects(spread) {
            return;
        }
        let at = |u: f32| {
            let v = 1.0 - u;
            (b.from.to_vec2() * (v * v * v)
                + one.to_vec2() * (3.0 * v * v * u)
                + two.to_vec2() * (3.0 * v * u * u)
                + b.to.to_vec2() * (u * u * u))
                .to_pos2()
        };
        let speed = 0.14 + 0.05 * self.breath(b.seed, 0.0);
        let run = ((self.time * f64::from(speed) + b.seed as f64 * 0.371) % 1.0) as f32;
        let reach = b.wide * 2.5 + 5.0;
        // From the middle outwards: a bright core with soft light around it.
        let across = [(-1.0, 0.0), (-0.42, 0.13), (0.0, 0.0), (0.42, 0.13), (1.0, 0.0)];
        let half = b.wide / 2.0;
        let mut mesh = Mesh::default();
        for k in 0..=FINE {
            let u = k as f32 / FINE as f32;
            let p = at(u);
            let along = (at((u + 0.01).min(1.0)) - at((u - 0.01).max(0.0))).normalized();
            let side = along.rot90();
            let colour = b.colours.0.lerp_to_gamma(b.colours.1, u);
            // A brighter part travels along, so that the direction can be seen.
            let away = (u - run + 0.5).rem_euclid(1.0) - 0.5;
            let wave = (-(away * away) / 0.012).exp();
            let strong = b.strong * (0.55 + 0.6 * wave);
            for (part, glow) in across {
                if part == 0.0 {
                    for (edge, part) in [(-half, 0.75), (0.0, 1.0), (half, 0.75)] {
                        mesh.colored_vertex(p + side * edge, self.light(colour, strong * part));
                    }
                } else {
                    mesh.colored_vertex(p + side * part * reach, self.light(colour, strong * glow));
                }
            }
        }
        const ROW: u32 = 7;
        for k in 0..FINE as u32 {
            for x in 0..ROW - 1 {
                let a = k * ROW + x;
                mesh.add_triangle(a, a + 1, a + ROW);
                mesh.add_triangle(a + 1, a + ROW + 1, a + ROW);
            }
        }
        painter.add(Shape::mesh(mesh));
        // The spark at the front of it fades in and out at the ends.
        let ends = (run.min(1.0 - run) * 8.0).min(1.0);
        let colour = b.colours.0.lerp_to_gamma(b.colours.1, run).lerp_to_gamma(Color32::WHITE, 0.4);
        let colour = if self.dark { colour } else { b.colours.1 };
        self.orb(painter, at(run), 4.0 + b.wide * 1.6, colour, (b.strong * 1.3).min(1.0) * ends);
    }

    /// Far away points of light that move less than the map does.
    pub fn stars(&self, painter: &Painter, view: Rect, centre: Pos2, zoom: f32, colour: Color32) {
        let shift = centre.to_vec2() * zoom * 0.25;
        for i in 0..110_usize {
            let part = |k: f32| ((i as f32 * k).sin() * 43_758.547).rem_euclid(1.0);
            let size = view.size() + Vec2::splat(20.0);
            let at = vec2(
                (part(12.9898) * size.x - shift.x * (0.5 + part(3.1))).rem_euclid(size.x),
                (part(78.233) * size.y - shift.y * (0.5 + part(3.1))).rem_euclid(size.y),
            );
            let strong = 0.12 + 0.4 * part(9.7) * self.breath(i, 0.9);
            self.orb(painter, view.min + at - Vec2::splat(10.0), 1.5 + 2.5 * part(5.3), colour, strong);
        }
    }
}
