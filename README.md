# PenDevo

A local dev environment for Windows: PHP, Apache, Nginx, MySQL, MariaDB, PostgreSQL, MongoDB, Redis,
Meilisearch, Mailpit, Node.js and Bun, each project on its own versions and ports. Rust core, egui
UI, one `pendevo.exe`.

- Spec: [docs/pendevo-mvp-spec.md](docs/pendevo-mvp-spec.md)
- Progress: [docs/plan.md](docs/plan.md) (the MVP, closed) and [docs/roadmap.md](docs/roadmap.md) (after the MVP)
- Design screens: [design/INDEX.md](design/INDEX.md)

## Install

1. Download `pendevo-<version>-windows-x64.zip` and `pendevo-<version>-windows-x64.sha256.txt` from the
   [Releases](https://github.com/pencodio/pendevo/releases) page.
2. Check the SHA-256 (see below), then unzip into a folder you own, for example `D:\PenDevo\`.
   Avoid `Program Files`: PenDevo keeps its data next to the exe.
3. Run `pendevo.exe`. No installer, no admin rights, no Visual C++ Redistributable needed for
   PenDevo itself. Apache, PHP, MySQL and Redis need the Microsoft Visual C++ Redistributable
   (x64); PenDevo tells you when it is missing. Do not use "Run as administrator": PostgreSQL
   refuses to start with administrator rights.

Everything PenDevo creates stays in that folder: `data\` (components, config, logs, databases,
settings) and `www\` (new projects). Copy the whole folder to move it to another machine. If the
folder is not writable, PenDevo uses `%LOCALAPPDATA%\PenDevo\` instead and says so.

The zip holds `pendevo.exe`, `pendevo-cli.exe` (the `pendevo` command) and `OFL.txt`, the SIL Open Font License of the Noto Sans and Noto Sans
Mono fonts built into the app.

### "Windows protected your PC" (Unknown publisher)

PenDevo is not code-signed yet, so Windows SmartScreen may show **"Windows protected your PC"** and
"Unknown publisher" the first time you run it. This is normal for unsigned apps. Check the
SHA-256 first, then choose **More info → Run anyway**. Windows remembers the choice for that file.

PenDevo never edits other programs, never asks for admin rights and downloads components only when
you press Install, over HTTPS from their official sites, checked against their SHA-256.

### Checking the SHA-256

The `.sha256.txt` file of each release (also in the release notes) lists the SHA-256 of
`pendevo.exe` and of the zip. Compare them in PowerShell:

```
Get-FileHash .\pendevo-<version>-windows-x64.zip -Algorithm SHA256
Get-FileHash .\pendevo.exe -Algorithm SHA256
```

The `Hash` shown must equal the value in the file (upper or lower case does not matter). If it does
not, delete the download and get it again from the Releases page.

## Building

Needs Windows 10/11 x64, Rust (the toolchain is pinned in `rust-toolchain.toml`) and Visual Studio
Build Tools with "MSVC C++ x64/x86 build tools" and a Windows 11 SDK.

If your default Rust toolchain is not the MSVC one, pin it for this folder once:

```
rustup toolchain install 1.100.1-x86_64-pc-windows-msvc --profile minimal --component rustfmt,clippy
rustup override set 1.100.1-x86_64-pc-windows-msvc
```

Then:

```
cargo build -p pendevo                  # debug build
cargo build --release --locked -p pendevo
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Calls between projects (`*.localhost`)

Browsers resolve `<name>.localhost` on their own. Server-side code (PHP, Node, Bun, Composer, curl) asks
Windows instead, so PenDevo loads a small DNS preload into every Node process of a project (Node tab →
"Resolve *.localhost to 127.0.0.1 inside this project"). When a call still fails, the Logs tab shows a
Hint, and ··· → **Copy internal URL** gives `http://127.0.0.1:<port>`, which always works.

Checked by the test `server_side_localhost_matrix` (`cargo test -p pendevo-core --test all
real_services::server_side_localhost_matrix -- --ignored --nocapture`): a server listens on 127.0.0.1 only and each
client requests `http://shop-api.localhost:<port>/`.

| Client | Windows 11 (10.0.26300) | Windows 10 |
| --- | --- | --- |
| Node 24 `fetch`, `http.get`, axios, with the preload | works | not checked yet |
| Node 24 `fetch`, `http.get`, axios, without the preload | works | not checked yet |
| Bun 1.4 `fetch` and `http.get` (no preload; `--preload` and `BUN_OPTIONS` accepted) | works | not checked yet |
| PHP 7.4 to 8.6 curl (Guzzle, Laravel HTTP client, Composer) | works | not checked yet |
| PHP 7.4 to 8.6 `file_get_contents('http://…')` | works | not checked yet |
| `curl.exe` from Windows | works | not checked yet |

On this Windows 11 build the Windows resolver itself answers `shop-api.localhost` with `::1` and
`127.0.0.1`, so every client works even without the preload. Older Windows builds may not; there
the preload covers Node, and the Hint and Copy internal URL cover the rest.

## Custom domain suffix (`.test`)

Projects use `<name>.localhost` by default, which every browser resolves on its own. To use
another suffix such as `.test`:

1. Settings › Web proxy › Domain suffix: type `.test` and Save. PenDevo lists the project
   domains and aliases it renames (`shop.localhost` → `shop.test`); the `.localhost` names keep
   working through the proxy.
2. Press **Set up** in the DNS part of the same card and answer **Yes** in the Windows prompt.
   This happens once: the rule stays after restarts, and PenDevo does not ask again while it is
   right.

What Set up does: PenDevo runs a small DNS server on `127.0.0.1:53` that answers only
`<name>.test` (with `127.0.0.1`) and refuses every other name. Set up adds one Windows NRPT rule
that sends only `.test` lookups to it, with this command (also shown in Settings, to run by hand
in Command Prompt opened as administrator):

```
reg.exe import "<data>\etc\dns\pendevo-dns-rule.reg" && sc.exe control Dnscache paramchange
```

PenDevo itself never runs as administrator. **Remove** deletes the rule the same way. Suffixes that
browsers open only over HTTPS (`.dev`, `.app`, …), real domains (`.com`, …) and `.local` are
refused. While PenDevo is closed, `.test` names do not resolve; nothing else is affected.

Checked on Windows 11 Pro (build 26300): with the rule set up, Windows resolved `<name>.test` to
127.0.0.1 at once (`crates/core/tests/all/real_dns_rule.rs`).

### WordPress and a new domain

WordPress keeps its address in the database, so after a new suffix or domain it redirects to
the old one. New WordPress projects avoid this: PenDevo adds `WP_HOME` and `WP_SITEURL`, built
from the address the browser opened, to `wp-config.php`. For older projects, the Change the
domain suffix confirmation and the Domain field of a WordPress project offer to add them:

- `wp-config.php` is copied to `<data>\backups\wordpress\<project>\` first (never next to
  the file, where the web server would hand it out as text); the copy is deleted once the
  change is written.
- A read-only `wp-config.php` is made writable for the change and read-only again after.
- When the change fails, the file is put back, the copy is kept, and PenDevo says so. Add
  these lines by hand above `/* That's all, stop editing! */`:

```php
if ( ! empty( $_SERVER['HTTP_HOST'] ) ) {
    $pendevo_scheme = ( ( $_SERVER['HTTPS'] ?? '' ) === 'on' ) ? 'https' : 'http';
    define( 'WP_HOME', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
    define( 'WP_SITEURL', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
}
```

Links already saved in posts keep the old address; change them with
`wp search-replace "old.localhost" "new.test" --skip-columns=guid`.

## Local HTTPS

Settings › Web proxy › Local HTTPS › **Set up HTTPS** makes a PenDevo CA for this data folder
and asks Windows to trust it (Windows shows its own Security Warning dialog; no administrator
rights are needed). From then on every project answers at `https://<name>.localhost` (and on
a custom suffix such as `.test`) as well as on `http://`; the Open buttons use `https://`.

- The CA belongs to your Windows account: its key is encrypted with DPAPI in
  `<data>\certs\ca.json`. A data folder copied to another account or PC needs Remove and
  Set up again there.
- Each project gets its own certificate for its domain and aliases, made again when the names
  change and before it ends.
- PHP (curl, `file_get_contents`), Node and Bun on the server side trust the CA too, so one
  project can call another over HTTPS. Restart running projects after Set up.
- PHP sees `$_SERVER['HTTPS'] = 'on'` for HTTPS requests, so WordPress, Laravel and plain PHP
  build `https://` links without extra config. The proxy also sends `X-Forwarded-Proto`,
  `X-Forwarded-Host` and `X-Forwarded-Port`.
- Laravel's Vite dev server is loaded from `http://127.0.0.1:5173`; browsers treat 127.0.0.1
  as secure, so this is not mixed content.
- HTTPS uses port 443; when another program holds it, pick another HTTPS port in Settings.
- **Firefox** uses the Windows certificate store only when `security.enterprise_roots.enabled`
  is `true` (about:config). If Firefox warns about a PenDevo certificate, set it to `true`.
- **Remove** takes the CA out of Windows (Windows asks first) and deletes it and every project
  certificate; the proxy goes back to HTTP only.

## Sharing a project on the internet

**Share on the internet…** in a project's ··· menu puts a running project on the internet
through [cloudflared](https://github.com/cloudflare/cloudflared) (install it in Components
first). Anyone with the link can open the project while it is shared, so share only what you
would show in public. Sharing goes through the Web proxy, which must be running.

- **Quick link**: no account. Cloudflare gives a random `https://<words>.trycloudflare.com`
  address that ends with the share. Cloudflare limits how many quick links one network can make;
  when it refuses, wait a few minutes.
- **Your domain**: Settings › Sharing › **Connect Cloudflare** opens Cloudflare's login page;
  pick the domain to use. PenDevo creates one tunnel, `pendevo-<computer>`, and shares each
  project at a hostname such as `shop.example.com` (a DNS record is added for it). The
  certificate and tunnel files stay in `<data>\cloudflared\`. **Disconnect** deletes the tunnel;
  delete the DNS records in the Cloudflare dashboard if you no longer need them.

The project sees the public address: PHP gets `HTTPS=on` and the public host, so WordPress,
Laravel and plain PHP build links on it. Things to know:

- **Laravel with Vite's dev server** (`public/hot`): visitors get no CSS or JS. Run
  `npm run build` and stop Vite before sharing.
- **WordPress projects created before PenDevo set `WP_HOME`** keep their address in the
  database; the Share dialog offers to add the site address settings (see above).
- A share ends with **Stop sharing**, when the project stops and when PenDevo closes.

## PHP extensions

The PHP tab of a project has an **Extensions** card with a tick box for every extension in
the `ext` folder of its PHP build. PenDevo's usual list is on by default; tick or untick and
**Save** to restart php-cgi with the new `php.ini`.

**redis**, **apcu** and **imagick** do not come with PHP. The same card installs them into the
project's PHP build (PHP 7.4 to 8.5) from the PHP for Windows PECL builds, checked against a
SHA-256 that PenDevo carries for each file. Install only adds the extension to the build: tick
it in each project that needs it. imagick brings ImageMagick with it into `<php>\imagick\`.
**Remove** takes an extension out of the build again; stop the projects that use it first.

**mongodb** (the MongoDB driver) installs the same way: 2.5.10 for PHP 8.1 to 8.6 from the
driver's GitHub releases, 1.20.1 for PHP 7.4 and 8.0 from the PECL builds.

## MongoDB

Databases › **+ Add instance** › MongoDB adds an instance of an installed MongoDB build
(install builds in Components › MongoDB; 9.0, 8.3, 8.0 and 7.0 are supported, older series are
listed as end of life). Ports start at 27018, so a MongoDB already on 27017 is left alone.

- **Authentication is off by default.** The instance listens on 127.0.0.1 only, so any program
  on this computer connects without a user and nothing else can. Turn on **Authentication** in
  the instance's Config to give projects their own users and passwords; PenDevo then adds its
  own admin user, `pendevo_admin`. Projects that connect without a user stop working until
  they get one.
- The first MongoDB instance downloads **MongoDB Shell** (about 63 MB), which PenDevo uses to
  make databases and users and to stop MongoDB safely. The first **Backup** or **Import**
  downloads **MongoDB Database Tools** (about 46 MB).
- Backups are `<db>-<date>.archive.gz` files in `data\backups\<instance>\`. Import takes
  those, a plain `.archive` and a zipped `mongodump` folder, into any database name.
- **MongoDB Compass** is not part of PenDevo: install it yourself from
  [MongoDB's download page](https://www.mongodb.com/try/download/compass) (the **Get Compass**
  link on the instance page). Once it is installed, **Open in Compass** opens it with the
  instance's connection string (MongoDB 7.0 and later).
- Your own `mongod` options go in `mongod.override.yaml` (Config › Open mongod.override.yaml);
  the port, listen address, data folder and logs stay PenDevo's.
- Laravel: Copy .env gives the lines for mongodb/laravel-mongodb (`DB_CONNECTION=mongodb`,
  `DB_URI`, `DB_DATABASE`).

## Meilisearch

Databases › **+ Add instance** › Meilisearch adds a search instance of an installed Meilisearch
build (install builds in Components › Meilisearch; the newest release of the three newest lines
is offered, the two older lines marked end of life). Ports start at 7701, so a Meilisearch
already on 7700 is left alone.

- **The master key is off by default.** The instance listens on 127.0.0.1 only, so any program
  on this computer can read and change every index and nothing else can. Turn on **Master key**
  in the instance's Config: PenDevo makes a random key, and every request then needs it. Turning
  it off keeps the key, so turning it on again brings the same key back.
- Laravel Scout: install `laravel/scout` and `meilisearch/meilisearch-php` with Composer, then
  **Copy .env** on the instance page (or in the project's Connection details) gives
  `SCOUT_DRIVER=meilisearch`, `MEILISEARCH_HOST` and `MEILISEARCH_KEY`. `php artisan
  scout:import` fills the indexes; the instance page lists them with their document counts.
- **Open dashboard** opens Meilisearch's own search preview in the browser (it asks for the key
  once when the key is on).
- **Backup** makes a dump of the whole instance in `data\backups\<instance>\`. **Restore**
  replaces all the instance's data with a dump (one of its backups, or **Restore from file…**),
  after a dump of the data as it is now when **Back up first** is ticked. If the dump cannot be
  imported, the data as it was is put back.
- A data folder opens only with its own version line (1.59 data needs a 1.59 build). A newer
  build of the same line, picked in Config, upgrades the data as it starts, and the older build
  can no longer open it. To move to a new line, add an instance with it, then Backup on the old
  one and Restore from file… on the new one.
- Your own options go in `meilisearch.override.toml` (Config › Open meilisearch.override.toml);
  the address, data and dump folders, environment, master key and logs stay PenDevo's.

## Git

Components › **Git** installs Git for Windows (the newest release; Check for new versions also
offers the two lines before it). Pick it on **Terminal PATH** to make `git` the one new
terminals run, ahead of another Git on your user PATH; only its `cmd` folder goes on PATH, not
Git's Unix tools. Project terminals always get the newest installed Git. PenDevo leaves out
Git's HTML manual, so use `git <command> -h` instead of `git help`, and it never touches your
`~/.gitconfig` or stored credentials.

## Size and build time

Measured on a 20-thread machine, at milestone 1 (empty window, no fonts yet) and at milestone 7 (every screen, fonts and icons embedded):

| What | Milestone 1 | Milestone 7 |
| --- | --- | --- |
| `pendevo.exe` (release, stripped) | 10.7 MB | 17.4 MB |
| Debug build, first time | 1 min 30 s | 1 min 48 s |
| Debug build after changing one app file | about 2 s | about 3 s |
| Release build, first time | 1 min 10 s | 1 min 27 s |
| Release build after changing one app file | | 27 s |
