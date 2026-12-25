//! Colours, fonts and the small widgets everything is built from.

use crate::lang::Lang;
use crate::reader::Kind;
use crate::words::{Role, Span};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Response, RichText, Stroke,
    TextFormat, Ui, text::LayoutJob,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub back: Color32,
    pub page: Color32,
    pub panel: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub flag: Color32,
    pub picked: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const LIGHT: Palette = Palette {
    back: hex(0xF3F6F5),
    page: hex(0xFFFFFF),
    panel: hex(0xE9EEEC),
    ink: hex(0x18211F),
    muted: hex(0x566461),
    line: hex(0xD3DBD8),
    accent: hex(0x0B6A5F),
    on_accent: hex(0xFFFFFF),
    flag: hex(0xBC3A22),
    picked: hex(0xDDF0EB),
};

const DARK: Palette = Palette {
    back: hex(0x141918),
    page: hex(0x1B2220),
    panel: hex(0x101413),
    ink: hex(0xE7ECEA),
    muted: hex(0x9BABA6),
    line: hex(0x2E3936),
    accent: hex(0x6FD0C0),
    on_accent: hex(0x0C1F1B),
    flag: hex(0xFF8E73),
    picked: hex(0x22403A),
};

pub fn colors(ui: &Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

impl Palette {
    pub fn kind(&self, dark: bool, kind: Kind) -> Color32 {
        let (light, night) = match kind {
            Kind::Event => (0x7A45B5, 0xC5A2F2),
            Kind::Recipe => (0x0B6A5F, 0x6FD0C0),
            Kind::Blueprint | Kind::Setup => (0x4A5B66, 0xA9BBC7),
            Kind::Decision => (0x98590A, 0xEDB55F),
            Kind::Repeat => (0x2463A8, 0x86B8F0),
            Kind::Change | Kind::Memory => (0x3C7430, 0x9CD08C),
            Kind::Do => (0x2F6E86, 0x8CC8DD),
            Kind::Finish | Kind::Note => (0x6A7672, 0x9BABA6),
            Kind::Safety | Kind::Unknown => (0xBC3A22, 0xFF8E73),
        };
        hex(if dark { night } else { light })
    }
}

pub const STRONG: &str = "strong";

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut fonts, "noto", include_bytes!("../../assets/fonts/NotoSans-Regular.ttf"));
    add(&mut fonts, "noto-strong", include_bytes!("../../assets/fonts/NotoSans-SemiBold.ttf"));
    let usual = fonts.families.entry(FontFamily::Proportional).or_default();
    usual.insert(0, "noto".into());
    let mut heavy = usual.clone();
    heavy.insert(0, "noto-strong".into());
    fonts.families.insert(FontFamily::Name(STRONG.into()), heavy);
    ctx.set_fonts(fonts);
    for (theme, p) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] {
        ctx.style_mut_of(theme, |s| {
            for (style, size) in [
                (egui::TextStyle::Body, 15.0),
                (egui::TextStyle::Button, 14.0),
                (egui::TextStyle::Small, 12.5),
                (egui::TextStyle::Heading, 24.0),
                (egui::TextStyle::Monospace, 13.5),
            ] {
                if let Some(f) = s.text_styles.get_mut(&style) {
                    f.size = size;
                }
            }
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            s.interaction.selectable_labels = false;
            let v = &mut s.visuals;
            v.panel_fill = p.back;
            v.window_fill = p.page;
            v.extreme_bg_color = p.page;
            v.faint_bg_color = p.panel;
            v.override_text_color = Some(p.ink);
            v.hyperlink_color = p.accent;
            v.selection.bg_fill = p.picked;
            v.selection.stroke = Stroke::new(1.5, p.accent);
            v.window_stroke = Stroke::new(1.0, p.line);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
            let round = CornerRadius::same(6);
            for (w, fill, edge) in [
                (&mut v.widgets.inactive, p.page, p.line),
                (&mut v.widgets.hovered, p.picked, p.accent),
                (&mut v.widgets.active, p.picked, p.accent),
                (&mut v.widgets.open, p.picked, p.accent),
            ] {
                w.weak_bg_fill = fill;
                w.bg_fill = fill;
                w.bg_stroke = Stroke::new(1.0, edge);
                w.fg_stroke = Stroke::new(1.5, p.ink);
                w.corner_radius = round;
                w.expansion = 0.0;
            }
        });
    }
}

/// The one button that moves things forward.
pub fn primary(ui: &mut Ui, text: impl Into<String>) -> Response {
    let p = colors(ui);
    let label = RichText::new(text).font(strong(14.0)).color(p.on_accent);
    ui.add(egui::Button::new(label).fill(p.accent).stroke(Stroke::NONE))
}

pub fn quiet(ui: &mut Ui, text: impl Into<String>) -> Response {
    let p = colors(ui);
    ui.add(egui::Button::new(RichText::new(text).color(p.accent)).frame(false))
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    let p = colors(ui);
    ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap())
}

pub fn title(ui: &mut Ui, text: impl Into<String>, size: f32) -> Response {
    ui.add(egui::Label::new(RichText::new(text).font(strong(size))).wrap())
}

pub fn card(ui: &Ui) -> egui::Frame {
    let p = colors(ui);
    egui::Frame::new()
        .fill(p.page)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
}

/// A sentence with its names and values standing out.
pub fn sentence(ui: &Ui, spans: &[Span], font: FontId) -> LayoutJob {
    let p = colors(ui);
    let mut job = LayoutJob::default();
    for s in spans {
        let (font, color) = match s.role {
            Role::Plain => (font.clone(), p.ink),
            Role::Name => (strong(font.size), p.ink),
            Role::Value => (font.clone(), p.accent),
            Role::Code => (FontId::monospace(font.size - 1.5), p.muted),
        };
        job.append(&s.text, 0.0, TextFormat { font_id: font, color, ..Default::default() });
    }
    job
}

/// Code with light colouring. `picked` is a range of bytes to mark.
pub fn code(ui: &Ui, source: &str, lang: Option<Lang>, picked: Option<std::ops::Range<usize>>, size: f32) -> LayoutJob {
    let p = colors(ui);
    let dark = ui.visuals().dark_mode;
    let mut job = LayoutJob::default();
    let mut put = |range: std::ops::Range<usize>, color: Color32| {
        // Split where the marked part begins and ends.
        let mut cuts = vec![range.start];
        if let Some(m) = &picked {
            cuts.extend([m.start, m.end].into_iter().filter(|c| range.contains(c) && *c != range.start));
        }
        cuts.push(range.end);
        for w in cuts.windows(2) {
            let inside = picked.as_ref().is_some_and(|m| m.contains(&w[0]));
            let Some(text) = source.get(w[0]..w[1]) else { continue };
            let background = if inside { p.picked } else { Color32::TRANSPARENT };
            job.append(
                text,
                0.0,
                TextFormat { font_id: FontId::monospace(size), color, background, ..Default::default() },
            );
        }
    };
    let mut at = 0;
    for (range, role) in crate::reader::tokens(source, lang) {
        if range.start < at {
            continue;
        }
        if range.start > at {
            put(at..range.start, p.ink);
        }
        let color = match role {
            crate::reader::Token::Comment => p.muted,
            crate::reader::Token::Text => p.kind(dark, Kind::Change),
            crate::reader::Token::Number => p.kind(dark, Kind::Decision),
            crate::reader::Token::Keyword => p.kind(dark, Kind::Event),
        };
        at = range.end;
        put(range, color);
    }
    if at < source.len() {
        put(at..source.len(), p.ink);
    }
    job
}

/// Tells screen readers what a field or menu is for.
pub fn named(r: Response, name: &str) -> Response {
    r.ctx.accesskit_node_builder(r.id, |n| n.set_label(name));
    r
}

/// Tells screen readers that a whole area can be pressed.
pub fn button_like(r: &Response, name: &str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, r.enabled(), name));
}
