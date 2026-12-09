//! The help of `pendevo exec` and the tool shortcuts (php, composer, npm, npx, node, bun,
//! bunx).

/// Returns the help of exec or a tool shortcut.
///
/// * `topic` - the command's word, as [`super::help_topic`] returns it.
///
/// Returns the text, or `None` when `topic` is not one of these commands.
pub(super) fn help(topic: &str) -> Option<String> {
    let text = match topic {
        "exec" => "\
pendevo exec: run a command in a project's environment, as in its terminal: its
PHP, Node.js and Composer first on PATH, PHPRC, and the variables of its
Environment tab. Needs no running PenDevo.

Usage: pendevo exec [--project NAME | --php V --node V --bun V] [--] <command>
                    [arguments]
  --project NAME   the project to run in
  --php V          run outside a project on this PHP (8.3 is the newest
                   installed 8.3.x); --node V and --bun V likewise
  --node V         run outside a project on this Node.js
  --bun V          run outside a project on this Bun
  Without --project: the project of the current folder. The command runs in the
  current folder when it is inside the project, otherwise in the project folder.
  Outside every project, or with --php, --node or --bun (8.3 is the newest
  installed 8.3.x), it runs in the current folder on those builds or the
  Settings > New projects ones, with PenDevo's terminal php.ini.
  It reads the console's input, stops on Ctrl+C, and pendevo ends with its exit
  code. --json only changes pendevo's own errors. A build that is not installed
  (the project's, or of --php, --node or --bun): exit 1, error kind no_build.
  A program not found on the project's PATH: exit 1, error kind
  program_not_found.

Examples:
  pendevo exec -- php artisan migrate --force
  pendevo exec --project shop -- composer install
  pendevo exec --php 8.3 -- php -v
  pendevo exec -- git status
"
        .to_owned(),
        "php" | "composer" | "npm" | "npx" | "node" | "bun" | "bunx" => "\
pendevo php, composer, npm, npx, node, bun, bunx: run the project's PHP,
Composer, npm, npx, Node.js or Bun (bunx is bun x). Everything after the tool
goes to it unchanged, so pendevo php --help shows PHP's own help. Works like
exec: the project of the current folder, its environment, and the tool's own
exit code. Outside every project, or with --php, --node or --bun before the
tool, it runs on those builds or the Settings > New projects ones, in the current
folder. Needs no running PenDevo. A build that is not installed: exit 1, error
kind no_build.

Usage: pendevo [--project NAME | --php V | --node V | --bun V] <tool> [arguments]
  --project NAME   the project to run in, before the tool
  --php V          run outside a project on this PHP (8.3 is the newest
                   installed 8.3.x)
  --node V         run outside a project on this Node.js
  --bun V          run outside a project on this Bun

Examples:
  pendevo php -v
  pendevo composer require laravel/sanctum
  pendevo --project shop npm run build
  pendevo --node 22 npx create-next-app@latest web
  pendevo npm create astro@latest blog
  pendevo node -v
  pendevo bun install
  pendevo bunx vite build
"
        .to_owned(),
        _ => return None,
    };
    Some(text)
}
