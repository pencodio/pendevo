// Every screen: the embedded fonts and the icon font.

//! Fonts are compiled into the exe (spec: Stack and project setup → Font setup). Only Noto
//! Sans Regular and SemiBold are embedded: design weights 400 and 500 use Regular, 600 and 700
//! use SemiBold (UI rules 13). Phosphor icons are glyphs in every family.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

/// Family for titles, names, labels and table headers (Noto Sans SemiBold).
pub const BOLD: &str = "bold";

const NOTO_SANS: &str = "noto-sans";
const NOTO_SANS_SEMIBOLD: &str = "noto-sans-semibold";
const NOTO_MONO: &str = "noto-mono";
const PHOSPHOR: &str = "phosphor";

/// Adds one embedded font.
///
/// * `fonts` - the definitions to add to.
/// * `name` - the font's key.
/// * `bytes` - the font file.
fn add_font(fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]) {
    fonts
        .font_data
        .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
}

/// Returns the font definitions PenDevo uses: Noto Sans for all UI text (SemiBold for titles
/// and labels), Noto Sans Mono for code and logs, and Phosphor icons after the text fonts in each family.
/// egui's built-in fonts stay last as a fallback for symbols.
pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    add_font(
        &mut fonts,
        NOTO_SANS,
        include_bytes!("../../../../assets/fonts/NotoSans-Regular.ttf"),
    );
    add_font(
        &mut fonts,
        NOTO_SANS_SEMIBOLD,
        include_bytes!("../../../../assets/fonts/NotoSans-SemiBold.ttf"),
    );
    add_font(
        &mut fonts,
        NOTO_MONO,
        include_bytes!("../../../../assets/fonts/NotoSansMono-Regular.ttf"),
    );
    // egui-phosphor is built for another egui version, so only its font bytes are used.
    add_font(
        &mut fonts,
        PHOSPHOR,
        egui_phosphor::Variant::Regular.font_bytes(),
    );

    let built_in_proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let built_in_monospace = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    // Noto Sans Mono after the text fonts covers arrows and other symbols Noto Sans lacks.
    let mut proportional = vec![
        NOTO_SANS.to_owned(),
        NOTO_MONO.to_owned(),
        PHOSPHOR.to_owned(),
    ];
    proportional.extend(built_in_proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional);

    let mut monospace = vec![NOTO_MONO.to_owned(), PHOSPHOR.to_owned()];
    monospace.extend(built_in_monospace.iter().cloned());
    fonts.families.insert(FontFamily::Monospace, monospace);

    let mut bold = vec![
        NOTO_SANS_SEMIBOLD.to_owned(),
        NOTO_SANS.to_owned(),
        NOTO_MONO.to_owned(),
        PHOSPHOR.to_owned(),
    ];
    bold.extend(built_in_proportional.iter().cloned());
    fonts.families.insert(FontFamily::Name(BOLD.into()), bold);

    fonts
}

/// Loads the fonts into a context. Called once, before the first frame.
///
/// * `context` - the egui context.
pub fn install(context: &egui::Context) {
    context.set_fonts(definitions());
}
