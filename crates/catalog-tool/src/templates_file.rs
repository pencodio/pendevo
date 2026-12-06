//! The Node.js ranges of `assets/templates.json`: `engines.node` of the newest `next`,
//! `nuxt` and `vite` packages on the npm registry.

use crate::json::{self, Json};
use crate::net::Net;
use crate::report::Report;

/// The file, relative to the repository.
pub const FILE: &str = "assets/templates.json";

/// The packages read, as the file names them.
pub const PACKAGES: [&str; 3] = ["next", "nuxt", "vite"];

/// Reads `engines.node` from a package's newest version document
/// (`registry.npmjs.org/<name>/latest`).
///
/// * `json` - the document.
pub fn parse_engines(json: &str) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("not JSON: {error}"))?;
    value
        .get("engines")
        .and_then(|engines| engines.get("node"))
        .and_then(serde_json::Value::as_str)
        .map(|range| range.trim().to_owned())
        .filter(|range| !range.is_empty())
        .ok_or_else(|| "the package's newest version has no engines.node".to_owned())
}

/// Puts one package's range into the file and notes a change.
///
/// * `document` - the file.
/// * `package` - "next".
/// * `range` - the range npm gives.
/// * `report` - where changes go.
pub fn set_range(document: &mut Json, package: &str, range: &str, report: &mut Report) {
    let Some(engines) = document.get_mut("node_engines") else {
        report.error(format!("{FILE} has no node_engines"));
        return;
    };
    match engines.get(package).and_then(Json::as_str) {
        Some(before) if before == range => {}
        Some(before) => {
            report.changed(FILE, format!("{package}: engines.node {before} -> {range}"));
            engines.set(package, Json::text(range));
        }
        None => {
            report.added(FILE, format!("{package}: engines.node {range}"));
            engines.set(package, Json::text(range));
        }
    }
}

/// Reads the three packages and updates the file; a package that cannot be read is an error.
///
/// * `net` - the network.
/// * `document` - the file.
/// * `report` - where changes and errors go.
pub fn update(net: &Net, document: &mut Json, report: &mut Report) {
    eprintln!("checking template Node.js ranges");
    for package in PACKAGES {
        let url = format!("https://registry.npmjs.org/{package}/latest");
        match net.text(&url).and_then(|text| parse_engines(&text)) {
            Ok(range) => set_range(document, package, &range, report),
            Err(message) => report.error(format!("npm package {package}: {message}")),
        }
    }
}

/// Reads the file's text.
///
/// * `text` - the file.
pub fn parse(text: &str) -> Result<Json, String> {
    json::parse(text).map_err(|error| format!("{FILE}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEXT: &str = include_str!("../samples/npm-next-latest.json");

    #[test]
    fn engines_node_is_read_and_a_change_is_noted() {
        let range = parse_engines(NEXT).unwrap();
        assert_eq!(range, ">=20.9.0");
        assert!(parse_engines(r#"{"name": "x"}"#).is_err());
        let mut document = json::parse(r#"{"schema": 1, "node_engines": {"next": ">=20.9.0", "vite": "^20.19.0 || >=22.12.0"}}"#).unwrap();
        let mut report = Report::default();
        set_range(&mut document, "next", ">=20.9.0", &mut report);
        assert!(report.changes.is_empty());
        set_range(&mut document, "vite", ">=22.12.0", &mut report);
        assert_eq!(
            report.changes[0].text,
            "vite: engines.node ^20.19.0 || >=22.12.0 -> >=22.12.0"
        );
        assert_eq!(
            document
                .get("node_engines")
                .unwrap()
                .get("vite")
                .unwrap()
                .as_str(),
            Some(">=22.12.0")
        );
    }
}
