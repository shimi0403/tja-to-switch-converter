//! Release builds launch as a windowed app (double-clicking the exe
//! shows no console window). Debug builds keep the console so
//! `-TestMode` output stays visible when run from a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod i18n;
mod paths;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use i18n::Lang;

/// Japanese font files shipped with Windows, in preference order.
/// egui's bundled fonts cover Latin only, so a system Japanese font
/// is registered as a fallback family or Japanese text renders as
/// boxes. All candidates are stock Windows fonts (no download, no
/// bundled font file in the repo).
fn japanese_font_candidates() -> Vec<PathBuf> {
    let windir = std::env::var_os("WINDIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let fonts = windir.join("Fonts");
    [
        "YuGothR.ttc",
        "msgothic.ttc",
        "meiryo.ttc",
        "NotoSansJP-Regular.otf",
    ]
    .iter()
    .map(|name| fonts.join(name))
    .collect()
}

/// Load the first available Japanese system font and register it as
/// a fallback for both the proportional and monospace families.
/// Returns the path used, if any.
fn setup_japanese_font(ctx: &egui::Context) -> Option<PathBuf> {
    for candidate in japanese_font_candidates() {
        let Ok(bytes) = std::fs::read(&candidate) else {
            continue;
        };
        let mut fonts = FontDefinitions::default();
        let mut data = FontData::from_owned(bytes);
        data.index = 0;
        fonts.font_data.insert("jp".to_owned(), Arc::new(data));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("jp".to_owned());
        }
        ctx.set_fonts(fonts);
        return Some(candidate);
    }
    None
}

fn parse_args() -> (Lang, bool) {
    let mut lang = Lang::Ja;
    let mut test_mode = false;
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        let lower = arg.to_lowercase();
        if lower == "-testmode" || lower == "--test-mode" || lower == "-test-mode" {
            test_mode = true;
        } else if lower == "-lang" || lower == "--lang" {
            if let Some(v) = argv.get(i + 1) {
                lang = Lang::from_code(v);
            }
            i += 1;
        } else if let Some(v) = lower.strip_prefix("--lang=") {
            lang = Lang::from_code(v);
        } else if let Some(v) = lower.strip_prefix("-lang=") {
            lang = Lang::from_code(v);
        }
        i += 1;
    }
    (lang, test_mode)
}

fn main() {
    let (lang, test_mode) = parse_args();
    let title = i18n::tr(lang, "FormTitle").to_owned();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([940.0, 840.0])
            .with_min_inner_size([940.0, 700.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "tja-to-switch-gui",
        options,
        Box::new(move |cc| {
            let font_path = setup_japanese_font(&cc.egui_ctx);
            match &font_path {
                Some(p) => println!("GUI Japanese font: {}", p.display()),
                None => println!("GUI Japanese font: none found (Japanese may render as boxes)"),
            }
            Ok(Box::new(app::TjaApp::new(lang, test_mode)))
        }),
    );
    if let Err(err) = result {
        eprintln!("failed to run GUI: {err}");
        std::process::exit(1);
    }
}
