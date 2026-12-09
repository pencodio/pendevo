//! The help of `pendevo components`, its commands and `pendevo ext`.

/// Returns the help of `pendevo components`, one of its commands or `pendevo ext`.
///
/// * `topic` - the command's word, as [`super::help_topic`] returns it.
///
/// Returns the text, or `None` when `topic` is not one of these commands.
pub(super) fn help(topic: &str) -> Option<String> {
    let text = match topic {
        "components" => COMPONENTS_HELP.to_owned(),
        "components list" => "\
pendevo components list: installed and downloadable builds of each component,
newest first: end of life, LTS and size.

Usage: pendevo components list [component] [--json]
  component        php, node, bun, mariadb, mysql, postgresql, mongodb, redis,
                   mailpit, composer, nginx, apache, git, meilisearch, ...;
                   without one every component, with the older builds of the
                   sources' archives counted instead of listed

--json result: {\"components\": [{\"kind\", \"name\", \"refreshed\",
  \"installed\": [{\"version\", \"build\", \"folder\", \"id\", \"usable\", \"problem\",
  \"added_by_hand\", \"end_of_life\", \"used_by\"}],
  \"downloadable\": [{\"version\", \"build\", \"arch\", \"lts\", \"end_of_life\",
  \"archived\", \"size_bytes\", \"note\"}]}], \"checked_at\"}
refreshed says the versions come from an official source that pendevo
components refresh reads; the others come with PenDevo's updates.

Examples:
  pendevo components list
  pendevo components list node --json
"
        .to_owned(),
        "components install" => format!(
            "\
pendevo components install: download and install a build as Install component
does, and wait until it can be used. The command is the user's action.

Usage: pendevo components install <component> <version> [--timeout SECS] [--json]
  version          an exact version, or a version line: 24 is the newest 24.x,
                   8.3 the newest 8.3.x; an installed build of the line is kept
  --timeout SECS   how long to wait for the download (default {create_timeout})

As in PenDevo: a version with an x64 and an x86 build gets the x64 one; PHP
brings the CA bundle (cacert) along when there is none, for HTTPS calls from
PHP; the first Nginx starts the Web proxy on it.

A version PenDevo does not list makes it check that component's source once
first. Then a version the source does not offer either gives exit 4
(not_found) with the nearest versions; a source that cannot be read gives
exit 1 (source_failed or offline). AI tools, in this order: an installed build
that fits, then pendevo update --check (ask the user before running pendevo
update --yes), then adding the build by hand only after asking the user.

--json result: {{\"kind\", \"name\", \"version\", \"id\", \"folder\",
  \"already_installed\", \"message\"}}

Examples:
  pendevo components install node 24
  pendevo components install php 8.4.15 --json
",
            create_timeout = crate::args::DEFAULT_CREATE_TIMEOUT_SECS
        ),
        "components rescan" => format!(
            "\
pendevo components rescan: look at <data>\\bin again, as Rescan on the Components
page does: builds copied in by hand are picked up, and folders that could not
run are tried again (after a Visual C++ runtime was installed, say).

Usage: pendevo components rescan [--timeout SECS] [--json]
  --timeout SECS   how long to wait (default {refresh_timeout})

--json result: {{\"builds\", \"attention\", \"message\"}}
attention lists the folders that cannot be used, with why.

Example:
  pendevo components rescan
",
            refresh_timeout = crate::args::DEFAULT_REFRESH_TIMEOUT_SECS
        ),
        "components refresh" => format!(
            "\
pendevo components refresh: check the official sources for new versions, as
Check for new versions on the Components page does. Every source is read at
the same time; each prints one line as soon as it is done, then a summary.

Usage: pendevo components refresh [component ...] [--timeout SECS] [--json]
  component        only these: {words}
                   (without one: all of them)
  --timeout SECS   how long to wait (default {refresh_timeout})

Output:
  Node.js                   1.2 s   2 new: 24.24.0, 22.22.1
  PHP                       0.8 s   up to date (newest 8.5.1)
  MariaDB                   3.1 s   failed: <reason and next step>
  Checked 3 sources in 3.1 s: 2 new versions, 1 failed

Exit code 1 when a source failed; the sources that were read are still saved.

--json result: {{\"sources\": [{{\"kind\", \"name\", \"status\" (new, up_to_date,
  failed), \"seconds\", \"new_versions\", \"newest\", \"error\": {{\"kind\" (offline,
  source_failed), \"message\"}}}}], \"seconds\", \"new_versions\", \"failed\"}}

Examples:
  pendevo components refresh
  pendevo components refresh node php --json
",
            words = pendevo_core::command_pipe::components::refreshed_words(),
            refresh_timeout = crate::args::DEFAULT_REFRESH_TIMEOUT_SECS
        ),
        "ext" => format!(
            "\
pendevo ext: the PHP extensions of a project, as its PHP tab shows them, and
turn one on or off. The change is saved as Save on the tab does; a running
project restarts with it.

Usage: pendevo ext [list] [--project NAME] [--json]
       pendevo ext enable <name> [--project NAME] [--timeout SECS] [--json]
       pendevo ext disable <name> [--project NAME] [--timeout SECS] [--json]
  Without --project: the project of the current folder.
  --project NAME   the project whose PHP extensions to list or change
  name             as in php.ini: intl, gd, redis (php_intl.dll and ext-intl
                   are read too)
  enable of a PECL extension PenDevo offers for the build (redis, apcu,
  imagick, ...) downloads it into the PHP build first.
  --timeout SECS   how long to wait for a download and the restart (default
                   {create_timeout})

--json result: {{\"project\", \"php\", \"extensions\": [{{\"name\", \"on\",
  \"on_by_default\", \"pecl\"}}], \"pecl_offers\": [{{\"name\", \"version\",
  \"description\", \"size_bytes\"}}], \"changed\", \"message\"}}

Examples:
  pendevo ext
  pendevo ext enable intl
  pendevo ext disable xdebug --project shop --json
",
            create_timeout = crate::args::DEFAULT_CREATE_TIMEOUT_SECS
        ),
        _ => return None,
    };
    Some(text)
}

/// The help of `pendevo components` itself.
const COMPONENTS_HELP: &str = "\
pendevo components: the builds PenDevo runs projects and databases on: PHP,
Node.js, Bun, MariaDB, MySQL, PostgreSQL, MongoDB, Redis, Nginx, Apache and the
rest. Each command does what the Components page does.

Usage: pendevo components <command> [arguments] [options]
       pendevo help components <command>

Commands:
  list [component]              Installed builds and versions to download
  install <component> <version> Download and install a build
  rescan                        Look at <data>\\bin again (builds added by hand)
  refresh [component ...]       Check the official sources for new versions

A version PenDevo does not list: install, create and config check its source
once first. AI tools then try, in this order: an installed build that fits,
pendevo update --check, and only after asking the user a build added by hand.

Examples:
  pendevo components list node
  pendevo components install node 24
  pendevo components refresh
";
