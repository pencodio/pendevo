//! The help of the commands about PenDevo itself: version, update, help and ai.

/// Returns the help of version, update, help or ai.
///
/// * `topic` - the command's word, as [`super::help_topic`] returns it.
///
/// Returns the text, or `None` when `topic` is not one of these commands.
pub(super) fn help(topic: &str) -> Option<String> {
    let text = match topic {
        "version" => "\
pendevo version: this command's version, and the version, process ID and
folder of the running PenDevo. Does not open PenDevo.

Usage: pendevo version [--json]
  When the last update check found a newer release, it is named too (pendevo
  update --check checks again).

--json result: {\"command_version\", \"protocol\", \"app\": {\"version\", \"pid\",
  \"root\", \"loaded\", \"load_failed\", \"protocol\"} or null when PenDevo is not running,
  \"update_available\": {\"version\", \"published\", \"page\"} or null,
  \"release_date\": the day this PenDevo was released (YYYY-MM-DD) or null in a
  build without one, \"old\": true more than 6 months after that day (the plain
  age), \"up_to_date_checked\": true when an update check in the last 30 days
  found this PenDevo to be the newest release}
  An old PenDevo says so (check for updates: pendevo update --check), unless a
  newer release is known or a check in the last 30 days found nothing newer.

Example:
  pendevo version --json
"
        .to_owned(),
        "update" => "\
pendevo update: check for a newer PenDevo, or install it as Update and restart in
PenDevo does: download the release zip from GitHub, check its size and SHA-256
against the release's manifest, stop every project, database and service,
replace pendevo.exe and pendevo-cli.exe, start the new version and start again
what ran. When the new version does not start, PenDevo goes back to the version
before by itself.

Usage: pendevo update --yes [version] [--timeout SECS] [--json]
       pendevo update --check [--json]
       pendevo update [--json]
  --yes            install the newer release (the last check's, or a new check's)
                   and wait for the restarted PenDevo
  Without --yes and --check nothing is installed or checked: when the last
  check found a newer release, the command says what the update would stop
  (exit code 2); otherwise it prints what the last check found (exit 0).
  version          with --yes: the release to install. A release skipped in
                   Settings (Skip this version) is installed only when it is
                   named; without a version, --yes stops with error kind refused
                   (exit 1) and leaves it skipped
  --check          ask GitHub for the newest release, as Check for updates in
                   Settings does; needs no --yes. It also says how old this
                   PenDevo is (--json: \"release_date\", \"old\" and
                   \"up_to_date_checked\"); it does not call it over 6
                   months old when the check found nothing newer
  --timeout SECS   how long the download, its check and the stop may take
                   (default 600)
  AI tools: update only when the user asked for it: an update stops every
  project and database for a moment.

PenDevo's folder must be writable (not under Program Files); the error says so
and nothing is changed. A download that does not match the manifest is deleted
and nothing is changed.

--json result: {\"current\", \"available\": {\"version\", \"published\", \"file\",
  \"size\", \"page\"} or null, \"skipped\", \"skipped_release\": the skipped
  release, shaped as \"available\", or null, \"last_check_ms\", \"check_error\",
  \"would_stop\", \"stage\", \"failure\", \"rolled_back\": {\"failed\", \"restored\",
  \"reason\"} or null}
With --yes, once updated: {\"from\", \"version\", \"pid\"}
Exit code 1 with error kind rolled_back when the new version did not start and
PenDevo went back to the version before; the message says why. Exit code 1 with
error kind refused when the newer release was skipped and --yes names no
version, or the named version is not the newer release.

Examples:
  pendevo update --check
  pendevo update
  pendevo update --yes --json
  pendevo update --yes 0.3.0
"
        .to_owned(),
        "help" => "\
pendevo help: every command, or one command's options, --json result and
examples.

Usage: pendevo help [command] [--json]
       pendevo <command> --help
       pendevo help ai
  command          a command, or a db or components command: help db create
  --json           print the help as JSON on one line: without a command, a
                   short map of every command; with one, its full help
  help ai prints rules for an AI tool's instructions, to paste where the tool
  reads them (PenDevo writes no file).

--json result: {\"program\", \"version\", \"usage\", \"json_envelope\",
  \"exit_codes\": [{\"code\", \"meaning\"}], \"options\", \"commands\": [{\"command\"
  (the tools: \"commands\", their names), \"summary\", \"usage\", \"needs_yes\",
  \"options\": [{\"name\", \"aliases\", \"value\", \"default\", \"meaning\",
  \"needs_yes\"}], \"result_fields\", \"subcommands\"}], \"more\"}
Meanings are cut short; a shared option (--timeout, --instance, ...) has its
meaning only in the top \"options\"; fields with nothing to say are left out.
needs_yes is true when the first usage form needs --yes (pendevo update --check,
share --stop and db import --append do not); an option's needs_yes when it
needs --yes (db backups --delete).
With a command: {\"command\", \"summary\", \"usage\", \"arguments\": [{\"name\",
  \"required\", \"repeated\", \"meaning\"}], \"options\", \"needs_yes\", \"result\",
  \"result_fields\", \"notes\", \"next\", \"ai_tools\", \"examples\", \"subcommands\",
  \"text\"}: the full help, with the help text as \"text\".

Examples:
  pendevo help --json
  pendevo help db create --json
  pendevo help ai
"
        .to_owned(),
        "ai" => super::AI_HELP.to_owned(),
        _ => return None,
    };
    Some(text)
}
