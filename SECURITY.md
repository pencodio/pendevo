# Security

PenDevo is a local development environment for one Windows user. It runs web servers, databases
and tools for your projects on your own PC. This page says what PenDevo does to keep that safe,
what it does not do, and how to report a problem.

## What PenDevo does

- **Runs as you, never as administrator.** PenDevo never starts itself elevated. The few changes
  that need administrator rights (the DNS rule for your domain suffix, removing a folder from the
  system PATH, trusting the local HTTPS CA) each ask Windows first, and pass their values straight
  to System32 programs with no file in between.
- **Listens on this PC only.** The Web proxy, the databases, Redis, Mailpit, Meilisearch and
  Adminer listen on `127.0.0.1`. Other machines on your network cannot reach them. To show a
  project to someone else, use Share (cloudflared); a share exposes only that project, and
  answers 404 for hidden files such as `.env` and `.git`.
- **Guards the local services against web pages.** Adminer only answers its own names and needs
  a secret cookie set by the link PenDevo opens; project backends refuse requests that did not come
  through PenDevo's proxy; Meilisearch has a master key.
- **Downloads only when you ask,** only over HTTPS, and checks every file against a SHA-256
  hash before it is used. Archives cannot write outside their target folder, and downloads and
  unpacked sizes are limited.
- **Limits the local HTTPS CA.** The CA PenDevo makes can only sign names under your domain
  suffix and `.localhost`, is valid for three years, and its key is protected with Windows DPAPI.
- **Imports databases safely.** An import or restore signs in as a user of the target database,
  never as `root` or `postgres`, so a dump from someone else cannot reach other databases or run
  commands on your PC.
- **Keeps secrets out of output.** The `pendevo` command hides passwords unless you add
  `--show-secrets`, and only talks to a PenDevo running as your own Windows account.
- **Updates from GitHub releases only.** The update zip must match the size and SHA-256 in the
  release's `pendevo-manifest.json`. Releases are built by GitHub Actions, never on a PC, and a
  published release cannot be changed.

## What PenDevo does not do

- **It is not for production.** Projects run with development settings. Do not put a PenDevo
  project on the internet except through a short share you start and stop yourself.
- **It does not protect you from programs you run as yourself.** A program running as your
  Windows user (for example a hostile npm package) can read and change what you can, PenDevo's
  files included. That is how Windows works.
- **Accepted risks** (security review, `docs/security-review.md`):
  - *The PenDevo folder (L21).* A folder at the root of a drive, such as `D:\PenDevo`, can be
    changed by every account on the PC, as with XAMPP or Laragon. On a PC shared with people you
    do not trust, put PenDevo in a folder only you can write to, such as one under your user
    profile.
  - *Database administrators without a password (L22).* `root` (MySQL, MariaDB) and `postgres`
    sign in without a password from this PC, which is what makes the local tools easy to use.
    Another Windows account on the same PC could use them.
  - *Updates are not signed (M7).* An update is checked against the hash in the same release. If
    the PenDevo GitHub account were taken over, a false release could reach users who click
    Update. Two-factor sign-in protects that account.
- **No uninstaller.** Deleting the folder leaves the local HTTPS CA trusted until it expires.
  Remove local HTTPS in Settings before deleting PenDevo.

## Reporting a problem

Please do not open a public issue for a security problem. Use **Report a vulnerability** on the
repository's Security tab (github.com/pencodio/pendevo/security), with the PenDevo version, what
you did and what happened. You will get an answer, and a fix will be released as a new version.
