//! The end-of-life tables of `assets/lifecycle.json`: PHP from php.net's supported versions
//! and end-of-life pages, Node.js from its release schedule, MongoDB from its lifecycle page. A
//! listed series gets the page's date; a new series is added when it is newer than the oldest
//! one in the table (the tables start where PenDevo's builds start).

use std::sync::LazyLock;

use pendevo_core::catalog::compare_versions;
use regex::Regex;

use crate::json::{self, Json};
use crate::net::Net;
use crate::patterns::pattern;
use crate::report::Report;

/// The file, relative to the repository.
pub const FILE: &str = "assets/lifecycle.json";
/// php.net's supported versions page.
pub const PHP_SUPPORTED: &str = "https://www.php.net/supported-versions.php";
/// php.net's end-of-life page.
pub const PHP_EOL: &str = "https://www.php.net/eol.php";
/// Node.js's release schedule.
pub const NODE_SCHEDULE: &str =
    "https://raw.githubusercontent.com/nodejs/Release/main/schedule.json";
/// MongoDB's lifecycle page.
pub const MONGODB_LIFECYCLE: &str = "https://www.mongodb.com/legal/support-policy/lifecycles";

/// Returns the month number of an English month name or its first three letters.
///
/// * `name` - "Dec", "December".
fn month_number(name: &str) -> Option<u32> {
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let start = name.get(..3)?.to_ascii_lowercase();
    let index = months.iter().position(|month| *month == start)?;
    u32::try_from(index + 1).ok()
}

/// Turns a day, a month name and a year into "YYYY-MM-DD".
fn iso_day(day: &str, month: &str, year: &str) -> Option<String> {
    let day: u32 = day.parse().ok()?;
    let year: u32 = year.parse().ok()?;
    let month = month_number(month)?;
    if !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

static PHP_SUPPORTED_ROW: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"downloads\.php\?version=(\d+\.\d+)""#));
static PHP_DAY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"<td>\s*(\d{1,2}) ([A-Za-z]{3}) (\d{4})\s*</td>"));
static PHP_EOL_ROW: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"<td>\s*(\d+\.\d+)\s*</td>\s*<td>\s*(\d{1,2}) ([A-Za-z]{3}) (\d{4})")
});

/// Reads php.net's supported versions page: each branch and its "Security Support Until" day,
/// the third date of its row.
///
/// * `html` - the page.
pub fn parse_php_supported(html: &str) -> Result<Vec<(String, String)>, String> {
    let mut found = Vec::new();
    for row in html.split("<tr").skip(1) {
        let Some(series) = PHP_SUPPORTED_ROW.captures(row) else {
            continue;
        };
        let days: Vec<String> = PHP_DAY
            .captures_iter(row)
            .filter_map(|captures| iso_day(&captures[1], &captures[2], &captures[3]))
            .collect();
        if let Some(day) = days.get(2) {
            found.push((series[1].to_owned(), day.clone()));
        }
    }
    if found.is_empty() {
        return Err("php.net's supported versions page has no branch table any more".to_owned());
    }
    Ok(found)
}

/// Reads php.net's end-of-life page: each branch and the day its support ended.
///
/// * `html` - the page.
pub fn parse_php_eol(html: &str) -> Result<Vec<(String, String)>, String> {
    let found: Vec<(String, String)> = PHP_EOL_ROW
        .captures_iter(html)
        .filter_map(|captures| {
            iso_day(&captures[2], &captures[3], &captures[4])
                .map(|day| (captures[1].to_owned(), day))
        })
        .collect();
    if found.is_empty() {
        return Err("php.net's end-of-life page has no branch table any more".to_owned());
    }
    Ok(found)
}

/// Reads Node.js's `schedule.json`: each major version ("22") and its end day. The 0.x lines
/// are left out.
///
/// * `json` - the file.
pub fn parse_node_schedule(json: &str) -> Result<Vec<(String, String)>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("schedule.json: {error}"))?;
    let map = value
        .as_object()
        .ok_or("schedule.json is not a JSON object")?;
    let mut found = Vec::new();
    for (name, line) in map {
        let Some(major) = name.strip_prefix('v') else {
            continue;
        };
        if major.parse::<u32>().is_err() {
            continue;
        }
        if let Some(end) = line.get("end").and_then(serde_json::Value::as_str) {
            found.push((major.to_owned(), end.to_owned()));
        }
    }
    if found.is_empty() {
        return Err("schedule.json lists no Node.js line any more".to_owned());
    }
    Ok(found)
}

static TAG: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?s)<script.*?</script>|<style.*?</style>|<[^>]*>"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+"));
static MONGODB_ROW: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"MongoDB (\d+\.\d+) [A-Za-z]+ \d{4} ([A-Za-z]+) (\d{1,2}), (\d{4})"));

/// Reads MongoDB's lifecycle page: the "MongoDB Server" table of Enterprise Advanced, each
/// series and its end-of-life day (series still "TBD" are left out).
///
/// * `html` - the page.
pub fn parse_mongodb_lifecycle(html: &str) -> Result<Vec<(String, String)>, String> {
    let text = TAG.replace_all(html, " ");
    let text = SPACES.replace_all(&text, " ");
    let heading = "MongoDB Server Release Release Date End of Life Date";
    let start = text
        .find("MongoDB Enterprise Advanced")
        .and_then(|section| text[section..].find(heading).map(|offset| section + offset + heading.len()))
        .ok_or("MongoDB's lifecycle page has no MongoDB Server table under Enterprise Advanced any more")?;
    let table = &text[start..];
    let end = table.find("View support policy").unwrap_or(table.len());
    let table = &table[..end];
    let found: Vec<(String, String)> = MONGODB_ROW
        .captures_iter(table)
        .filter_map(|captures| {
            iso_day(&captures[3], &captures[2], &captures[4])
                .map(|day| (captures[1].to_owned(), day))
        })
        .collect();
    if found.is_empty() {
        return Err("MongoDB's lifecycle page lists no MongoDB Server series any more".to_owned());
    }
    Ok(found)
}

/// Puts the found days into one table: listed series get the found day, new series newer
/// than the table's oldest are added in version order.
///
/// * `table` - the `last_day` object.
/// * `found` - (series, day) from the page.
/// * `name` - the component, for the summary ("PHP").
/// * `report` - where changes go.
pub fn merge_table(table: &mut Json, found: &[(String, String)], name: &str, report: &mut Report) {
    let Json::Object(fields) = table else {
        return;
    };
    let oldest = fields
        .iter()
        .map(|(series, _)| series.clone())
        .min_by(|first, second| compare_versions(first, second));
    for (series, day) in found {
        if let Some((_, value)) = fields.iter_mut().find(|(known, _)| known == series) {
            let before = value.as_str().unwrap_or_default().to_owned();
            if before != *day {
                report.changed(FILE, format!("{name} {series}: {before} -> {day}"));
                *value = Json::text(day);
            }
            continue;
        }
        let newer = match &oldest {
            Some(oldest) => compare_versions(series, oldest).is_gt(),
            None => true,
        };
        if !newer {
            continue;
        }
        let place = fields
            .iter()
            .position(|(known, _)| compare_versions(known, series).is_gt())
            .unwrap_or(fields.len());
        fields.insert(place, (series.clone(), Json::text(day)));
        report.added(FILE, format!("{name} {series}: {day}"));
    }
}

/// Returns the `last_day` table of one component, to change it.
fn table_mut<'a>(document: &'a mut Json, key: &str) -> Option<&'a mut Json> {
    document.get_mut(key)?.get_mut("last_day")
}

/// Reads every page and updates the tables; a page that cannot be read is an error.
///
/// * `net` - the network.
/// * `document` - `assets/lifecycle.json`.
/// * `report` - where changes and errors go.
pub fn update(net: &Net, document: &mut Json, report: &mut Report) {
    eprintln!("checking end-of-life dates");
    let php = net
        .text(PHP_SUPPORTED)
        .and_then(|html| parse_php_supported(&html))
        .and_then(|mut supported| {
            let ended = parse_php_eol(&net.text(PHP_EOL)?)?;
            for (series, day) in ended {
                if !supported.iter().any(|(known, _)| *known == series) {
                    supported.push((series, day));
                }
            }
            Ok(supported)
        });
    let node = net
        .text(NODE_SCHEDULE)
        .and_then(|json| parse_node_schedule(&json));
    let mongodb = net
        .text(MONGODB_LIFECYCLE)
        .and_then(|html| parse_mongodb_lifecycle(&html));
    for (key, name, result) in [
        ("php", "PHP", php),
        ("node", "Node.js", node),
        ("mongodb", "MongoDB", mongodb),
    ] {
        match (result, table_mut(document, key)) {
            (Ok(found), Some(table)) => merge_table(table, &found, name, report),
            (Ok(_), None) => report.error(format!("{FILE} has no {key}.last_day table")),
            (Err(message), _) => report.error(format!("{name} end-of-life dates: {message}")),
        }
    }
}

/// Returns the last day of a series from the tables as they are now.
///
/// * `document` - `assets/lifecycle.json`.
/// * `key` - "php", "node" or "mongodb".
/// * `series` - "8.2", "22".
pub fn last_day(document: &Json, key: &str, series: &str) -> Option<String> {
    document
        .get(key)?
        .get("last_day")?
        .get(series)?
        .as_str()
        .map(str::to_owned)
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

    const SUPPORTED: &str = include_str!("../samples/php-supported-versions.html");
    const EOL: &str = include_str!("../samples/php-eol.html");
    const SCHEDULE: &str = include_str!("../samples/node-schedule.json");
    const MONGODB: &str = include_str!("../samples/mongodb-lifecycles.html");

    #[test]
    fn php_net_gives_the_security_support_day_of_each_branch() {
        let supported = parse_php_supported(SUPPORTED).unwrap();
        assert!(
            supported.contains(&("8.2".to_owned(), "2026-12-31".to_owned())),
            "{supported:?}"
        );
        assert!(
            supported.contains(&("8.4".to_owned(), "2028-12-31".to_owned())),
            "{supported:?}"
        );
        let ended = parse_php_eol(EOL).unwrap();
        assert!(
            ended.contains(&("8.1".to_owned(), "2025-12-31".to_owned())),
            "{ended:?}"
        );
        assert!(
            ended.contains(&("7.0".to_owned(), "2019-01-10".to_owned())),
            "{ended:?}"
        );
        assert!(
            ended.contains(&("5.6".to_owned(), "2018-12-31".to_owned())),
            "{ended:?}"
        );
        assert!(parse_php_supported("<table></table>").is_err());
        assert!(parse_php_eol("<table></table>").is_err());
    }

    #[test]
    fn node_gives_the_end_of_each_major() {
        let lines = parse_node_schedule(SCHEDULE).unwrap();
        assert!(
            lines.contains(&("22".to_owned(), "2027-04-30".to_owned())),
            "{lines:?}"
        );
        assert!(
            !lines.iter().any(|(major, _)| major.starts_with('0')),
            "{lines:?}"
        );
        assert!(parse_node_schedule("{}").is_err());
    }

    #[test]
    fn mongodb_gives_the_server_series_of_enterprise_advanced() {
        let series = parse_mongodb_lifecycle(MONGODB).unwrap();
        assert!(
            series.contains(&("8.2".to_owned(), "2026-07-31".to_owned())),
            "{series:?}"
        );
        assert!(
            series.contains(&("4.4".to_owned(), "2024-02-29".to_owned())),
            "{series:?}"
        );
        assert!(
            series.contains(&("9.0".to_owned(), "2031-10-31".to_owned())),
            "{series:?}"
        );
        // The Atlas tables list 8.0 with other days; only the server table counts.
        assert!(
            series.contains(&("8.0".to_owned(), "2029-10-31".to_owned())),
            "{series:?}"
        );
        assert!(!series.iter().any(|(name, _)| name == "1.14"), "{series:?}");
        assert!(parse_mongodb_lifecycle("<html>Software Lifecycle</html>").is_err());
    }

    #[test]
    fn a_table_takes_new_days_and_newer_series_in_order() {
        let mut table =
            json::parse(r#"{"5.6": "2018-12-31", "8.2": "2026-12-31", "8.6": "2030-12-31"}"#)
                .unwrap();
        let mut report = Report::default();
        let found = vec![
            ("5.5".to_owned(), "2016-07-21".to_owned()),
            ("8.2".to_owned(), "2026-12-31".to_owned()),
            ("8.6".to_owned(), "2031-12-31".to_owned()),
            ("8.4".to_owned(), "2028-12-31".to_owned()),
            ("10.0".to_owned(), "2035-12-31".to_owned()),
        ];
        merge_table(&mut table, &found, "PHP", &mut report);
        assert_eq!(
            serde_json::to_string(&table).unwrap(),
            r#"{"5.6":"2018-12-31","8.2":"2026-12-31","8.4":"2028-12-31","8.6":"2031-12-31","10.0":"2035-12-31"}"#
        );
        assert_eq!(report.changes.len(), 3, "{:?}", report.changes);
    }

    #[test]
    fn month_names_become_numbers() {
        assert_eq!(iso_day("6", "Dec", "2021").as_deref(), Some("2021-12-06"));
        assert_eq!(
            iso_day("29", "February", "2024").as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(iso_day("1", "Foo", "2024"), None);
    }
}
