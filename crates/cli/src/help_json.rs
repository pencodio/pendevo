//! `pendevo help --json` (roadmap 22.14): every command with its arguments, options, examples
//! and the fields of its `--json` result, in one JSON document, so an AI tool reads the whole
//! command map in one call.
//!
//! The document is read from the text help in [`crate::output`], so the two cannot differ: a
//! command's `Usage:` lines, its option lines (`  --tail N        meaning`), its
//! `--json result:` block, its `Next:` and `AI tools:` lines and its examples.

use serde::Serialize;
use serde_json::{Value, json};

use crate::help::{AI_HELP, HELP, TOPICS, command_help};

/// The groups whose commands have their own help (`pendevo help db create`).
const GROUPS: [&str; 2] = ["db", "components"];

/// One command as `pendevo help --json` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandDoc {
    /// The command's words, as typed after `pendevo`: `start`, `db create`.
    pub command: String,
    /// What it does.
    pub summary: String,
    /// The ways to write it, one per form.
    pub usage: Vec<String>,
    /// The names and words it takes, in usage order.
    pub arguments: Vec<ArgumentDoc>,
    /// Its options, as the help lists them.
    pub options: Vec<OptionDoc>,
    /// The first usage form needs `--yes`: nothing happens without it (an option's
    /// `needs_yes` covers the cases where only that option needs it).
    pub needs_yes: bool,
    /// The shape of the `--json` result and what its fields mean; `None` when the command
    /// prints the output of another program (exec and the tools).
    pub result: Option<String>,
    /// Every field name the result shape names, in order.
    pub result_fields: Vec<String>,
    /// Notes on the usage: which project is used without a name, and the like.
    pub notes: Option<String>,
    /// What to run next.
    pub next: Option<String>,
    /// The rules for AI tools about this command.
    pub ai_tools: Option<String>,
    /// Command lines to copy.
    pub examples: Vec<String>,
    /// The commands of a group (`db`, `components`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subcommands: Vec<String>,
}

/// A name or word a command takes, such as `project` in `describe [project]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArgumentDoc {
    pub name: String,
    pub required: bool,
    /// It can be given more than once (`[component ...]`).
    pub repeated: bool,
    /// What it is, when the help has a line for it.
    pub meaning: Option<String>,
}

/// An option a command takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OptionDoc {
    /// The long form: `--tail`.
    pub name: String,
    /// Other forms: `-f` for `--follow`.
    pub aliases: Vec<String>,
    /// The value it takes, as the help writes it (`N`, `K[@V]`); `None` for a switch.
    pub value: Option<String>,
    /// The value used without it, when the help names one.
    pub default: Option<String>,
    pub meaning: String,
    /// The option does something only together with `--yes`.
    pub needs_yes: bool,
}

/// The tools, which share one help text and one entry of the map.
pub const TOOLS: [&str; 7] = ["php", "composer", "npm", "npx", "node", "bun", "bunx"];

/// What the map says about the rest of the help.
const MORE: &str = "pendevo help <command> --json gives one command's full help: its \
     arguments, the whole meaning of each option, the --json result shape, notes, the next \
     step, rules for AI tools and examples. pendevo help ai gives the rules for an AI tool's \
     instructions.";

/// Returns the whole command map, kept short so an AI tool reads it in one call: the
/// program, the JSON envelope, the exit codes, the options shared by the commands, and each
/// command's usage, summary, `--yes` need, options and result fields. The long help of a
/// command is in [`topic_document`].
pub fn document() -> Value {
    let general = general_doc();
    let shared: Vec<String> = general
        .options
        .iter()
        .map(|option| option.name.clone())
        .collect();
    let commands: Vec<Value> = TOPICS
        .iter()
        .filter(|topic| **topic != "ai" && (!TOOLS.contains(topic) || **topic == TOOLS[0]))
        .map(|topic| compact_entry(topic, &shared))
        .collect();
    let envelope: Vec<String> = lines_after(HELP, "JSON (--json):")
        .take(2)
        .map(|line| line.trim().to_owned())
        .collect();
    let codes = exit_codes();
    let codes: Vec<Value> = codes["codes"]
        .as_array()
        .map(|codes| {
            codes
                .iter()
                .map(|code| {
                    json!({
                        "code": code["code"],
                        "meaning": short(code["meaning"].as_str().unwrap_or("")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let options: Vec<Value> = general
        .options
        .iter()
        .map(|option| compact_option(option, Meaning::Whole))
        .collect();
    json!({
        "program": "pendevo",
        "version": pendevo_core::VERSION,
        "usage": general.usage,
        "json_envelope": envelope,
        "exit_codes": codes,
        "options": options,
        "commands": commands,
        "more": MORE,
    })
}

/// Returns one command's short entry of the map; the tools' entry names all seven.
///
/// * `topic` - the command's word.
/// * `shared` - the names of the shared options, whose meaning the map gives once.
fn compact_entry(topic: &str, shared: &[String]) -> Value {
    let doc = command_doc(topic);
    let mut entry = serde_json::Map::new();
    if TOOLS.contains(&topic) {
        entry.insert("commands".to_owned(), json!(TOOLS));
    } else {
        entry.insert("command".to_owned(), json!(doc.command));
    }
    entry.insert("summary".to_owned(), json!(short(&doc.summary)));
    // Every command takes --json (the shared options say so), so the map leaves it out.
    let usage: Vec<String> = doc
        .usage
        .iter()
        .map(|form| form.replace(" [--json]", ""))
        .collect();
    entry.insert("usage".to_owned(), json!(usage));
    entry.insert("needs_yes".to_owned(), json!(doc.needs_yes));
    if !doc.options.is_empty() {
        let options: Vec<Value> = doc
            .options
            .iter()
            // --json is shared and --yes is the command's needs_yes (or an option's).
            .filter(|option| option.name != "--json" && option.name != "--yes")
            .map(|option| {
                let meaning = if shared.contains(&option.name) {
                    Meaning::Left
                } else {
                    Meaning::Short
                };
                compact_option(option, meaning)
            })
            .collect();
        if !options.is_empty() {
            entry.insert("options".to_owned(), json!(options));
        }
    }
    if !doc.result_fields.is_empty() {
        entry.insert("result_fields".to_owned(), json!(doc.result_fields));
    }
    if !doc.subcommands.is_empty() {
        entry.insert("subcommands".to_owned(), json!(doc.subcommands));
    }
    Value::Object(entry)
}

/// How much of an option's meaning the map gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meaning {
    /// All of it: the shared options, given once.
    Whole,
    /// The start, up to the first sentence end, semicolon, bracket or colon.
    Short,
    /// None: a shared option in a command, whose meaning the shared options give.
    Left,
}

/// Returns an option as the map gives it: its name, value, default and short meaning, with
/// its aliases and `--yes` need only when it has them.
///
/// * `option` - the option as read from the help.
/// * `meaning` - how much of its meaning to give.
fn compact_option(option: &OptionDoc, meaning: Meaning) -> Value {
    let mut value = serde_json::Map::new();
    value.insert("name".to_owned(), json!(option.name));
    if !option.aliases.is_empty() {
        value.insert("aliases".to_owned(), json!(option.aliases));
    }
    if let Some(text) = &option.value {
        value.insert("value".to_owned(), json!(text));
    }
    // The whole meaning names the default already.
    if let Some(default) = &option.default
        && meaning != Meaning::Whole
    {
        value.insert("default".to_owned(), json!(short(default)));
    }
    match meaning {
        Meaning::Whole => {
            value.insert("meaning".to_owned(), json!(option.meaning));
        }
        Meaning::Short => {
            value.insert("meaning".to_owned(), json!(short(&option.meaning)));
        }
        Meaning::Left => {}
    }
    if option.needs_yes {
        value.insert("needs_yes".to_owned(), json!(true));
    }
    Value::Object(value)
}

/// Returns the start of a text up to its first sentence end, semicolon, bracket or colon: the
/// short meaning the map gives.
///
/// * `text` - the whole meaning.
fn short(text: &str) -> String {
    let end = [". ", "; ", " (", ": ", ", as "]
        .iter()
        .filter_map(|stop| text.find(stop))
        .min()
        .unwrap_or(text.len());
    text[..end].trim_end_matches(['.', ',', ':']).to_owned()
}

/// Returns one command's part of the map, with its help text.
///
/// * `topic` - the command's word, as [`crate::help::help_topic`] returns it.
pub fn topic_document(topic: &str) -> Value {
    if topic == "ai" {
        return json!({ "command": "help ai", "text": AI_HELP });
    }
    let mut value = serde_json::to_value(command_doc(topic)).unwrap_or(Value::Null);
    value["text"] = Value::String(command_help(topic));
    value
}

/// Reads one command's help into its part of the map.
///
/// * `topic` - the command's word.
pub fn command_doc(topic: &str) -> CommandDoc {
    let mut doc = read_help(&command_help(topic));
    doc.command = topic.to_owned();
    if GROUPS.contains(&topic) {
        let prefix = format!("{topic} ");
        doc.subcommands = TOPICS
            .iter()
            .filter(|word| word.starts_with(&prefix))
            .map(|word| (*word).to_owned())
            .collect();
    }
    doc
}

/// Reads the general help: its summary, usage and the options shared by the commands.
fn general_doc() -> CommandDoc {
    let mut doc = read_help(HELP);
    doc.command = String::new();
    let lines: Vec<&str> = lines_after(HELP, "Options:")
        .take_while(|line| !line.trim().is_empty())
        .collect();
    let mut options = Vec::new();
    read_usage_lines(
        &lines,
        &mut Vec::new(),
        &mut options,
        &mut Vec::new(),
        &mut Vec::new(),
    );
    doc.options = options;
    doc
}

/// Returns the options the general help lists, shared by the commands.
#[cfg(test)]
pub(crate) fn general_options() -> Vec<OptionDoc> {
    general_doc().options
}

/// Returns the exit codes the general help lists, each with its meaning.
fn exit_codes() -> Value {
    let mut codes: Vec<Value> = Vec::new();
    let mut note: Vec<String> = Vec::new();
    for line in lines_after(HELP, "Exit codes:") {
        if line.trim().is_empty() {
            break;
        }
        let body = line.trim_start();
        let indent = line.len() - body.len();
        let code = body
            .split_once("  ")
            .and_then(|(code, meaning)| Some((code.parse::<u32>().ok()?, meaning)));
        if indent == 2
            && let Some((code, meaning)) = code
        {
            codes.push(json!({ "code": code, "meaning": meaning.trim() }));
        } else if indent > 2
            && note.is_empty()
            && let Some(last) = codes.last_mut()
        {
            let meaning = format!("{} {}", last["meaning"].as_str().unwrap_or(""), body);
            last["meaning"] = Value::String(meaning);
        } else {
            note.push(body.to_owned());
        }
    }
    json!({ "codes": codes, "note": note.join(" ") })
}

/// Returns the lines after the line that is exactly `title`.
///
/// * `text` - the help text.
/// * `title` - the title line.
fn lines_after<'a>(text: &'a str, title: &str) -> impl Iterator<Item = &'a str> {
    text.lines().skip_while(move |line| *line != title).skip(1)
}

/// Reads a help text: its first paragraph, its Usage block with the option lines, its
/// `--json result:` block, Next, AI tools and the examples.
///
/// * `text` - the help of one command.
fn read_help(text: &str) -> CommandDoc {
    let paragraphs = paragraphs(text);
    let summary = paragraphs
        .first()
        .map(|lines| {
            let joined = join(lines);
            match joined.split_once(": ") {
                Some((_, rest)) => rest.to_owned(),
                None => joined,
            }
        })
        .unwrap_or_default();

    let mut usage: Vec<String> = Vec::new();
    let mut options: Vec<OptionDoc> = Vec::new();
    let mut argument_lines: Vec<(String, String)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut result: Option<String> = None;
    let mut next: Vec<String> = Vec::new();
    let mut ai_tools: Vec<String> = Vec::new();
    let mut examples: Vec<String> = Vec::new();

    for lines in &paragraphs {
        let first = lines[0];
        if let Some(form) = first.strip_prefix("Usage: ") {
            usage.push(command_part(form));
            read_usage_lines(
                &lines[1..],
                &mut usage,
                &mut options,
                &mut argument_lines,
                &mut notes,
            );
        } else if let Some(rest) = first.strip_prefix("--json result: ") {
            let mut shape = vec![rest];
            shape.extend(lines[1..].iter().map(|line| line.trim()));
            result = Some(shape.join(" "));
        } else if first.starts_with("Example") && first.ends_with(':') {
            for line in &lines[1..] {
                let body = line.trim();
                if body.starts_with("pendevo ") {
                    examples.push(command_part(body));
                }
            }
        } else if first.starts_with("Next: ") {
            let joined = join(lines);
            let text = joined.trim_start_matches("Next: ");
            // An "AI tools:" sentence after it is read below.
            let text = match text.find(" AI tools: ") {
                Some(index) => &text[..index],
                None => text,
            };
            next.push(text.to_owned());
        }
        let joined = join(lines);
        if let Some(index) = joined.find("AI tools: ")
            && !first.starts_with("Usage: ")
        {
            ai_tools.push(joined[index + "AI tools: ".len()..].to_owned());
        }
    }
    // An "AI tools:" note inside the usage block is one of its notes.
    let mut kept_notes: Vec<String> = Vec::new();
    let mut in_ai_note = false;
    for note in notes {
        if let Some(rest) = note.strip_prefix("AI tools: ") {
            ai_tools.push(rest.to_owned());
            in_ai_note = true;
        } else if in_ai_note && !note.starts_with("Without") {
            if let Some(last) = ai_tools.last_mut() {
                last.push(' ');
                last.push_str(&note);
            }
        } else {
            in_ai_note = false;
            kept_notes.push(note);
        }
    }

    let first_form = usage.first().cloned().unwrap_or_default();
    let needs_yes = top_level_words(&first_form).contains(&"--yes".to_owned());
    let mut arguments: Vec<ArgumentDoc> = Vec::new();
    for form in &usage {
        for mut argument in usage_arguments(form) {
            if arguments.iter().any(|known| known.name == argument.name) {
                continue;
            }
            argument.meaning = argument_lines
                .iter()
                .find(|(name, _)| name.trim_matches(['<', '>']) == argument.name)
                .map(|(_, meaning)| meaning.clone());
            arguments.push(argument);
        }
    }
    let result_fields = result.as_deref().map(field_names).unwrap_or_default();
    CommandDoc {
        command: String::new(),
        summary,
        usage,
        arguments,
        options,
        needs_yes,
        result,
        result_fields,
        notes: (!kept_notes.is_empty()).then(|| kept_notes.join(" ")),
        next: (!next.is_empty()).then(|| next.join(" ")),
        ai_tools: (!ai_tools.is_empty()).then(|| ai_tools.join(" ")),
        examples,
        subcommands: Vec::new(),
    }
}

/// Splits a text into paragraphs: runs of lines without an empty line between them.
///
/// * `text` - the help text.
fn paragraphs(text: &str) -> Vec<Vec<&str>> {
    let mut paragraphs: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }
    paragraphs
}

/// Joins lines into one, each trimmed, with single spaces.
///
/// * `lines` - the lines.
fn join(lines: &[&str]) -> String {
    let trimmed: Vec<&str> = lines.iter().map(|line| line.trim()).collect();
    trimmed.join(" ")
}

/// Returns a command line without the words written after it, two spaces away
/// (`pendevo start   Start this project` gives `pendevo start`).
///
/// * `line` - the line, trimmed at the start.
fn command_part(line: &str) -> String {
    let line = line.trim();
    match line.find("  ") {
        Some(index) => line[..index].to_owned(),
        None => line.to_owned(),
    }
}

/// What the line before a further indented line was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    /// A usage form: a further line that starts with `[` or `(` goes on with it.
    Form,
    /// Options, from this index on: a further line goes on with their meaning.
    Options(usize),
    /// An argument's line: a further line goes on with its meaning.
    Argument,
    /// A note or a further line of no interest.
    Other,
}

/// Reads the lines after `Usage:` up to the end of the block: more usage forms, option lines
/// (`  --tail N        how many ...`), argument lines (`  name             only this
/// database's backups`), the further lines of each, and notes.
///
/// * `lines` - the lines after the first usage line.
/// * `usage` - the usage forms, to add to.
/// * `options` - the options, to add to.
/// * `arguments` - the argument lines as name and meaning, to add to.
/// * `notes` - the notes, one per line, to add to.
fn read_usage_lines(
    lines: &[&str],
    usage: &mut Vec<String>,
    options: &mut Vec<OptionDoc>,
    arguments: &mut Vec<(String, String)>,
    notes: &mut Vec<String>,
) {
    let mut last = Last::Form;
    for line in lines {
        let body = line.trim_start();
        let indent = line.len() - body.len();
        if indent > 2 {
            match last {
                Last::Form if body.starts_with("pendevo ") => usage.push(command_part(body)),
                Last::Form if body.starts_with('[') || body.starts_with('(') => {
                    if let Some(form) = usage.last_mut() {
                        form.push(' ');
                        form.push_str(&command_part(body));
                    }
                }
                Last::Options(first) => {
                    // Options named together (--php, --node, --bun) share their meaning.
                    for option in options[first..].iter_mut() {
                        if !option.meaning.is_empty() {
                            option.meaning.push(' ');
                        }
                        option.meaning.push_str(body);
                        option.default = default_of(&option.meaning);
                        option.needs_yes = option.meaning.contains("needs --yes");
                    }
                }
                Last::Argument => {
                    if let Some((_, meaning)) = arguments.last_mut() {
                        meaning.push(' ');
                        meaning.push_str(body);
                    }
                }
                _ => {}
            }
            continue;
        }
        let (name, meaning) = match body.split_once("  ") {
            Some((name, meaning)) => (name.trim(), meaning.trim()),
            None => (body, ""),
        };
        if name.starts_with('-') {
            last = Last::Options(options.len());
            options.extend(option_docs(name, meaning));
        } else if !meaning.is_empty()
            && (name.starts_with('<')
                || name.chars().all(|character| character.is_ascii_lowercase()))
        {
            last = Last::Argument;
            arguments.push((name.to_owned(), meaning.to_owned()));
        } else {
            last = Last::Other;
            notes.push(body.to_owned());
        }
    }
}

/// Returns the options of one option line: `-f, --follow` is one option with an alias,
/// `--php, --node, --bun VERSION` three options with the same value.
///
/// * `name` - the line's option part: `--tail N`.
/// * `meaning` - the rest of the line.
fn option_docs(name: &str, meaning: &str) -> Vec<OptionDoc> {
    let forms: Vec<&str> = name.split(", ").collect();
    let (last_form, others) = forms.split_last().unwrap_or((&name, &[]));
    let (flag, value) = match last_form.split_once(' ') {
        Some((flag, value)) => (flag, Some(value.to_owned())),
        None => (*last_form, None),
    };
    let mut long: Vec<&str> = others
        .iter()
        .copied()
        .filter(|form| form.starts_with("--"))
        .collect();
    long.push(flag);
    let short: Vec<String> = others
        .iter()
        .filter(|form| !form.starts_with("--"))
        .map(|form| (*form).to_owned())
        .collect();
    long.into_iter()
        .map(|flag| OptionDoc {
            name: flag.to_owned(),
            aliases: short.clone(),
            value: value.clone(),
            default: default_of(meaning),
            meaning: meaning.to_owned(),
            needs_yes: meaning.contains("needs --yes"),
        })
        .collect()
}

/// Returns the default an option's meaning names: `(default 120)`, `(default: a free one)`
/// or `default: Settings > New projects` up to a semicolon.
///
/// * `meaning` - the option's meaning.
fn default_of(meaning: &str) -> Option<String> {
    if let Some(index) = meaning.find("(default") {
        let rest = &meaning[index + "(default".len()..];
        if rest.starts_with([' ', ':']) {
            let mut depth = 0usize;
            let mut end = rest.len();
            for (offset, character) in rest.char_indices() {
                match character {
                    '(' => depth += 1,
                    ')' if depth == 0 => {
                        end = offset;
                        break;
                    }
                    ')' => depth -= 1,
                    _ => {}
                }
            }
            let value = rest[..end].trim_start_matches(':').trim();
            return (!value.is_empty()).then(|| value.to_owned());
        }
    }
    let start = meaning.find("default: ")? + "default: ".len();
    let rest = &meaning[start..];
    let end = rest.find([';', ')']).unwrap_or(rest.len());
    Some(rest[..end].trim().to_owned())
}

/// Returns the words of a usage form outside every bracket.
///
/// * `form` - the usage form.
fn top_level_words(form: &str) -> Vec<String> {
    let mut depth = 0usize;
    let mut words = Vec::new();
    let mut word = String::new();
    for character in form.chars() {
        match character {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            ' ' => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ if depth == 0 => word.push(character),
            _ => {}
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Returns the arguments a usage form names: `<name>` (required outside brackets) and
/// `[project]` (optional). `[options]` and a command's own words (`[list]` of ext) are left
/// out.
///
/// * `form` - the usage form.
fn usage_arguments(form: &str) -> Vec<ArgumentDoc> {
    let mut arguments = Vec::new();
    let characters: Vec<char> = form.chars().collect();
    let mut depth = 0usize;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character == '<' {
            let end = characters[index..]
                .iter()
                .position(|character| *character == '>')
                .map(|offset| index + offset)
                .unwrap_or(characters.len());
            let name: String = characters[index + 1..end].iter().collect();
            arguments.push(ArgumentDoc {
                name,
                required: depth == 0,
                repeated: false,
                meaning: None,
            });
            index = end + 1;
            continue;
        }
        if character == '['
            && characters
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_lowercase())
        {
            let end = characters[index..]
                .iter()
                .position(|character| *character == ']')
                .map(|offset| index + offset)
                .unwrap_or(characters.len());
            let inside: String = characters[index + 1..end].iter().collect();
            let name: String = inside
                .chars()
                .take_while(|character| character.is_ascii_lowercase())
                .collect();
            if name != "options" && name != "list" {
                arguments.push(ArgumentDoc {
                    name,
                    required: false,
                    repeated: inside.contains("..."),
                    meaning: None,
                });
            }
            index = end + 1;
            continue;
        }
        match character {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        index += 1;
    }
    arguments
}

/// Returns the field names a result shape names: the quoted words, each once, in order.
///
/// * `shape` - the `--json result:` block.
fn field_names(shape: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (index, part) in shape.split('"').enumerate() {
        let is_field = index % 2 == 1
            && !part.is_empty()
            && part
                .chars()
                .all(|character| character.is_ascii_lowercase() || character == '_');
        if is_field && !names.iter().any(|name| name == part) {
            names.push(part.to_owned());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Command, Invocation, parse};
    use crate::help::help_topic;
    use pendevo_core::runtime::exec::ExecCommand;

    /// Returns the help topic of a read command line. The match has no catch-all on purpose:
    /// a new command does not compile here until it is given a help topic, and the tests below
    /// then want its help, its examples and its part of `pendevo help --json`.
    ///
    /// * `invocation` - the read command line.
    fn topic_of(invocation: &Invocation) -> String {
        let topic = match &invocation.command {
            Command::List => "list",
            Command::Describe { .. } => "describe",
            Command::Control { action, .. } => action.word(),
            Command::Poweroff => "poweroff",
            Command::Launch { .. } => "launch",
            Command::Logs { .. } => "logs",
            Command::Exec { command, .. } => match command {
                ExecCommand::Tool { tool, .. } => tool.word(),
                ExecCommand::Program { .. } => "exec",
            },
            Command::Create(_) => "create",
            Command::Config { .. } => "config",
            Command::Live { .. } => "live",
            Command::Delete { .. } => "delete",
            Command::Parked => "parked",
            Command::Park { .. } => "park",
            Command::Unpark { .. } => "unpark",
            Command::Share { .. } | Command::StopShare { .. } => "share",
            Command::Db(db) => db.word(),
            Command::Components(components) => components.word(),
            Command::Ext { .. } => "ext",
            Command::Version => "version",
            Command::Update { .. } => "update",
            Command::Help { .. } => "help",
        };
        topic.to_owned()
    }

    /// Splits an example into arguments as a shell would: at spaces, keeping quoted text whole.
    ///
    /// * `example` - the example, starting with `pendevo`.
    fn arguments_of(example: &str) -> Vec<String> {
        let mut arguments = Vec::new();
        let mut current = String::new();
        let mut quoted = false;
        for character in example.chars() {
            match character {
                '"' => quoted = !quoted,
                ' ' if !quoted => {
                    if !current.is_empty() {
                        arguments.push(std::mem::take(&mut current));
                    }
                }
                _ => current.push(character),
            }
        }
        if !current.is_empty() {
            arguments.push(current);
        }
        arguments.remove(0);
        arguments
    }

    #[test]
    fn every_topic_is_a_command_of_the_map_with_its_usage() {
        let document = document();
        let commands = document["commands"].as_array().expect("commands");
        let mut words: Vec<&str> = Vec::new();
        for command in commands {
            match command["command"].as_str() {
                Some(word) => words.push(word),
                None => {
                    let tools = command["commands"].as_array().expect("command or commands");
                    words.extend(tools.iter().filter_map(Value::as_str));
                }
            }
        }
        for topic in TOPICS {
            assert_eq!(help_topic(topic), Some(topic), "{topic}");
            if topic == "ai" {
                continue;
            }
            assert!(
                words.contains(&topic),
                "{topic} is missing from help --json"
            );
            let doc = command_doc(topic);
            assert!(!doc.summary.is_empty(), "{topic}");
            assert!(!doc.usage.is_empty(), "{topic}");
            for form in &doc.usage {
                assert!(form.starts_with("pendevo"), "{topic}: {form}");
            }
            assert!(!doc.examples.is_empty(), "{topic} has no examples");
            let prints_other_output = topic == "exec" || TOOLS.contains(&topic);
            let group = GROUPS.contains(&topic);
            assert_eq!(
                doc.result.is_some(),
                !prints_other_output && !group,
                "{topic}: {:?}",
                doc.result
            );
            if doc.result.is_some() {
                assert!(!doc.result_fields.is_empty(), "{topic}");
            }
        }
        assert_eq!(words.len(), TOPICS.len() - 1);
        assert_eq!(commands.len(), TOPICS.len() - TOOLS.len());
        assert_eq!(document["exit_codes"].as_array().map(Vec::len), Some(5));
        assert_eq!(exit_codes()["codes"].as_array().map(Vec::len), Some(5));
        assert_eq!(
            command_doc("db").subcommands,
            [
                "db list",
                "db create",
                "db drop",
                "db backup",
                "db backups",
                "db restore",
                "db import",
                "db export"
            ]
        );
    }

    #[test]
    fn every_example_runs_its_own_command_and_every_command_has_one() {
        let mut seen: Vec<String> = Vec::new();
        for topic in TOPICS.iter().filter(|topic| **topic != "ai") {
            for example in command_doc(topic).examples {
                let invocation = parse(&arguments_of(&example))
                    .unwrap_or_else(|error| panic!("{topic}: {example}: {error}"));
                let parsed = topic_of(&invocation);
                let fits = parsed == *topic
                    || parsed.starts_with(&format!("{topic} "))
                    || (TOOLS.contains(topic) && TOOLS.contains(&parsed.as_str()));
                assert!(fits, "{topic}: {example} runs {parsed}");
                seen.push(parsed);
            }
        }
        for topic in TOPICS {
            if topic == "ai" || GROUPS.contains(&topic) {
                continue;
            }
            assert!(
                seen.iter().any(|word| word == topic),
                "no example runs {topic}"
            );
        }
    }

    #[test]
    fn every_option_of_a_usage_line_is_listed_with_a_short_value() {
        for topic in TOPICS.iter().filter(|topic| **topic != "ai") {
            let doc = command_doc(topic);
            for option in &doc.options {
                assert!(option.name.starts_with("--"), "{topic}: {option:?}");
                assert!(!option.meaning.is_empty(), "{topic}: {option:?}");
                if let Some(value) = &option.value {
                    assert!(value.split(' ').count() <= 2, "{topic}: {option:?}");
                }
            }
            for form in &doc.usage {
                for word in form.split([' ', '[', ']', '(', ')', '|']) {
                    if !word.starts_with('-') || ["--json", "--help", "--"].contains(&word) {
                        continue;
                    }
                    let listed = doc.options.iter().any(|option| {
                        option.name == word || option.aliases.iter().any(|alias| alias == word)
                    });
                    assert!(listed, "{topic}: {word} of \"{form}\" has no option line");
                }
            }
        }
    }

    #[test]
    fn options_arguments_and_yes_are_read_from_the_help() {
        let logs = command_doc("logs");
        let tail = logs
            .options
            .iter()
            .find(|option| option.name == "--tail")
            .expect("--tail");
        assert_eq!(tail.value.as_deref(), Some("N"));
        assert_eq!(tail.default.as_deref(), Some("100"));
        let follow = logs
            .options
            .iter()
            .find(|option| option.name == "--follow")
            .expect("-f");
        assert_eq!(follow.aliases, ["-f"]);
        assert_eq!(follow.value, None);
        assert_eq!(logs.arguments.len(), 1);
        assert_eq!(logs.arguments[0].name, "name");
        assert!(!logs.arguments[0].required);

        let restore = command_doc("db restore");
        assert!(restore.needs_yes);
        assert_eq!(restore.arguments[0].name, "name");
        assert!(restore.arguments[0].required);
        let file = restore
            .arguments
            .iter()
            .find(|argument| argument.name == "file")
            .expect("file");
        assert!(!file.required);
        assert!(
            file.meaning
                .as_deref()
                .is_some_and(|meaning| meaning.contains("db backups"))
        );
        assert!(restore.ai_tools.is_some());

        // An import drops the tables by default and needs --yes; --append does not (41.4).
        let import = command_doc("db import");
        assert!(import.needs_yes);
        assert_eq!(import.usage.len(), 2, "{:?}", import.usage);
        let append = import
            .options
            .iter()
            .find(|option| option.name == "--append")
            .expect("--append");
        assert!(!append.needs_yes);
        assert!(
            import
                .options
                .iter()
                .any(|option| option.name == "--drop-tables")
        );
        // Import and restore run as a user of the database (roadmap 34.5).
        for topic in ["db import", "db restore"] {
            let doc = command_doc(topic);
            let user = doc
                .options
                .iter()
                .find(|option| option.name == "--user")
                .unwrap_or_else(|| panic!("{topic} has no --user"));
            assert_eq!(user.value.as_deref(), Some("U"));
            assert!(
                user.meaning.contains("access to all databases"),
                "{topic}: {}",
                user.meaning
            );
        }
        for topic in ["delete", "share", "db drop"] {
            assert!(command_doc(topic).needs_yes, "{topic}");
        }
        for topic in ["list", "start", "create", "config", "db create"] {
            assert!(!command_doc(topic).needs_yes, "{topic}");
        }

        let refresh = command_doc("components refresh");
        assert!(refresh.arguments[0].repeated);
        let create = command_doc("create");
        let port = create
            .options
            .iter()
            .find(|option| option.name == "--port")
            .expect("--port");
        assert_eq!(port.default.as_deref(), Some("a free one"));
        let js = create
            .options
            .iter()
            .find(|option| option.name == "--js")
            .expect("--js");
        assert_eq!(js.value.as_deref(), Some("node|bun [V]"));
        assert!(
            create
                .next
                .as_deref()
                .is_some_and(|next| next.starts_with("pendevo start"))
        );

        let describe = command_doc("describe");
        for field in [
            "urls",
            "ports",
            "databases",
            "password",
            "log_folder",
            "problems",
            "url_rewriting",
            "reason",
        ] {
            assert!(
                describe.result_fields.iter().any(|name| name == field),
                "{field}"
            );
        }
        assert_eq!(
            describe.notes.as_deref(),
            Some("Without a project: the project of the current folder.")
        );
        let config = command_doc("config");
        let rewriting = config
            .options
            .iter()
            .find(|option| option.name == "--url-rewriting")
            .expect("--url-rewriting");
        assert_eq!(rewriting.value.as_deref(), Some("M"));
        assert!(rewriting.meaning.contains("front-controller"));
        assert!(
            config
                .result_fields
                .iter()
                .any(|name| name == "url_rewriting")
        );
    }

    #[test]
    fn the_map_is_short_enough_for_one_call() {
        let text = document().to_string();
        assert!(
            text.len() < 22_000,
            "pendevo help --json is {} bytes; keep it under 22 KB",
            text.len()
        );
        let document = document();
        let logs = document["commands"]
            .as_array()
            .and_then(|commands| commands.iter().find(|command| command["command"] == "logs"))
            .expect("logs");
        assert_eq!(logs["options"][0]["name"], "--tail");
        assert_eq!(logs["options"][0]["default"], "100");
        assert!(logs.get("examples").is_none());
        assert_eq!(logs["result_fields"][0], "lines");
        assert_eq!(
            short("the instance; without it, the only one"),
            "the instance"
        );
    }

    /// The map's defaults and `needs_yes` say what the code does (roadmap 42.10).
    #[test]
    fn the_map_gives_the_right_defaults_and_yes() {
        let map = document();
        let command = |word: &str| {
            map["commands"]
                .as_array()
                .and_then(|commands| commands.iter().find(|command| command["command"] == word))
                .cloned()
                .unwrap_or_else(|| panic!("{word}"))
        };
        let option = |entry: &Value, name: &str| {
            entry["options"]
                .as_array()
                .and_then(|options| options.iter().find(|option| option["name"] == name))
                .cloned()
                .unwrap_or_else(|| panic!("{name}: {entry}"))
        };
        assert_eq!(
            option(&command("config"), "--url-rewriting")["default"],
            "auto"
        );
        assert_eq!(
            option(&command("components rescan"), "--timeout")["default"],
            "120"
        );
        // The shared options give their whole meaning, which names the default already.
        for shared in map["options"].as_array().expect("options") {
            assert!(shared.get("default").is_none(), "{shared}");
        }
        let yes = map["options"]
            .as_array()
            .and_then(|options| options.iter().find(|option| option["name"] == "--yes"))
            .expect("--yes");
        assert_eq!(yes["aliases"][0], "-y");
        assert!(
            yes["meaning"]
                .as_str()
                .is_some_and(|text| text.starts_with("poweroff"))
        );
        for word in [
            "poweroff",
            "update",
            "delete",
            "share",
            "db drop",
            "db import",
        ] {
            assert_eq!(command(word)["needs_yes"], true, "{word}");
        }
        for word in ["db backups", "list", "config"] {
            assert_eq!(command(word)["needs_yes"], false, "{word}");
        }
        assert_eq!(
            option(&command("db backups"), "--delete")["needs_yes"],
            true
        );
    }

    #[test]
    fn one_topic_gives_its_part_with_the_help_text() {
        let part = topic_document("db create");
        assert_eq!(part["command"], "db create");
        assert_eq!(part["text"], crate::help::command_help("db create"));
        assert!(
            part["options"]
                .as_array()
                .is_some_and(|options| !options.is_empty())
        );
        assert_eq!(topic_document("ai")["text"], AI_HELP);
    }

    #[test]
    fn describe_and_db_create_offer_show_secrets_and_say_when_secrets_are_hidden() {
        for topic in ["describe", "db create"] {
            let doc = command_doc(topic);
            let option = doc
                .options
                .iter()
                .find(|option| option.name == "--show-secrets")
                .unwrap_or_else(|| panic!("{topic} has no --show-secrets"));
            assert_eq!(option.value, None, "{topic}");
            assert!(option.meaning.contains("hidden"), "{topic}");
            assert!(
                doc.result_fields
                    .iter()
                    .any(|field| field == "secrets_hidden"),
                "{topic}"
            );
            assert!(doc.usage[0].contains("[--show-secrets]"), "{topic}");
        }
        let map = document();
        let describe = map["commands"]
            .as_array()
            .and_then(|commands| {
                commands
                    .iter()
                    .find(|command| command["command"] == "describe")
            })
            .expect("describe");
        assert!(
            describe["options"].as_array().is_some_and(|options| options
                .iter()
                .any(|option| option["name"] == "--show-secrets")),
            "{describe}"
        );
        assert!(AI_HELP.contains("--show-secrets"));
        assert!(AI_HELP.contains("--write-env"));
    }
}
