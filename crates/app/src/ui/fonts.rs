// Every screen: the embedded fonts and the icon font.

//! Fonts are compiled into the exe (spec: Stack and project setup → Font setup). Only Nunito
//! Regular and Bold are embedded: design weights 400 and 500 use Regular, 600 and 700 use
//! Bold (UI rules 13). Phosphor icons are glyphs in every family.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

/// Family for titles, buttons and navigation (Patrick Hand).
pub const HAND: &str = "hand";
/// Family for bold labels and table headers (Nunito Bold).
pub const BOLD: &str = "bold";

const NUNITO: &str = "nunito";
const NUNITO_BOLD: &str = "nunito-bold";
const PATRICK_HAND: &str = "patrick-hand";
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

/// Returns the font definitions PenDevo uses: Nunito for body text, Patrick Hand for titles,
/// Noto Sans Mono for code and logs, and Phosphor icons after the text fonts in each family.
/// egui's built-in fonts stay last as a fallback for symbols.
pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    add_font(
        &mut fonts,
        NUNITO,
        include_bytes!("../../../../assets/fonts/Nunito-Regular.ttf"),
    );
    add_font(
        &mut fonts,
        NUNITO_BOLD,
        include_bytes!("../../../../assets/fonts/Nunito-Bold.ttf"),
    );
    add_font(
        &mut fonts,
        PATRICK_HAND,
        include_bytes!("../../../../assets/fonts/PatrickHand-Regular.ttf"),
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

    // Noto Sans Mono after the text fonts covers arrows and other symbols Nunito lacks.
    let mut proportional = vec![NUNITO.to_owned(), NOTO_MONO.to_owned(), PHOSPHOR.to_owned()];
    proportional.extend(built_in_proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional);

    let mut monospace = vec![NOTO_MONO.to_owned(), PHOSPHOR.to_owned()];
    monospace.extend(built_in_monospace.iter().cloned());
    fonts.families.insert(FontFamily::Monospace, monospace);

    let mut hand = vec![
        PATRICK_HAND.to_owned(),
        NUNITO.to_owned(),
        NOTO_MONO.to_owned(),
        PHOSPHOR.to_owned(),
    ];
    hand.extend(built_in_proportional.iter().cloned());
    fonts.families.insert(FontFamily::Name(HAND.into()), hand);

    let mut bold = vec![
        NUNITO_BOLD.to_owned(),
        NUNITO.to_owned(),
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
