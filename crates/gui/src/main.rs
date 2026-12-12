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
/// is required or Japanese text renders as boxes. MS Gothic comes
/// first: it is a fixed-pitch (monospace) font for both Latin and
/// Japanese glyphs, so registering it as the PRIMARY family font
/// (instead of a fallback behind egui's bundled Latin font) keeps
/// every glyph on one uniform grid — mixing two fonts at fallback
/// position made Japanese text look jagged next to Latin text.
/// All candidates are stock Windows fonts (no download, no
/// bundled font file in the repo).
fn japanese_font_candidates() -> Vec<PathBuf> {
    let windir = std::env::var_os("WINDIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let fonts = windir.join("Fonts");
    [
        "msgothic.ttc",
        "YuGothR.ttc",
        "meiryo.ttc",
        "NotoSansJP-Regular.otf",
    ]
    .iter()
    .map(|name| fonts.join(name))
    .collect()
}

/// Load the first available Japanese system font and register it as
/// the PRIMARY font of both the proportional and monospace families
/// (see [`japanese_font_candidates`] for why). Returns the path used,
/// if any.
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
            // Primary, not fallback: one fixed-pitch font renders
            // every glyph, so Latin and Japanese stay aligned.
            let names = fonts.families.entry(family).or_default();
            names.insert(0, "jp".to_owned());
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

/// Digital Agency design-system tokens (design.digital.go.jp):
/// primary blue, near-black text on white (light) / near-white text
/// on neutral dark (dark), neutral grays with 3:1+ non-text
/// contrast, yellow focus indicator, 4px corners, generous
/// spacing. Applied at startup and only again when the effective
/// theme changes — setting visuals every frame (as the old
/// `update` did) forces constant style invalidation and flicker.
#[allow(clippy::field_reassign_with_default)]
pub(crate) fn apply_digital_agency_style(ctx: &egui::Context, dark: bool) {
    use egui::{Color32, CornerRadius, Stroke};

    // (primary, primary_hover, text, border, faint, hover_bg, warn, error)
    let (primary, primary_hover, text, border, faint, hover_bg, warn, error) = if dark {
        (
            Color32::from_rgb(0x2B, 0x5C, 0xE6),
            Color32::from_rgb(0x4A, 0x76, 0xE8),
            Color32::from_rgb(0xF2, 0xF2, 0xF2),
            Color32::from_rgb(0x8A, 0x8A, 0x8A),
            Color32::from_rgb(0x33, 0x33, 0x33),
            Color32::from_rgb(0x2E, 0x3A, 0x5C),
            Color32::from_rgb(0xFF, 0xB2, 0x24),
            Color32::from_rgb(0xFF, 0x7A, 0x6B),
        )
    } else {
        (
            Color32::from_rgb(0x00, 0x18, 0xA8),
            Color32::from_rgb(0x1F, 0x3C, 0xAA),
            Color32::from_rgb(0x1A, 0x1A, 0x1A),
            Color32::from_rgb(0x8A, 0x8A, 0x8A),
            Color32::from_rgb(0xF2, 0xF2, 0xF2),
            Color32::from_rgb(0xE6, 0xEB, 0xFF),
            Color32::from_rgb(0xB5, 0x47, 0x08),
            Color32::from_rgb(0xB4, 0x23, 0x18),
        )
    };
    let focus = Color32::from_rgb(0xFF, 0xD9, 0x00);

    fn widget(
        bg_fill: Color32,
        bg_stroke: Stroke,
        fg: Color32,
        corner_radius: CornerRadius,
    ) -> egui::style::WidgetVisuals {
        egui::style::WidgetVisuals {
            bg_fill,
            weak_bg_fill: Color32::TRANSPARENT,
            bg_stroke,
            fg_stroke: Stroke::new(1.0_f32, fg),
            corner_radius,
            expansion: 0.0,
        }
    }

    let r = CornerRadius::same(4);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.override_text_color = Some(text);
    visuals.panel_fill = if dark {
        Color32::from_rgb(0x1A, 0x1A, 0x1A)
    } else {
        Color32::WHITE
    };
    visuals.window_fill = if dark {
        Color32::from_rgb(0x26, 0x26, 0x26)
    } else {
        Color32::WHITE
    };
    visuals.extreme_bg_color = faint;
    visuals.faint_bg_color = if dark {
        Color32::from_rgb(0x26, 0x26, 0x26)
    } else {
        Color32::from_rgb(0xF7, 0xF7, 0xF7)
    };
    visuals.code_bg_color = faint;
    visuals.hyperlink_color = primary;
    visuals.warn_fg_color = warn;
    visuals.error_fg_color = error;
    visuals.selection.bg_fill = primary;
    visuals.selection.stroke = Stroke::new(2.0_f32, focus);
    visuals.widgets.noninteractive = widget(
        Color32::TRANSPARENT,
        Stroke::new(
            1.0_f32,
            if dark {
                Color32::from_rgb(0x59, 0x59, 0x59)
            } else {
                Color32::from_rgb(0xBF, 0xBF, 0xBF)
            },
        ),
        text,
        r,
    );
    visuals.widgets.inactive = widget(
        if dark {
            Color32::from_rgb(0x26, 0x26, 0x26)
        } else {
            Color32::WHITE
        },
        Stroke::new(1.0_f32, border),
        text,
        r,
    );
    visuals.widgets.hovered = widget(hover_bg, Stroke::new(1.0_f32, primary), text, r);
    visuals.widgets.active = widget(
        primary_hover,
        Stroke::new(1.0_f32, primary_hover),
        Color32::WHITE,
        r,
    );
    visuals.widgets.open = widget(hover_bg, Stroke::new(1.0_f32, primary), text, r);

    let mut style = egui::Style::default();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.indent = 16.0;
    style.spacing.interact_size = egui::vec2(40.0, 24.0);
    ctx.set_style(style);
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
            let dark = cc.egui_ctx.system_theme() == Some(egui::Theme::Dark);
            apply_digital_agency_style(&cc.egui_ctx, dark);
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
