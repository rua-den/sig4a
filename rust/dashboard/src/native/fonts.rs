//! Fonts like `ui.html` (`"Cascadia Mono","Cascadia Code",Consolas,"Segoe UI"`), read from the Windows Fonts
//! directory at startup (nothing is bundled), plus the Phosphor icon font (Regular).

use egui::{FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::sync::Arc;

/// Main-font candidates in priority order (first one that exists wins) and the Vietnamese-capable fallbacks.
const MAIN: &[(&str, &str)] =
    &[("cascadia-mono", "CascadiaMono.ttf"), ("cascadia-code", "CascadiaCode.ttf"), ("consolas", "consola.ttf")];
const FALLBACK: &[(&str, &str)] = &[("segoe-ui", "segoeui.ttf")];

fn fonts_dir() -> PathBuf {
    let win = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot")).unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(win).join("Fonts")
}

fn load(file: &str) -> Option<Arc<FontData>> {
    std::fs::read(fonts_dir().join(file)).ok().map(|bytes| Arc::new(FontData::from_owned(bytes)))
}

pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut front: Vec<String> = Vec::new();
    if let Some((name, data)) = MAIN.iter().find_map(|(n, f)| load(f).map(|d| (*n, d))) {
        fonts.font_data.insert(name.into(), data);
        front.push(name.into());
    }
    for (name, file) in FALLBACK {
        if let Some(data) = load(file) {
            fonts.font_data.insert((*name).into(), data);
            front.push((*name).into());
        }
    }
    // Same chain for both families, like the single CSS stack; egui's bundled fonts stay as the last fallback.
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(family).or_default();
        for (i, name) in front.iter().enumerate() {
            list.insert(i, name.clone());
        }
    }
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phosphor_and_text_chain_are_registered() {
        let fonts = definitions();
        assert!(fonts.font_data.contains_key("phosphor"));
        let proportional = &fonts.families[&FontFamily::Proportional];
        assert!(proportional.iter().any(|n| n == "phosphor"));
        // Main/fallback fonts (when present on this machine) come before egui's bundled ones.
        if fonts.font_data.contains_key("segoe-ui") {
            let seg = proportional.iter().position(|n| n == "segoe-ui").unwrap();
            let bundled = proportional.iter().position(|n| n == "Ubuntu-Light").unwrap();
            assert!(seg < bundled);
        }
    }
}
