# Getting started

This page takes you from the download to a first project open in your browser, and then explains how PenDevo updates itself. Words in a [glossary](README.md#glossary) link are explained there, each with an example.

## Install

<a id="install"></a>PenDevo needs no installer and no administrator rights.

1. Open the [Releases](https://github.com/pencodio/pendevo/releases) page and download two files of the newest release: `pendevo-<version>-windows-x64.zip` and `pendevo-<version>-windows-x64.sha256.txt`.
2. [Check the SHA-256](#checking-the-sha-256) of the zip.
3. Unzip it into a folder you own, for example `D:\PenDevo\`. Do not use `Program Files`: PenDevo keeps its data next to `pendevo.exe`, and a folder that you cannot write to makes PenDevo use another place (see [The data folder](#data-folder)).
4. Run `pendevo.exe`. If Windows shows ["Windows protected your PC"](#windows-protected-your-pc), read that section first.

The zip holds these files:

| File | What it is |
|---|---|
| `pendevo.exe` | The app. |
| `pendevo-cli.exe` | The `pendevo` command for scripts and AI tools. See [The `pendevo` command](command.md) (what the [command](README.md#the-pendevo-command) is and how to turn it on). |
| `OFL.txt` | The SIL Open Font License of the Noto Sans and Noto Sans Mono fonts built into the app. |
| `LICENSE` | The licence of PenDevo, when the release has one. |

Some programs that PenDevo runs need Microsoft's Visual C++ libraries (the [VC++ runtime](README.md#vc-runtime), also called the Redistributable): Apache, PHP, MySQL and Redis need the x64 package. PenDevo itself does not. When a program needs a library that Windows does not have, PenDevo tells you after you install it: "a DLL it needs is missing. Install the latest Microsoft Visual C++ Redistributable (x64) from Microsoft, then install again."

Do not use **Run as administrator** on `pendevo.exe`. PostgreSQL refuses to start with administrator rights. If it happens, PenDevo says: "PostgreSQL does not run with administrator rights, so ... did not start. Close PenDevo and open it again without "Run as administrator"."

Only one PenDevo runs at a time in a Windows session. If you start a second one, PenDevo asks you to close the first one, or offers to show the running window ("PenDevo is already running from ..."). If the first one is still closing, it asks you to wait a few seconds.

### "Windows protected your PC"

<a id="windows-protected-your-pc"></a>PenDevo is not code-signed yet. Windows [SmartScreen](README.md#smartscreen) may therefore show **Windows protected your PC** and "Unknown publisher" the first time you run `pendevo.exe`. This is normal for a program without a signature. Check the SHA-256 first, then choose **More info** and **Run anyway**. Windows remembers the choice for that file.

PenDevo never edits other programs and never asks for administrator rights. It downloads components only when you press an install button, over HTTPS from their official sites, and checks each download against its SHA-256.

### Checking the SHA-256

<a id="checking-the-sha-256"></a>A [SHA-256](README.md#sha-256) is a checksum: a long number that is the same only for the exact file it was made from. The `.sha256.txt` file of each release (the release notes show the same numbers) lists the SHA-256 of `pendevo.exe` and of the zip. Compare them in PowerShell, from the folder that holds the download:

```
Get-FileHash .\pendevo-<version>-windows-x64.zip -Algorithm SHA256
Get-FileHash .\pendevo.exe -Algorithm SHA256
```

The first command checks the zip right after the download. Run the second one after you unzip, in the folder that holds `pendevo.exe`. Each `Hash` must equal the value for that file in the `.sha256.txt` file; upper or lower case does not matter. If it does not match, delete the download and get it again from the Releases page.

## First start

<a id="first-start"></a>On the first start PenDevo shows the Projects page with its sidebar locked and "Loading…" under the title, while a line of text names the step: for example "Reading settings…", "Reading projects…", "Scanning components in bin…" or "Preparing the pages…". This takes a moment, longer on a hard disk. The window opens at 1100 by 640 points, which is also its smallest size; PenDevo remembers its size and place for the next start.

Everything PenDevo runs listens on `127.0.0.1` only (the [loopback](README.md#loopback) address), so nothing it starts can be reached from your network.

### Install the Web proxy

PenDevo opens every project at an address such as `http://shop.localhost`. The [Web proxy](README.md#web-proxy) is the one Nginx program that answers these addresses and passes each to its project. Without it, no project can be opened. When no Nginx build is installed, PenDevo asks you to install it first, in a dialog named **Install the Web proxy**.

![Install the Web proxy](images/install-proxy.png)

Press **Install Nginx** (the button shows the version). The dialog shows the download with a progress bar and a **Cancel** link. It has no close button, and **Esc** does nothing. **Quit PenDevo** asks you first ("PenDevo needs the Web proxy") and then closes PenDevo; open it again when you want to install Nginx. If the download fails, the dialog shows the reason and the button reads **Retry**. When the install ends, the Web proxy starts by itself. If PenDevo has no version list with Nginx (you were offline on the first start), the dialog says in red "The version list has no Nginx. Check that this PC is online, then open PenDevo again."

### Install the basics

<a id="install-the-basics"></a>With nothing but the Web proxy installed and no project yet, the Projects page shows a box named **Install the basics**.

![The first-run box on the Projects page](images/first-run.png)

It offers three [components](README.md#component), each with its version and download size:

- **PHP** (the newest supported NTS x64 build, with [Composer](README.md#composer)), for PHP projects. [NTS](README.md#nts) means Non-Thread-Safe, the PHP build that PenDevo runs through FastCGI.
- **Node.js** (the newest LTS, with npm and corepack), for Node.js projects.
- **MySQL** (the newest 8.4), as one [instance](README.md#instance) on port 3307, created after the download.

Nothing is ticked at first. Tick what you need, then press **Install N components** (for example **Install 2 components**). The button line says how much PenDevo will download ("Nothing ticked yet" until you tick one). Each row shows its own progress. A row that was cancelled or failed shows **Retry**; **Dismiss** removes the box. **Choose versions…** opens the Components page, where you pick other versions and install anything else.

PenDevo downloads each component from its official site into `<data>\bin`, over HTTPS, and checks its SHA-256 first. The box goes away once a project exists or another component is installed. Everything it offers is also on the Components page.

The line at the bottom of the window shows the latest notable event, such as "Project shop created." On the first start, before anything has happened, it welcomes you and names the two folders: "Welcome to PenDevo · data in D:\PenDevo\data, projects in D:\PenDevo\www".

## The data folder

<a id="data-folder"></a>Everything PenDevo makes stays in one folder, so you can move or copy it. Next to `pendevo.exe` PenDevo creates:

- `data\`, the [data folder](README.md#data-folder), with the installed builds (`bin\`), the settings of each project (`projects\`), generated config (`etc\`), the logs (`logs\`), database files (`databases\`), backups (`backups\`), the certificates and the `path\` folder of the [Terminal PATH](README.md#terminal-path).
- `www\`, the [projects folder](README.md#projects-folder), where new projects go. A new project `shop` becomes `www\shop`.

Copy the whole folder to move PenDevo to another machine. **Settings** shows both folders on its **General** tab. The projects folder is changed there; the data folder is only shown.

If the folder that holds `pendevo.exe` is not writable (for example `Program Files`), PenDevo uses `%LOCALAPPDATA%\PenDevo\` instead. **Settings** › **General** shows the data folder it uses, and **Copy diagnostics** marks it "(fallback: the root folder is not writable)". If that is not possible either, it stops and says: "The PenDevo folder is not writable and LOCALAPPDATA is not set. Move pendevo.exe to a folder you can write to, such as D:\PenDevo\."

If you set the environment variable `PENDEVO_HOME` to a folder, PenDevo uses that folder as its root.

<a id="folder-warnings"></a>Keep the folder out of OneDrive or another synchronised folder, and avoid long paths, spaces and non-ASCII characters in it. PenDevo checks the data folder and the projects folder for you. **Settings** › **General** shows a line in amber under **Projects folder** for each problem it finds, and **Copy diagnostics** lists the same lines. Nothing is blocked; the lines only warn.

| Warning | Why it matters | What to do |
|---|---|---|
| The data folder is inside OneDrive: sync locks node_modules and database files. Use a short path outside it, such as D:\PenDevo\. (Also Dropbox and Google Drive.) | The sync program locks files while PenDevo and your projects write them. | Move the PenDevo folder, or pick another projects folder. |
| The projects folder has spaces in the path, which break some native module builds. A short path such as D:\PenDevo\ avoids this. | Some npm packages build native code with tools that fail on spaces. | Use a folder without spaces. |
| The data folder has characters other than plain English letters in the path (such as é or ü), which break some native module builds. … | The same tools fail on such characters. | Use a folder with plain letters. |
| The projects folder path is longer than 45 characters: deep node_modules folders can pass Windows' 260-character limit. … | Deep `node_modules` paths can grow past what Windows allows. | Use a short folder, such as `D:\PenDevo\`. |

A problem that both folders have is one line that names "the data and projects folders".

![Settings, General, with the folder warnings](images/settings-folder-warnings.png)

## Your first project

<a id="first-project"></a>This example makes a PHP project, starts it and opens it in the browser. Install PHP first, from **Install the basics** or the Components page.

1. Press **+ New project** (or `Ctrl+N`). The dialog **New project** opens.

   ![The New project dialog](images/new-project.png)

2. Pick the template **Blank** and type a **Name**, for example `hello`. The **Folder** becomes `www\hello` in the [projects folder](README.md#projects-folder). The **Domain** is `hello` with the [domain suffix](README.md#domain-suffix) beside it, `.localhost` unless you changed it in Settings.
3. Leave **PHP version** and **Web server** as they are. A version marked "(download)" is downloaded when you create the project.
4. Press **Create project**. (With the box "Open a terminal in the folder after creating" ticked, the button reads **Create and open terminal**; PenDevo then also opens a terminal in the new folder.) The toast "Project hello created." appears.
5. A Blank PHP project is an empty folder: PenDevo writes nothing into it. Make a file `index.php` in `www\hello` with this content:

   ```php
   <?php phpinfo();
   ```

6. The project shows in the list as **Stopped**. Press **Start**. PenDevo starts it and opens `http://hello.localhost` in your browser. While the project starts, the browser shows the [start page](README.md#start-page) ("Starting…"); then your page appears.

The row now shows **Running** with **Open** and **Stop**. **Open** opens the address again, and **Stop** stops the project. The **···** menu on the row has the rest, such as **Open folder**, **Open in editor**, **View logs** and **Delete project…**. The next pages of this guide explain the templates and all rules of a new project: [Projects](projects.md).

`.localhost` names need nothing in the Windows [hosts file](README.md#hosts-file); modern browsers send them to your own PC.

## Updates

<a id="updates"></a>PenDevo can update itself. It never downloads an update until you press **Update and restart**.

### The daily check

PenDevo asks GitHub once a day if there is a newer release. The first check runs about a minute after PenDevo starts, so it never slows the start. If it fails (you are offline, for example), PenDevo tries again after an hour. Pre-releases and drafts are never offered. You can turn the daily check off with the box **Check for updates once a day** in **Settings** › **General** › **Updates**. The same group has **Check for updates**, which checks at once, and a line with the result, for example "Checked today at 09:00: PenDevo 0.3.0 is available." or "Checked today at 09:00: this is the newest version." If a check cannot finish, the line says "Cannot check for updates:" and the reason.

When a newer release exists, a blue box **Update available** with the version appears at the bottom of the sidebar. Click it to open the Updates group.

![The Updates group with a newer release](images/update-available.png)

The blue box in the group shows the version, the day it was published, the size of the download, the release notes and three choices: **Update and restart**, **Skip this version** and **Release page** (opens the release on GitHub).

### Update and restart

**Update and restart** opens a confirmation. It names the file it will download and its size, and lists what it will stop now and start again after the restart: the Web proxy, running projects, database instances and Mailpit.

![The update confirmation](images/update-confirm.png)

Press **Update and restart** again to go on, or **Cancel**. Then PenDevo:

1. downloads the zip of the release (you can cancel while it downloads);
2. checks its size and SHA-256 against the release manifest, a small file of the release that holds both;
3. stops projects, databases and services;
4. replaces its own files and restarts.

Nothing is changed until the download has passed the check. If the download does not match, PenDevo deletes it and shows "The download does not match the release manifest" with the expected and the found value. If the download fails, or PenDevo cannot replace its files (its folder is not writable, or it runs under another name than `pendevo.exe`), nothing is changed, what ran is started again, and the dialog explains why. **Try again** repeats the update. Your projects, databases and settings are not touched by an update.

If the new version does not start, the next launch goes back to the old version by itself. PenDevo then shows **The update did not start** with the reason. **OK** closes it; **Skip this version** also stops PenDevo from offering that version again. What ran before the update is started again in both cases.

### Skip this version

**Skip this version** hides the update and the blue box for that version only. A newer release is offered again. You can still use **Check for updates** and the release page.

### The "very old" notice

<a id="very-old-notice"></a>A PenDevo build keeps the day of its release. More than six calendar months after that day, a yellow line appears at the top of the Projects page:

![The notice for an old PenDevo](images/old-build-notice.png)

"This PenDevo is from 12 May 2026, over 6 months old. Update to get new builds and fixes." The line has three choices:

- **Check for updates** runs the check and opens **Settings** › **General** at the Updates group.
- **Hide for 30 days** hides the line for 30 days.
- The **×** button hides the line until PenDevo starts again.

The line does not appear while a newer release is known (the sidebar box shows it instead), and not for 30 days after a check found that your PenDevo is the newest. Nothing is downloaded by itself.
