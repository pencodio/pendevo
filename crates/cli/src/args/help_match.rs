//! The help and the parser agree (roadmap 42.10): every option the parser accepts for a
//! command is in that command's help, and every option a command's help lists is accepted.
//!
//! The options the parser knows are read from the parser's own source, so a new option cannot
//! be added without these tests seeing it.

use super::takes_value;
use super::test_support::read;
use crate::help::TOPICS;
use crate::help_json::{OptionDoc, TOOLS, command_doc, general_options};

/// The parser's source files, whose string literals name every option it reads.
const SOURCES: [&str; 7] = [
    include_str!("mod.rs"),
    include_str!("components.rs"),
    include_str!("db.rs"),
    include_str!("exec.rs"),
    include_str!("project.rs"),
    include_str!("share.rs"),
    include_str!("update.rs"),
];

/// Options every command takes, which the general help documents once.
const EVERYWHERE: [&str; 3] = ["--json", "--help", "-h"];

/// Returns whether a string literal is an option word: `--name` or `-x`.
///
/// * `text` - the literal's text.
fn is_option_word(text: &str) -> bool {
    let body = match text.strip_prefix("--") {
        Some(body) => body,
        None => match text.strip_prefix('-') {
            Some(body) if body.len() == 1 => body,
            _ => return false,
        },
    };
    !body.is_empty()
        && body.starts_with(|character: char| character.is_ascii_lowercase())
        && body
            .chars()
            .all(|character| character.is_ascii_lowercase() || character == '-')
}

/// Returns the string literals of Rust code, with their escapes left as written.
///
/// * `code` - the code.
fn string_literals(code: &str) -> Vec<String> {
    let characters: Vec<char> = code.chars().collect();
    let mut literals = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        match characters[index] {
            '"' => {
                let mut literal = String::new();
                index += 1;
                while index < characters.len() && characters[index] != '"' {
                    if characters[index] == '\\' {
                        literal.push(characters[index]);
                        index += 1;
                    }
                    if let Some(character) = characters.get(index) {
                        literal.push(*character);
                    }
                    index += 1;
                }
                literals.push(literal);
            }
            // A character literal: '"', '\'' or '-'; a lifetime has no closing quote.
            '\'' if characters.get(index + 1) == Some(&'\\') => index += 3,
            '\'' if characters.get(index + 2) == Some(&'\'') => index += 2,
            '/' if characters.get(index + 1) == Some(&'/') => {
                while index < characters.len() && characters[index] != '\n' {
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    literals
}

/// Returns every option the parser reads, from the string literals of its code (its tests
/// left out: they write wrong options on purpose).
fn parser_options() -> Vec<String> {
    let mut options: Vec<String> = Vec::new();
    for source in SOURCES {
        let code = match source.find("mod tests {") {
            Some(end) => &source[..end],
            None => source,
        };
        for literal in string_literals(code) {
            if is_option_word(&literal) && !options.contains(&literal) {
                options.push(literal);
            }
        }
    }
    options
}

/// Returns command lines of a topic that the parser takes as they are, one per form.
///
/// * `topic` - the help topic.
fn base_lines(topic: &str) -> Vec<String> {
    let lines: &[&str] = match topic {
        "poweroff" => &["poweroff --yes"],
        "delete" => &["delete --yes"],
        "share" => &["share --yes", "share --stop"],
        "exec" => &["exec"],
        "db list" => &["db list"],
        "db create" => &["db create shop"],
        "db drop" => &["db drop shop --yes"],
        "db backup" => &["db backup shop"],
        "db backups" => &["db backups", "db backups --delete old.sql.gz --yes"],
        "db restore" => &["db restore shop --latest --yes"],
        "db import" => &[
            "db import shop dump.sql --yes",
            "db import shop dump.sql --append",
        ],
        "db export" => &["db export shop dump.sql.gz"],
        "components install" => &["components install node 24"],
        "ext" => &["ext", "ext enable intl"],
        "update" => &["update", "update --check", "update --yes"],
        _ => &[],
    };
    if lines.is_empty() {
        return vec![topic.to_owned()];
    }
    lines.iter().map(|line| (*line).to_owned()).collect()
}

/// Returns a base line with an option added where the command reads it.
///
/// * `topic` - the help topic.
/// * `base` - the base line.
/// * `option` - the option, with its value when it takes one.
fn with_option(topic: &str, base: &str, option: &str) -> String {
    if topic == "exec" {
        return format!("exec {option} -- php -v");
    }
    if TOOLS.contains(&topic) {
        return format!("{option} {topic} -v");
    }
    format!("{base} {option}")
}

/// Returns an option with a value the parser takes, when it takes one.
///
/// * `option` - the option.
fn option_with_value(option: &str) -> String {
    if !takes_value(option) {
        return option.to_owned();
    }
    let value = match option {
        "--timeout" | "--tail" => "30",
        "--port" => "8085",
        "--start-on-open" => "on",
        "--url-rewriting" => "auto",
        "--web-server" => "nginx",
        "--js" => "node",
        "--vite" => "react",
        "--template" => "laravel",
        "--start-with" => "none",
        "--php" => "8.3",
        "--node" => "22",
        "--bun" => "1.3",
        _ => "value",
    };
    format!("{option} {value}")
}

/// Returns whether the parser takes an option on a topic's line: the line parses, or its error
/// is about something else than the option not going with the command.
///
/// * `topic` - the help topic.
/// * `option` - the option.
fn accepted(topic: &str, option: &str) -> bool {
    let typed = option_with_value(option);
    base_lines(topic).iter().any(|base| {
        let line = with_option(topic, base, &typed);
        match read(&line) {
            Ok(_) => true,
            Err(error) => ![
                "Unknown option",
                "does not go with",
                "works only with",
                "work only with",
                "do not go with",
            ]
            .iter()
            .any(|refusal| error.message.contains(refusal)),
        }
    })
}

/// Returns whether a command's help lists an option, by name or by an alias; an alias the
/// general help gives (`-y` of `--yes`) counts for every command that lists the option.
///
/// * `options` - the command's options.
/// * `general` - the general help's options.
/// * `option` - the option.
fn documented(options: &[OptionDoc], general: &[OptionDoc], option: &str) -> bool {
    let listed = |name: &str| {
        options
            .iter()
            .any(|doc| doc.name == name || doc.aliases.iter().any(|alias| alias == name))
    };
    listed(option)
        || general
            .iter()
            .any(|doc| doc.aliases.iter().any(|alias| alias == option) && listed(&doc.name))
}

/// Returns the topics whose lines are read as a command (not a group's or the help's).
fn command_topics() -> Vec<&'static str> {
    TOPICS
        .iter()
        .copied()
        .filter(|topic| !["ai", "help", "db", "components"].contains(topic))
        .collect()
}

#[test]
fn every_option_the_parser_accepts_is_in_the_help_of_that_command() {
    let options = parser_options();
    // The reader of the source sees the options of every part of the parser.
    for known in [
        "--timeout",
        "--tail",
        "--no-user",
        "--keep-site-address",
        "--quick",
        "-y",
    ] {
        assert!(
            options.iter().any(|option| option == known),
            "{known}: {options:?}"
        );
    }
    let general = general_options();
    let mut missing: Vec<String> = Vec::new();
    for topic in command_topics() {
        let doc = command_doc(topic);
        for option in &options {
            if EVERYWHERE.contains(&option.as_str()) || !accepted(topic, option) {
                continue;
            }
            if !documented(&doc.options, &general, option) {
                missing.push(format!("{topic}: {option}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "accepted but not in the help:\n{}",
        missing.join("\n")
    );
}

#[test]
fn every_option_in_the_help_is_accepted_by_its_command() {
    let general = general_options();
    let mut refused: Vec<String> = Vec::new();
    for topic in command_topics() {
        for option in command_doc(topic).options {
            for name in std::iter::once(&option.name).chain(option.aliases.iter()) {
                if !EVERYWHERE.contains(&name.as_str()) && !accepted(topic, name) {
                    refused.push(format!("{topic}: {name}"));
                }
            }
        }
    }
    for option in &general {
        for name in std::iter::once(&option.name).chain(option.aliases.iter()) {
            let somewhere = EVERYWHERE.contains(&name.as_str())
                || command_topics().iter().any(|topic| accepted(topic, name));
            if !somewhere {
                refused.push(format!("general help: {name}"));
            }
        }
    }
    assert!(
        refused.is_empty(),
        "in the help but refused:\n{}",
        refused.join("\n")
    );
}
