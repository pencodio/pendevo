//! Version ranges a repo asks for (roadmap 22.9): Composer constraints such as `^8.2` or
//! `>=8.1 <8.4 || ^9.0`, npm ranges such as `>=18.17` or `20.x`, and the version lines of
//! `.php-version` and `.nvmrc` files ("8.3" is any 8.3.x).

/// How a range is written: Composer and npm read `~` differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// `composer.json`: `~8.2` is >=8.2 <9.0.
    Composer,
    /// `package.json` and the Node.js version files: `~20.11` is >=20.11 <20.12.
    Npm,
}

/// A comparison of one range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    Equal,
}

/// One comparison: the version must be, for example, at least 8.2.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Comparator {
    operator: Operator,
    version: [u64; 3],
}

impl Comparator {
    /// Returns whether a version passes the comparison.
    ///
    /// * `version` - the version as three numbers.
    fn allows(&self, version: [u64; 3]) -> bool {
        match self.operator {
            Operator::Greater => version > self.version,
            Operator::GreaterOrEqual => version >= self.version,
            Operator::Less => version < self.version,
            Operator::LessOrEqual => version <= self.version,
            Operator::Equal => version == self.version,
        }
    }
}

/// A range of versions: any one of its alternatives, each a list of comparisons that must
/// all pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRange {
    alternatives: Vec<Vec<Comparator>>,
    /// Only even major versions, the Node.js LTS lines (`lts/*` in `.nvmrc`).
    lts_only: bool,
}

impl VersionRange {
    /// Returns the range that allows every version (`*`).
    pub fn any() -> VersionRange {
        VersionRange {
            alternatives: vec![Vec::new()],
            lts_only: false,
        }
    }

    /// Returns the range of the Node.js LTS lines: every even major version.
    pub fn lts() -> VersionRange {
        VersionRange {
            alternatives: vec![Vec::new()],
            lts_only: true,
        }
    }

    /// Reads a range as Composer or npm writes it.
    ///
    /// * `text` - the range, such as `^8.2`, `>=8.1 <8.4`, `^7.4 || ^8.0`, `20.x` or
    ///   `18 - 20`.
    /// * `dialect` - Composer or npm.
    ///
    /// Returns the range, or why it cannot be read.
    pub fn parse(text: &str, dialect: Dialect) -> Result<VersionRange, String> {
        let mut alternatives = Vec::new();
        for alternative in text.split("||").flat_map(|part| part.split('|')) {
            alternatives.push(parse_alternative(alternative.trim(), dialect, text)?);
        }
        if alternatives.is_empty() {
            return Err(format!("\"{text}\" is not a version range."));
        }
        Ok(VersionRange {
            alternatives,
            lts_only: false,
        })
    }

    /// Reads a version line as `.php-version` and `.nvmrc` write it: "8.3" is any 8.3.x,
    /// "20" any 20.x, and "8.3.30" only itself.
    ///
    /// * `text` - the version, with or without a leading "v".
    ///
    /// Returns the range, or why it cannot be read.
    pub fn line(text: &str) -> Result<VersionRange, String> {
        let parts = version_parts(text).ok_or_else(|| format!("\"{text}\" is not a version."))?;
        Ok(VersionRange {
            alternatives: vec![line_comparators(&parts)],
            lts_only: false,
        })
    }

    /// Returns whether a version is in the range.
    ///
    /// * `version` - a full version such as "8.3.30"; a missing part counts as 0 and a
    ///   suffix such as "-rc1" is left out.
    pub fn allows(&self, version: &str) -> bool {
        let Some(parts) = version_parts(version) else {
            return false;
        };
        let full = padded(&parts);
        if self.lts_only && !full[0].is_multiple_of(2) {
            return false;
        }
        self.alternatives
            .iter()
            .any(|comparators| comparators.iter().all(|comparator| comparator.allows(full)))
    }
}

/// Returns the lowest version a range names, as a version line for messages and for the
/// nearest versions: "7.2" for "^7.2 || ^8.0".
///
/// * `text` - the range as written.
pub fn range_floor(text: &str) -> String {
    let start = text.find(|character: char| character.is_ascii_digit());
    let Some(start) = start else {
        return String::new();
    };
    text[start..]
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect::<String>()
        .trim_end_matches('.')
        .to_owned()
}

/// Reads one alternative: comparisons separated by spaces or commas, or a hyphen range.
///
/// * `text` - the alternative.
/// * `dialect` - Composer or npm.
/// * `whole` - the whole range, for the error message.
fn parse_alternative(text: &str, dialect: Dialect, whole: &str) -> Result<Vec<Comparator>, String> {
    let bad = || format!("\"{whole}\" is not a version range PenDevo can read.");
    if let Some((low, high)) = text.split_once(" - ") {
        let low = version_parts(low.trim()).ok_or_else(bad)?;
        let high = version_parts(high.trim()).ok_or_else(bad)?;
        let mut comparators = vec![Comparator {
            operator: Operator::GreaterOrEqual,
            version: padded(&low),
        }];
        comparators.push(upper_inclusive(&high));
        return Ok(comparators);
    }
    let mut comparators = Vec::new();
    for token in tokens(text) {
        comparators.extend(parse_token(&token, dialect).ok_or_else(bad)?);
    }
    Ok(comparators)
}

/// Splits an alternative into its comparisons, keeping an operator with the version after
/// it even when a space was typed between them (`>= 8.1`).
///
/// * `text` - the alternative.
fn tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut pending_operator = String::new();
    for word in text.split([' ', ',', '\t']).filter(|word| !word.is_empty()) {
        if word.chars().all(|character| "<>=!^~".contains(character)) {
            pending_operator.push_str(word);
            continue;
        }
        tokens.push(format!("{pending_operator}{word}"));
        pending_operator.clear();
    }
    tokens
}

/// Reads one comparison, such as `^8.2`, `>=18.17.0`, `8.*` or `*`.
///
/// * `token` - the comparison.
/// * `dialect` - Composer or npm.
///
/// Returns its comparators (none for `*`), or `None` when it cannot be read.
fn parse_token(token: &str, dialect: Dialect) -> Option<Vec<Comparator>> {
    // A stability flag ("@dev") says nothing about the version.
    let token = token.split('@').next().unwrap_or_default();
    let operator_end = token
        .find(|character: char| !"<>=!^~".contains(character))
        .unwrap_or(token.len());
    let (operator, version) = token.split_at(operator_end);
    let version = version.trim();
    if operator == "!=" {
        return Some(Vec::new());
    }
    if matches!(version, "" | "*" | "x" | "X") {
        return if operator.is_empty() || operator == "=" || operator == ">=" {
            Some(Vec::new())
        } else {
            None
        };
    }
    let parts = version_parts(version)?;
    if parts.is_empty() {
        return Some(Vec::new());
    }
    let low = Comparator {
        operator: Operator::GreaterOrEqual,
        version: padded(&parts),
    };
    let comparators = match operator {
        "" | "=" | "==" => line_comparators(&parts),
        ">=" => vec![low],
        ">" if parts.len() == 3 || dialect == Dialect::Composer => vec![Comparator {
            operator: Operator::Greater,
            version: padded(&parts),
        }],
        ">" => vec![Comparator {
            operator: Operator::GreaterOrEqual,
            version: bump(&parts, parts.len() - 1),
        }],
        "<" => vec![Comparator {
            operator: Operator::Less,
            version: padded(&parts),
        }],
        "<=" if dialect == Dialect::Composer => vec![Comparator {
            operator: Operator::LessOrEqual,
            version: padded(&parts),
        }],
        "<=" => vec![upper_inclusive(&parts)],
        "^" => {
            let first_not_zero = parts.iter().position(|part| *part != 0);
            let index = match first_not_zero {
                Some(index) => index,
                None => parts.len() - 1,
            };
            vec![
                low,
                Comparator {
                    operator: Operator::Less,
                    version: bump(&parts, index),
                },
            ]
        }
        "~" => {
            let index = match dialect {
                Dialect::Composer => parts.len().saturating_sub(2),
                Dialect::Npm => usize::from(parts.len() >= 2),
            };
            vec![
                low,
                Comparator {
                    operator: Operator::Less,
                    version: bump(&parts, index),
                },
            ]
        }
        _ => return None,
    };
    Some(comparators)
}

/// Returns the comparators of a version line: "8.3" is >=8.3.0 <8.4.0, "8.3.30" is =8.3.30.
///
/// * `parts` - the numbers given, one to three.
fn line_comparators(parts: &[u64]) -> Vec<Comparator> {
    if parts.is_empty() {
        return Vec::new();
    }
    if parts.len() >= 3 {
        return vec![Comparator {
            operator: Operator::Equal,
            version: padded(parts),
        }];
    }
    vec![
        Comparator {
            operator: Operator::GreaterOrEqual,
            version: padded(parts),
        },
        Comparator {
            operator: Operator::Less,
            version: bump(parts, parts.len() - 1),
        },
    ]
}

/// Returns the upper end of an inclusive bound: "<=8.3.30" stays as it is, "<=8.3" takes
/// every 8.3.x.
///
/// * `parts` - the numbers given, one to three.
fn upper_inclusive(parts: &[u64]) -> Comparator {
    if parts.len() >= 3 || parts.is_empty() {
        Comparator {
            operator: Operator::LessOrEqual,
            version: padded(parts),
        }
    } else {
        Comparator {
            operator: Operator::Less,
            version: bump(parts, parts.len() - 1),
        }
    }
}

/// Returns a version with one part raised and the parts after it set to 0: `bump([8, 2], 0)`
/// is 9.0.0.
///
/// * `parts` - the numbers given.
/// * `index` - the part to raise.
fn bump(parts: &[u64], index: usize) -> [u64; 3] {
    let mut version = [0; 3];
    for (position, part) in parts.iter().enumerate().take(3) {
        if position < index {
            version[position] = *part;
        }
    }
    if index < 3 {
        version[index] = parts.get(index).copied().unwrap_or(0).saturating_add(1);
    }
    version
}

/// Returns a version as three numbers, the missing ones 0.
///
/// * `parts` - the numbers given.
fn padded(parts: &[u64]) -> [u64; 3] {
    let mut version = [0; 3];
    for (position, part) in parts.iter().enumerate().take(3) {
        version[position] = *part;
    }
    version
}

/// Reads the numbers of a version: "v20.11.0" is [20, 11, 0], "8.*" is [8], "8.4.0RC1" is
/// [8, 4, 0].
///
/// * `text` - the version.
///
/// Returns the numbers before the first wildcard, or `None` when it is not a version.
fn version_parts(text: &str) -> Option<Vec<u64>> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let text = text.split(['-', '+']).next().unwrap_or_default();
    if text.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in text.split('.') {
        if matches!(part, "*" | "x" | "X") {
            break;
        }
        let digits: String = part
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            return None;
        }
        parts.push(digits.parse::<u64>().ok()?);
        if digits.len() != part.len() {
            // "0RC1": the rest is a pre-release mark.
            break;
        }
    }
    if parts.len() > 3 {
        parts.truncate(3);
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn composer(text: &str) -> VersionRange {
        VersionRange::parse(text, Dialect::Composer).unwrap()
    }

    fn npm(text: &str) -> VersionRange {
        VersionRange::parse(text, Dialect::Npm).unwrap()
    }

    #[test]
    fn composer_constraints_are_read_as_composer_reads_them() {
        let caret = composer("^8.2");
        assert!(caret.allows("8.2.0"));
        assert!(caret.allows("8.5.1"));
        assert!(!caret.allows("8.1.30"));
        assert!(!caret.allows("9.0.0"));
        let tilde = composer("~8.2");
        assert!(tilde.allows("8.4.1"));
        assert!(!tilde.allows("9.0.0"));
        let tilde_patch = composer("~8.2.10");
        assert!(tilde_patch.allows("8.2.29"));
        assert!(!tilde_patch.allows("8.3.0"));
        assert!(!tilde_patch.allows("8.2.9"));
        let either = composer("^7.4|^8.0");
        assert!(either.allows("7.4.33"));
        assert!(either.allows("8.3.0"));
        assert!(!either.allows("7.3.0"));
        let either = composer("^7.4 || ^8.0");
        assert!(either.allows("8.4.0"));
        let between = composer(">=8.1 <8.4");
        assert!(between.allows("8.3.30"));
        assert!(!between.allows("8.4.0"));
        let comma = composer(">=8.1,<8.4");
        assert!(!comma.allows("8.0.30"));
        assert!(comma.allows("8.1.0"));
        let spaced = composer(">= 8.2");
        assert!(spaced.allows("8.2.1"));
        let wildcard = composer("8.2.*");
        assert!(wildcard.allows("8.2.29"));
        assert!(!wildcard.allows("8.3.0"));
        assert!(composer("*").allows("5.6.0"));
        assert!(composer("^8.2@dev").allows("8.4.0"));
        let hyphen = composer("8.1 - 8.3");
        assert!(hyphen.allows("8.3.30"));
        assert!(!hyphen.allows("8.4.0"));
        assert!(composer("<=8.3").allows("8.3.0"));
        assert!(!composer("<=8.3").allows("8.3.1"));
        assert!(composer(">8.1").allows("8.1.1"));
        assert!(VersionRange::parse("^abc", Dialect::Composer).is_err());
    }

    #[test]
    fn npm_ranges_are_read_as_npm_reads_them() {
        assert!(npm(">=18.17.0").allows("20.0.0"));
        assert!(!npm(">=18.17.0").allows("18.16.1"));
        assert!(npm("20.x").allows("20.19.5"));
        assert!(!npm("20.x").allows("22.0.0"));
        assert!(npm("^20.11").allows("20.19.0"));
        assert!(!npm("^20.11").allows("21.0.0"));
        assert!(npm("~20.11").allows("20.11.9"));
        assert!(!npm("~20.11").allows("20.12.0"));
        assert!(npm("^0.2.3").allows("0.2.9"));
        assert!(!npm("^0.2.3").allows("0.3.0"));
        assert!(npm("20 || 22").allows("22.1.0"));
        assert!(!npm("20 || 22").allows("21.0.0"));
        assert!(npm(">=18 <21").allows("20.0.0"));
        assert!(!npm(">=18 <21").allows("21.0.0"));
        assert!(npm(">1.2").allows("1.3.0"));
        assert!(!npm(">1.2").allows("1.2.5"));
        assert!(npm("<=20").allows("20.9.0"));
        assert!(npm("v20.11.0").allows("20.11.0"));
        assert!(!npm("v20.11.0").allows("20.11.1"));
        assert!(npm("18 - 20").allows("20.5.0"));
    }

    #[test]
    fn lines_and_lts_take_every_build_of_the_line() {
        let line = VersionRange::line("8.3").unwrap();
        assert!(line.allows("8.3.30"));
        assert!(!line.allows("8.4.0"));
        assert!(VersionRange::line("v20").unwrap().allows("20.19.5"));
        assert!(VersionRange::line("8.3.30").unwrap().allows("8.3.30"));
        assert!(!VersionRange::line("8.3.30").unwrap().allows("8.3.29"));
        assert!(VersionRange::line("lts/*").is_err());
        assert!(VersionRange::lts().allows("22.1.0"));
        assert!(!VersionRange::lts().allows("23.1.0"));
        assert!(VersionRange::any().allows("1.0.0"));
        assert!(VersionRange::line("8.4").unwrap().allows("8.4.0RC1"));
        assert_eq!(range_floor("^7.2 || ^8.0"), "7.2");
        assert_eq!(range_floor(">=18.17.0"), "18.17.0");
        assert_eq!(range_floor("*"), "");
    }
}
