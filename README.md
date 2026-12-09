<p align="center">
  <img src="design/pendevo-icon-pack/png/pendevo-128.png" alt="PenDevo logo" width="128" height="128">
</p>

<h1 align="center">PenDevo</h1>

<p align="center">A local dev environment for Windows: PHP and Node.js projects, databases and a web server, each on its own versions and ports.</p>

<p align="center">
  <a href="https://github.com/pencodio/pendevo/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/pencodio/pendevo"></a>
  <img alt="Windows x64" src="https://img.shields.io/badge/Windows-x64-0078D6">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-green"></a>
</p>

![The Projects page: ten projects on different PHP, Node.js and Bun versions, eight of them running](docs/guide/images/projects-hero.png)

## Why PenDevo

- **Built for AI coding tools.** The `pendevo` command works from any terminal and never asks a question. `pendevo create` reads a repository and picks PHP, Node.js, extensions and databases, and with `--dry-run --json` it says where each choice came from. Every command has `--json` output, passwords stay out of it, and **Copy AI rules** gives your AI tool the rules for using it.
- **No hosts file to edit.** `<name>.localhost` works in your browser on its own. A custom suffix such as `.test` needs one Windows DNS rule, set up once with one prompt. PenDevo never runs as administrator.
- **Local HTTPS without setup.** One button makes a certificate authority that Windows trusts, and every project then answers on `https://`.
- **Each project on its own versions.** PHP, Node.js, web server and ports are chosen per project, and two projects can run different PHP versions at the same time.
- **A stopped project starts when you open its link.** The browser shows a "Starting…" page and opens the project when it is ready.
- **Sharing over the internet.** Put a running project on a public link, with a QR code for your phone.

## Highlights

### New project, with its templates

Blank PHP, Node.js or Bun, Laravel, WordPress, Joomla, Next.js, Nuxt, Vite, or a folder you already have. PenDevo checks the name, the folder and the versions before it makes anything.

![The New project dialog](docs/guide/images/new-project.png)

### A stopped project starts from its link

Open `https://shop.localhost` while `shop` is stopped. PenDevo starts the database, PHP and the web server and shows each part as it comes up.

![The start page: Starting shop.test, with each part and its state](docs/guide/images/start-page.png)

### Databases

MySQL, MariaDB, PostgreSQL, MongoDB, Redis and Meilisearch, as many instances as you like, each on its own port. Create, back up, restore and import from one page.

![The Databases page with a PostgreSQL instance](docs/guide/images/databases-postgresql.png)

### Share a project

Share a running project on a public address and open the link on your phone with its QR code.

![A shared project and the Copy link popup with the QR code](docs/guide/images/share-qr.png)

### Components

Install PHP, Apache, Nginx, Node.js, Bun, databases and more from one page, several versions side by side, each downloaded over HTTPS and checked against its SHA-256. Copy in a build you have already and press **Rescan**.

![The Components page with installed builds](docs/guide/images/components.png)

### Terminal PATH and the `pendevo` command

Choose which PHP, Node.js and Git every new terminal gets, and turn on the `pendevo` command for scripts and AI tools.

![The Terminal PATH page with the pendevo command on and Copy AI rules](docs/guide/images/terminal-path-command.png)

## Install

1. Download `pendevo-<version>-windows-x64.zip` and `pendevo-<version>-windows-x64.sha256.txt` from the [Releases](https://github.com/pencodio/pendevo/releases) page.
2. Check the SHA-256 and unzip into a folder you own, for example `D:\PenDevo\`. Avoid `Program Files`: PenDevo keeps its data next to the exe.
3. Run `pendevo.exe`. No installer and no administrator rights. If Windows shows **"Windows protected your PC"**, choose **More info**, then **Run anyway**.

The steps in full, with the SHA-256 check and what the zip holds: [Getting started](docs/guide/getting-started.md).

## Quick start

1. Start `pendevo.exe`. Install the Web proxy when it asks, then the basics it offers.
2. Press **+ New project**, pick a template (a **Blank** folder is empty until you add files) and press **Create project**.
3. Press **Start**: the project opens in your browser at `http://<name>.localhost`. **Open** opens it again later.

The steps in full, with a first PHP project: [Your first project](docs/guide/getting-started.md#first-project).

## The guide

The full guide is in [docs/guide](docs/guide/README.md), with a glossary of every unusual word.

- [Getting started](docs/guide/getting-started.md): download, first start, updates.
- [Projects](docs/guide/projects.md): templates, domains, local HTTPS, sharing.
- [Databases and other instances](docs/guide/databases.md)
- [Components, services, Terminal PATH, the tray and Settings](docs/guide/components-services-settings.md)
- [The `pendevo` command](docs/guide/command.md)
- [Adding by hand](docs/guide/adding-by-hand.md)
- [Troubleshooting](docs/guide/troubleshooting.md)

## Building from source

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

The pictures in the guide are made again with `powershell -ExecutionPolicy Bypass -File scripts\guide-screenshots.ps1`.

## Security

PenDevo runs as you, listens on this PC only and downloads only when you ask. Read [SECURITY.md](SECURITY.md) for what it does, what it does not do, and how to report a problem.

## Licence

PenDevo is under the MIT License: see [LICENSE](LICENSE). The Noto Sans and Noto Sans Mono fonts built into the app are under the SIL Open Font License (`OFL.txt` in the release zip).
