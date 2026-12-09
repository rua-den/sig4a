//! Small form helpers shared by the Settings and Local AI pages (labeled field, hint, section box, buttons,
//! `parseInt`). Local on purpose: other pages keep their own helpers to avoid merge conflicts.

use crate::native::theme::{self, Theme};
use egui::{Color32, RichText, Stroke, Ui};
use serde_json::Value;

/// JS truthiness of a JSON value (`!!cfg[key]`).
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// JSON number or string rendered like `input.value = cfg[key]`; anything else is an empty field.
pub fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// JS `parseInt(s)` (radix 10): optional whitespace and sign, then leading digits; `None` for NaN.
pub fn parse_int(s: &str) -> Option<i64> {
    let s = s.trim_start();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let n: i64 = digits.parse().unwrap_or(i64::MAX);
    Some(if neg { -n } else { n })
}

/// Dim wrapped explanatory text (`.hint`).
pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text.into()).size(12.0).color(theme::DIM)).wrap());
}

/// Wrapped body text in a status color.
pub fn status_text(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).size(12.5).color(color)).wrap());
}

/// Rounded box with an optional small caps title (`.box` / `.modelcard`).
pub fn card<R>(ui: &mut Ui, title: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> R {
    if let Some(title) = title {
        ui.label(RichText::new(title).small().color(theme::DIM));
    }
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Text above its control (`label` + input), as in ui.html's `.set label`.
pub fn field<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui, egui::Id) -> R) -> R {
    ui.vertical(|ui| {
        let l = ui.label(RichText::new(label).size(12.0).color(theme::DIM));
        add(ui, l.id)
    })
    .inner
}

/// A single-line number input labelled `label`; returns `true` when edited.
pub fn number_field(ui: &mut Ui, label: &str, value: &mut String) -> bool {
    field(ui, label, |ui, id| {
        let r = ui.add(egui::TextEdit::singleline(value).desired_width(110.0)).labelled_by(id);
        r.changed()
    })
}

pub fn primary_button(ui: &mut Ui, theme: &Theme, enabled: bool, label: &str) -> bool {
    let b = egui::Button::new(RichText::new(label).color(theme.accent)).stroke(Stroke::new(1.0, theme.accent));
    ui.add_enabled(enabled, b).clicked()
}

pub fn button(ui: &mut Ui, enabled: bool, label: &str) -> bool {
    ui.add_enabled(enabled, egui::Button::new(label)).clicked()
}

/// Dropdown over `(value, label)` options. Returns `true` when the selection changed.
pub fn select(ui: &mut Ui, id: &str, name: &str, current: &mut String, options: &[(&str, &str)], width: f32) -> bool {
    let shown = options.iter().find(|(v, _)| v == current).map_or(current.as_str(), |(_, l)| *l).to_owned();
    let mut changed = false;
    let r = egui::ComboBox::from_id_salt(id).width(width).selected_text(shown).show_ui(ui, |ui| {
        for (value, label) in options {
            if ui.selectable_label(current == value, *label).clicked() && current != value {
                *current = (*value).to_owned();
                changed = true;
            }
        }
    });
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
    changed
}

/// `field` + [`select`] (the label above names the control).
pub fn select_field(ui: &mut Ui, label: &str, id: &str, current: &mut String, options: &[(&str, &str)], width: f32) -> bool {
    field(ui, label, |ui, _| select(ui, id, label, current, options, width))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_int_matches_js() {
        assert_eq!(parse_int("90"), Some(90));
        assert_eq!(parse_int("  42px"), Some(42));
        assert_eq!(parse_int("-3"), Some(-3));
        assert_eq!(parse_int("+7"), Some(7));
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("abc"), None);
        assert_eq!(parse_int("1e3"), Some(1));
    }

    #[test]
    fn truthy_matches_js() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!(0))));
        assert!(truthy(Some(&json!(2))));
        assert!(!truthy(Some(&json!(""))));
        assert!(truthy(Some(&json!("x"))));
        assert!(truthy(Some(&json!(true))));
        assert!(!truthy(Some(&Value::Null)));
    }
}
