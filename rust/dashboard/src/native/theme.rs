//! Colors from `ui.html` (`:root` variables and the `applyAccent` table), as egui `Visuals`.

use egui::{Color32, CornerRadius, Stroke};

/// Config key shared with `ui.html` (`api.save({dashboard_accent: ...})`).
pub const ACCENT_KEY: &str = "dashboard_accent";

pub const BG: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0a);
pub const PANEL: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
pub const LINE: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
pub const FG: Color32 = Color32::from_rgb(0xf6, 0xee, 0xe8);
pub const DIM: Color32 = Color32::from_rgb(0xae, 0x9b, 0x91);
pub const OK: Color32 = Color32::from_rgb(0x8f, 0xd6, 0x94);
pub const WARN: Color32 = Color32::from_rgb(0xf5, 0xc2, 0x6b);
pub const BAD: Color32 = Color32::from_rgb(0xef, 0x71, 0x80);
/// `#2b2b2b`/`#303030` track background of the usage bars.
pub const TRACK: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Accent {
    /// Cam (default)
    #[default]
    Orange,
    /// Xanh
    Blue,
    /// Tím
    Purple,
}

impl Accent {
    pub const ALL: [Accent; 3] = [Accent::Orange, Accent::Blue, Accent::Purple];

    /// Value stored under [`ACCENT_KEY`] (identical to the `<option value>` in ui.html).
    pub fn key(self) -> &'static str {
        match self {
            Accent::Orange => "orange",
            Accent::Blue => "blue",
            Accent::Purple => "purple",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Accent::Orange => "Cam",
            Accent::Blue => "Xanh",
            Accent::Purple => "Tím",
        }
    }

    /// Unknown or missing values fall back to Cam, like `applyAccent`.
    pub fn from_key(key: Option<&str>) -> Accent {
        Accent::ALL.into_iter().find(|a| Some(a.key()) == key).unwrap_or_default()
    }

    pub fn from_config(cfg: &serde_json::Map<String, serde_json::Value>) -> Accent {
        Accent::from_key(cfg.get(ACCENT_KEY).and_then(|v| v.as_str()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub accent_kind: Accent,
    /// `--accent`
    pub accent: Color32,
    /// `--sel` (selected / hovered fill)
    pub sel: Color32,
    /// `--busy`
    pub busy: Color32,
}

impl Theme {
    pub fn new(accent: Accent) -> Theme {
        let (accent_c, sel, busy) = match accent {
            Accent::Orange => ((0xfa, 0xb2, 0x83), (0x2a, 0x20, 0x1b), (0xf6, 0xc8, 0xa8)),
            Accent::Blue => ((0x8b, 0xb8, 0xff), (0x18, 0x25, 0x32), (0xb8, 0xd0, 0xff)),
            Accent::Purple => ((0xc7, 0xa0, 0xff), (0x27, 0x1b, 0x32), (0xdc, 0xc7, 0xff)),
        };
        let rgb = |(r, g, b): (u8, u8, u8)| Color32::from_rgb(r, g, b);
        Theme { accent_kind: accent, accent: rgb(accent_c), sel: rgb(sel), busy: rgb(busy) }
    }

    pub fn visuals(&self) -> egui::Visuals {
        let mut v = egui::Visuals::dark();
        v.override_text_color = None;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG; // text edits, scroll bar tracks
        v.faint_bg_color = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.hyperlink_color = self.accent;
        v.warn_fg_color = WARN;
        v.error_fg_color = BAD;
        v.selection.bg_fill = self.sel;
        v.selection.stroke = Stroke::new(1.0, self.accent);
        let radius = CornerRadius::same(4);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = PANEL;
        w.noninteractive.weak_bg_fill = PANEL;
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        w.noninteractive.fg_stroke = Stroke::new(1.0, FG);
        w.inactive.bg_fill = BG;
        w.inactive.weak_bg_fill = BG;
        w.inactive.bg_stroke = Stroke::new(1.0, LINE);
        w.inactive.fg_stroke = Stroke::new(1.0, FG);
        w.hovered.bg_fill = self.sel;
        w.hovered.weak_bg_fill = self.sel;
        w.hovered.bg_stroke = Stroke::new(1.0, self.accent);
        w.hovered.fg_stroke = Stroke::new(1.0, self.accent);
        w.active.bg_fill = self.sel;
        w.active.weak_bg_fill = self.sel;
        w.active.bg_stroke = Stroke::new(1.0, self.accent);
        w.active.fg_stroke = Stroke::new(1.0, self.accent);
        w.open.bg_fill = self.sel;
        w.open.weak_bg_fill = self.sel;
        w.open.bg_stroke = Stroke::new(1.0, self.accent);
        for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            s.corner_radius = radius;
        }
        v
    }

    pub fn apply(&self, ctx: &egui::Context) {
        ctx.set_visuals(self.visuals());
        ctx.all_styles_mut(|style| {
            use egui::{FontFamily, FontId, TextStyle};
            // ui.html: 13px body, smaller captions.
            style.text_styles = [
                (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
                (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
                (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
                (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
                (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
            ]
            .into();
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(12.0, 5.0);
        });
    }
}
