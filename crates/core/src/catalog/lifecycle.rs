//! The last day of support of each release series of PHP, Node.js and MongoDB, from
//! `assets/lifecycle.json` (compiled into the exe), and today's date to compare it with
//! (roadmap milestone 36). A release is end of life once today is past its series' last day;
//! a series the file does not list has no known last day and shows no mark.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

use super::ComponentKind;

/// The built-in end-of-life tables, compiled into the exe.
const BUILT_IN: &str = include_str!("../../../../assets/lifecycle.json");

/// The schema number this PenDevo reads. A file with another number gives no dates.
pub const SCHEMA: u32 = 1;

/// The file `assets/lifecycle.json`.
#[derive(Debug, Default, Deserialize)]
struct LifecycleFile {
    schema: u32,
    #[serde(default)]
    php: Table,
    #[serde(default)]
    node: Table,
    #[serde(default)]
    mongodb: Table,
}

/// The series of one component and their last day of support. The file also names the page
/// the dates come from (`source`), for people and the catalog workflow.
#[derive(Debug, Default, Deserialize)]
struct Table {
    /// Series ("8.2" for PHP and MongoDB, "20" for Node.js) and their last day, "YYYY-MM-DD".
    #[serde(default)]
    last_day: BTreeMap<String, String>,
}

/// Returns the parsed tables, read once. A broken file gives no dates, so no mark is shown,
/// never a wrong one; a unit test keeps the built-in file valid.
fn tables() -> &'static LifecycleFile {
    static TABLES: OnceLock<LifecycleFile> = OnceLock::new();
    TABLES.get_or_init(|| match serde_json::from_str::<LifecycleFile>(BUILT_IN) {
        Ok(file) if file.schema == SCHEMA => file,
        _ => LifecycleFile::default(),
    })
}

/// Returns the series a version belongs to in the tables: "8.2" of PHP "8.2.29" and MongoDB
/// "8.2.12", "20" of Node.js "20.20.2".
///
/// * `kind` - the component.
/// * `version` - the release's version.
fn series_key(kind: ComponentKind, version: &str) -> String {
    match kind {
        ComponentKind::Node => version.split('.').next().unwrap_or_default().to_owned(),
        _ => crate::builds::series(version),
    }
}

/// Returns the last day of support of a release's series from the built-in tables.
///
/// * `kind` - the component; only PHP, Node.js and MongoDB have a table.
/// * `version` - the release's version.
///
/// Returns the day as "YYYY-MM-DD", or `None` when the component or the series is not listed.
pub fn last_day(kind: ComponentKind, version: &str) -> Option<&'static str> {
    let tables = tables();
    let table = match kind {
        ComponentKind::Php => &tables.php,
        ComponentKind::Node => &tables.node,
        ComponentKind::Mongodb => &tables.mongodb,
        _ => return None,
    };
    table
        .last_day
        .get(&series_key(kind, version))
        .map(String::as_str)
}

/// Returns whether a day is past a last day of support. Both are "YYYY-MM-DD", so they compare
/// as text.
///
/// * `today` - today's date.
/// * `last_day` - the last day of support.
pub fn is_past(today: &str, last_day: &str) -> bool {
    today > last_day
}

/// Returns today's date (UTC) as "YYYY-MM-DD", for the end-of-life marks.
pub fn today() -> String {
    super::refresh::date_from_unix(crate::clock::now_ms() / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in file reads, has the schema this PenDevo knows, and every date is a
    /// "YYYY-MM-DD" day.
    #[test]
    fn the_built_in_file_is_valid() {
        let file: LifecycleFile = serde_json::from_str(BUILT_IN).unwrap();
        assert_eq!(file.schema, SCHEMA);
        for table in [&file.php, &file.node, &file.mongodb] {
            assert!(!table.last_day.is_empty());
            for (series, day) in &table.last_day {
                let parts: Vec<&str> = day.split('-').collect();
                let valid = parts.len() == 3
                    && parts[0].len() == 4
                    && parts[1].len() == 2
                    && parts[2].len() == 2
                    && parts
                        .iter()
                        .all(|part| part.chars().all(|c| c.is_ascii_digit()));
                assert!(valid, "{series}: {day}");
            }
        }
    }

    #[test]
    fn each_component_finds_its_series() {
        assert_eq!(last_day(ComponentKind::Php, "8.2.29"), Some("2026-12-31"));
        assert_eq!(last_day(ComponentKind::Node, "20.20.2"), Some("2026-04-30"));
        assert_eq!(
            last_day(ComponentKind::Mongodb, "8.2.12"),
            Some("2026-07-31")
        );
        assert_eq!(
            last_day(ComponentKind::Php, "9.0.1"),
            None,
            "a new series has no date"
        );
        assert_eq!(last_day(ComponentKind::Bun, "1.3.2"), None);
        assert!(!is_past("2026-12-31", "2026-12-31"));
        assert!(is_past("2027-01-01", "2026-12-31"));
        assert_eq!(today().len(), 10);
    }
}
