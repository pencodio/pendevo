//! PenDevo's catalog tool (roadmap 36.6): keeps the data files compiled into PenDevo up to date
//! from the official sources, for the weekly catalog workflow and for pinning a file by hand.
//! A developer tool: never part of a release (`scripts/make-release.ps1` builds only
//! `pendevo` and `pendevo-cli`).
//!
//! It reuses PenDevo's own code: the refresh of the 14 refreshed components, the HTTPS
//! downloader, the SHA-256 check and the catalog rules. Every page it reads has a parser tested
//! with a saved sample (`samples/`); a page that can no longer be read is an error, never
//! skipped. What changed is printed as Markdown for the pull request body.

mod archive;
mod catalog_doc;
mod fixed;
mod json;
mod lifecycle_tables;
mod links;
mod net;
mod patterns;
mod pecl_list;
mod php_archives;
mod pin;
mod refresh_part;
mod report;
mod templates_file;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pendevo_core::catalog::ComponentKind;

use crate::catalog_doc::CatalogDoc;
use crate::json::Json;
use crate::net::Net;
use crate::pin::PinRequest;
use crate::report::Report;

const USAGE: &str = "PenDevo catalog tool: updates assets/catalog.json, pecl.json, lifecycle.json and templates.json
from the official sources and prints what changed as Markdown.

Usage: pendevo-catalog-tool [--repo <folder>] [--summary <file>] <command> [options]

Commands:
  update [--drop-dead-links]  All of the steps below, then the link check.
  lifecycle                   End-of-life dates (php.net, Node.js schedule.json, MongoDB) into lifecycle.json.
  templates                   engines.node of next, nuxt and vite (npm registry) into templates.json.
  refresh                     The 14 refreshed components, through PenDevo's own refresh.
  fixed                       Apache, Nginx, MySQL, PostgreSQL and the CA bundle from their download pages.
  php-archives                The last patch of each older PHP series (from 5.6) from windows.php.net.
  pecl                        The pinned PECL builds into pecl.json.
  links [--drop]              Checks every link of catalog.json and pecl.json; --drop removes dead ones.
  pin <kind> <url> [--version <v>] [--sha256 <official hash>] [--add]
                              Pins one file by hand: prints its catalog entry, --add puts it in catalog.json.

Options:
  --repo <folder>     The PenDevo repository (default: the one this tool was built from).
  --summary <file>    Also writes the Markdown summary to this file.

Exit codes: 0 done; 1 wrong arguments or a data file cannot be read or written;
2 a page or source could not be read (listed under Errors); 3 dead links are left in the files.";

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Task {
    Update { drop_dead_links: bool },
    Lifecycle,
    Templates,
    Refresh,
    Fixed,
    PhpArchives,
    Pecl,
    Links { drop: bool },
    Pin(PinRequest),
}

/// The parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Arguments {
    repo: PathBuf,
    summary: Option<PathBuf>,
    task: Task,
}

/// Reads the command line.
///
/// * `words` - the arguments after the program name.
///
/// Returns what to do, or a message for a wrong command line.
fn parse_arguments(words: &[String]) -> Result<Arguments, String> {
    let mut repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut summary = None;
    let mut rest: Vec<String> = Vec::new();
    let mut index = 0;
    while index < words.len() {
        let word = &words[index];
        match word.as_str() {
            "--repo" | "--summary" => {
                let value = words
                    .get(index + 1)
                    .ok_or_else(|| format!("{word} needs a value"))?;
                if word == "--repo" {
                    repo = PathBuf::from(value);
                } else {
                    summary = Some(PathBuf::from(value));
                }
                index += 2;
            }
            _ => {
                rest.push(word.clone());
                index += 1;
            }
        }
    }
    let Some((command, options)) = rest.split_first() else {
        return Err("no command given".to_owned());
    };
    let has = |flag: &str| options.iter().any(|option| option == flag);
    let only = |allowed: &[&str]| -> Result<(), String> {
        match options
            .iter()
            .find(|option| !allowed.contains(&option.as_str()))
        {
            Some(unknown) => Err(format!("{command} does not take {unknown}")),
            None => Ok(()),
        }
    };
    let task = match command.as_str() {
        "update" => {
            only(&["--drop-dead-links"])?;
            Task::Update {
                drop_dead_links: has("--drop-dead-links"),
            }
        }
        "lifecycle" => only(&[]).map(|()| Task::Lifecycle)?,
        "templates" => only(&[]).map(|()| Task::Templates)?,
        "refresh" => only(&[]).map(|()| Task::Refresh)?,
        "fixed" => only(&[]).map(|()| Task::Fixed)?,
        "php-archives" => only(&[]).map(|()| Task::PhpArchives)?,
        "pecl" => only(&[]).map(|()| Task::Pecl)?,
        "links" => {
            only(&["--drop"])?;
            Task::Links {
                drop: has("--drop"),
            }
        }
        "pin" => Task::Pin(parse_pin(options)?),
        other => return Err(format!("unknown command {other}")),
    };
    Ok(Arguments {
        repo,
        summary,
        task,
    })
}

/// Reads the options of `pin`.
fn parse_pin(options: &[String]) -> Result<PinRequest, String> {
    let mut plain: Vec<&String> = Vec::new();
    let mut version = None;
    let mut sha256 = None;
    let mut add = false;
    let mut index = 0;
    while index < options.len() {
        let option = options[index].as_str();
        match option {
            "--version" | "--sha256" => {
                let value = options
                    .get(index + 1)
                    .ok_or_else(|| format!("{option} needs a value"))?
                    .clone();
                if option == "--version" {
                    version = Some(value);
                } else {
                    sha256 = Some(value.to_ascii_lowercase());
                }
                index += 2;
            }
            "--add" => {
                add = true;
                index += 1;
            }
            _ => {
                plain.push(&options[index]);
                index += 1;
            }
        }
    }
    let [kind, url] = plain.as_slice() else {
        return Err("pin needs a component and an address: pin <kind> <url>".to_owned());
    };
    let kind = ComponentKind::from_word(kind)
        .ok_or_else(|| format!("{kind} is not a component PenDevo knows"))?;
    if !url.starts_with("https://") {
        return Err(format!("{url} is not an HTTPS address"));
    }
    Ok(PinRequest {
        kind,
        url: (*url).clone(),
        version,
        sha256,
        add,
    })
}

/// The data files of one run, as read and as changed.
struct Files {
    repo: PathBuf,
    catalog: CatalogDoc,
    pecl: Json,
    lifecycle: Json,
    templates: Json,
    /// The text of each file as read: (relative path, text).
    read: Vec<(&'static str, String)>,
}

impl Files {
    /// Reads the four data files.
    ///
    /// * `repo` - the repository.
    fn load(repo: &Path) -> Result<Files, String> {
        let text = |relative: &str| {
            std::fs::read_to_string(repo.join(relative))
                .map_err(|error| format!("cannot read {}: {error}", repo.join(relative).display()))
        };
        let catalog_text = text(catalog_doc::FILE)?;
        let pecl_text = text(pecl_list::FILE)?;
        let lifecycle_text = text(lifecycle_tables::FILE)?;
        let templates_text = text(templates_file::FILE)?;
        Ok(Files {
            repo: repo.to_path_buf(),
            catalog: CatalogDoc::parse(&catalog_text)?,
            pecl: pecl_list::parse(&pecl_text)?,
            lifecycle: lifecycle_tables::parse(&lifecycle_text)?,
            templates: templates_file::parse(&templates_text)?,
            read: vec![
                (catalog_doc::FILE, catalog_text),
                (pecl_list::FILE, pecl_text),
                (lifecycle_tables::FILE, lifecycle_text),
                (templates_file::FILE, templates_text),
            ],
        })
    }

    /// Writes the files that changed, keeping each file's line ends.
    fn save(&self) -> Result<(), String> {
        let texts = [
            self.catalog.to_text(),
            json::to_text(&self.pecl),
            json::to_text(&self.lifecycle),
            json::to_text(&self.templates),
        ];
        for ((relative, before), after) in self.read.iter().zip(texts) {
            let after = if before.contains("\r\n") {
                after.replace('\n', "\r\n")
            } else {
                after
            };
            if *before == after {
                continue;
            }
            let path = self.repo.join(relative);
            std::fs::write(&path, after)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            eprintln!("wrote {relative}");
        }
        Ok(())
    }
}

/// Runs one task on the files.
fn run(
    task: &Task,
    files: &mut Files,
    net: &Net,
    report: &mut Report,
) -> Result<Option<String>, String> {
    match task {
        Task::Update { drop_dead_links } => {
            lifecycle_tables::update(net, &mut files.lifecycle, report);
            templates_file::update(net, &mut files.templates, report);
            refresh_part::update(&mut files.catalog, report);
            fixed::update(net, &mut files.catalog, report);
            php_archives::update(net, &mut files.catalog, report);
            refresh_part::sync_support_until(&mut files.catalog, &files.lifecycle, report);
            pecl_list::update(net, &mut files.pecl, report);
            links::check(
                net,
                &mut files.catalog,
                &mut files.pecl,
                *drop_dead_links,
                report,
            );
        }
        Task::Lifecycle => {
            lifecycle_tables::update(net, &mut files.lifecycle, report);
            refresh_part::sync_support_until(&mut files.catalog, &files.lifecycle, report);
        }
        Task::Templates => templates_file::update(net, &mut files.templates, report),
        Task::Refresh => refresh_part::update(&mut files.catalog, report),
        Task::Fixed => fixed::update(net, &mut files.catalog, report),
        Task::PhpArchives => php_archives::update(net, &mut files.catalog, report),
        Task::Pecl => pecl_list::update(net, &mut files.pecl, report),
        Task::Links { drop } => {
            links::check(net, &mut files.catalog, &mut files.pecl, *drop, report)
        }
        Task::Pin(request) => {
            return pin::pin_by_hand(net, &mut files.catalog, request, report).map(Some);
        }
    }
    Ok(None)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.iter().any(|word| word == "--help" || word == "-h") || words.is_empty() {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let arguments = match parse_arguments(&words) {
        Ok(arguments) => arguments,
        Err(message) => {
            eprintln!("{message}\n\n{USAGE}");
            return ExitCode::from(1);
        }
    };
    let mut files = match Files::load(&arguments.repo) {
        Ok(files) => files,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(1);
        }
    };
    let net = Net::new(&arguments.repo.join("target").join("catalog-tool"));
    let mut report = Report::default();
    let printed = match run(&arguments.task, &mut files, &net, &mut report) {
        Ok(printed) => printed,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(1);
        }
    };
    if let Err(message) = files.save() {
        eprintln!("{message}");
        return ExitCode::from(1);
    }
    if let Some(entry) = printed {
        print!("{entry}");
        if report.changes.is_empty() {
            return ExitCode::SUCCESS;
        }
    }
    let markdown = report.markdown();
    print!("{markdown}");
    if let Some(path) = &arguments.summary
        && let Err(error) = std::fs::write(path, &markdown)
    {
        eprintln!("cannot write {}: {error}", path.display());
        return ExitCode::from(1);
    }
    let dead_left = !report.dead_links.is_empty()
        && !matches!(
            arguments.task,
            Task::Links { drop: true }
                | Task::Update {
                    drop_dead_links: true
                }
        );
    if !report.errors.is_empty() {
        ExitCode::from(2)
    } else if dead_left {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_command_line_is_read() {
        let arguments = parse_arguments(&words(
            "--repo C:/pendevo update --drop-dead-links --summary s.md",
        ))
        .unwrap();
        assert_eq!(arguments.repo, PathBuf::from("C:/pendevo"));
        assert_eq!(arguments.summary, Some(PathBuf::from("s.md")));
        assert_eq!(
            arguments.task,
            Task::Update {
                drop_dead_links: true
            }
        );
        assert_eq!(
            parse_arguments(&words("links")).unwrap().task,
            Task::Links { drop: false }
        );
        assert!(parse_arguments(&words("links --fast")).is_err());
        assert!(parse_arguments(&words("bake")).is_err());
        assert!(parse_arguments(&words("--repo")).is_err());
        let pin = parse_arguments(&words(
            "pin php https://windows.php.net/downloads/releases/archives/php-5.6.40-nts-Win32-VC11-x64.zip --add --sha256 ABC",
        ))
        .unwrap();
        assert_eq!(
            pin.task,
            Task::Pin(PinRequest {
                kind: ComponentKind::Php,
                url: "https://windows.php.net/downloads/releases/archives/php-5.6.40-nts-Win32-VC11-x64.zip".to_owned(),
                version: None,
                sha256: Some("abc".to_owned()),
                add: true,
            })
        );
        assert!(parse_arguments(&words("pin php http://example.org/a.zip")).is_err());
        assert!(parse_arguments(&words("pin caddy https://example.org/a.zip")).is_err());
        assert!(parse_arguments(&words("pin php")).is_err());
    }
}
