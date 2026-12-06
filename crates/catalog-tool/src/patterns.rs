//! The fixed regular expressions the page readers use.

use regex::Regex;

/// Compiles a constant pattern.
///
/// * `text` - the pattern.
pub fn pattern(text: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants and the unit tests compile every one"
    )]
    Regex::new(text).expect("a constant pattern compiles")
}
