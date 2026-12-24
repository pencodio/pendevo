# Projects

This page explains how to make a project, what PenDevo refuses and changes when it does, and how to use the project page, domains, local HTTPS, parked folders, the project check, Start with and sharing. Words in a [glossary](README.md#glossary) link are explained there, each with an example. For the first project step by step, see [Getting started](getting-started.md#first-project).

A [project](README.md#project) is a folder that PenDevo runs for you with its own domain, ports and builds. For example, the folder `D:\PenDevo\www\shop` becomes the project `shop`, which opens at `http://shop.localhost`.

## Rules when you create a project

<a id="rules-when-you-create-a-project"></a>PenDevo checks what you type or pick before it makes a project. A rule either refuses something, or changes something for you. This section lists every rule, with the message exactly as PenDevo shows it, and how to get past it. A part of a message in `{braces}` here stands for a name, a path or a number that PenDevo fills in.

The same rules apply in three places:

- the **New project** dialog (see [New project](#new-project));
- the `pendevo create` command, which also takes the choices as options (see [`pendevo create`](command.md#create) and the [command](README.md#the-pendevo-command)); some messages below are written for it and say so;
- [parked folders](#parked-folders), where PenDevo makes the project for you. A parked folder never stops with an error: PenDevo gives the project a number or skips the folder, and says why.

In the dialog, a rule that fails turns **Create project** grey, and a red line in the footer says why. The line stays empty while the **Name** is empty. A check that only the engine can make, such as a folder that is not empty, shows its message in the same place after you press **Create project**. Nothing is made when a rule refuses.

### The name

<a id="rules-name"></a>The **Name** is one to 40 characters: lowercase letters `a-z`, digits and `-`. It cannot start or end with `-`. PenDevo turns the letters you type into lowercase by itself. The name becomes the project's folders of settings and logs (`etc\<name>`, `logs\<name>`, `projects\<name>` in the [data folder](README.md#data-folder)), the default folder name and the default domain. The limit of 40 keeps paths under Windows' limit of 260 characters.

| Message | When | How to get past it |
|---|---|---|
| The name is empty. | Nothing typed. | Type a name. |
| The name is longer than 40 characters. | More than 40 characters. | Use a shorter name. |
| Use only lowercase letters a-z, digits and '-'. | A space, an underscore, a dot or another character. | Replace it with `-`, for example `my-shop`. |
| The name cannot start or end with '-'. | `-shop` or `shop-`. | Remove the `-` at the start or end. |
| "{name}" is used by PenDevo itself; pick another name. | A reserved name: `proxy`, `pendevo`, `adminer`, `mailpit`, `lib`, `localhost`, or a Windows device name (`con`, `prn`, `aux`, `nul`, `com1` to `com9`, `lpt1` to `lpt9`). | Pick another name. PenDevo uses the reserved ones for its own folders and routes, and Windows cannot make a folder with a device name. |
| A project named {name} already exists. (dialog) · The name {name} is already used by {other}. (engine) | The name is taken. | Pick another name. Each project has one folder of settings and logs, so a name is used once. |

For `pendevo create` the message for a taken name reads: "A project named {id} already exists. Give another name with --name, or run pendevo describe {id}." In a parked folder the project gets a number instead (`api-2`, `api-3`). When every number up to the limit is taken, PenDevo skips the folder and says: "The names {id} to {id}-{N} are all used by other projects. Rename the folder to add it."

With **Existing folder**, PenDevo makes the name from the folder: `My Shop (old)` becomes `my-shop-old`. A folder name that cannot become a valid name is skipped in a parked folder with: "\"{folder_name}\" cannot be a project name: {message} Rename the folder to add it."

### The folder

<a id="rules-folder"></a>The **Folder** is where the code lives. By default it is `<projects folder>\<name>`, in the [projects folder](README.md#projects-folder) (`www` next to `pendevo.exe`). It follows the name until you type or pick another folder.

- **A template that makes files needs a new or empty folder.** This holds for [Blank](README.md#blank), Laravel, Next.js, Nuxt, Vite, WordPress and Joomla. PenDevo never writes over your files. The message is "{path} is not empty. Use Existing folder to add it as a project." For `pendevo create` it is: "{} is not empty. To add the code in it, run pendevo create in that folder without --template (Existing folder); otherwise give an empty or new folder with --folder." To get past it, empty the folder, pick another one, or choose [**Existing folder**](README.md#existing-folder) to add the code that is there.
- **Existing folder needs a folder that exists.** The messages are "That folder does not exist." and, before you pick one, "Pick the folder that holds the project's code." In the dialog an empty field reads "Pick a folder for the project." The engine says "{path} does not exist. Pick the folder that holds the project."
- **A folder belongs to one project.** The message is "That folder belongs to the project {}." For `pendevo create`: "{} is already the project {}. Run pendevo describe {} to see it, or pendevo config {} to change it." Upper or lower case and a `\` at the end do not matter. Only [Duplicate](#duplicate) shares a code folder, on purpose. To get past it, pick another folder, or open the project that already uses it.

### What an Existing folder must hold

<a id="rules-existing-folder"></a>**Existing folder** adds code you already have. PenDevo reads the folder and changes nothing in it. See [Existing folder](#existing-folder). The folder must hold something PenDevo can run:

- "That folder has nothing PenDevo can run: no composer.json, PHP files, package.json or HTML files. Add the code first, or pick a template."
- "That folder holds a project PenDevo does not run: {}. PenDevo runs PHP, Node.js and Bun projects and static HTML." The `{}` names what PenDevo found: Python, Go, Ruby, Rust, Java or .NET.
- For `pendevo create`, a `package.json` without a `dev` or `start` script gives: "{} has a package.json without a dev or start script, so PenDevo does not know how to start the app. Give its start command with --command, such as --command \"node server.js\"; the app must listen on the port in the PORT variable." In a parked folder the project is made as [Not set up](README.md#not-set-up) instead.

PenDevo changes the runtime by itself to fit the folder: a `bun.lock` means Bun; a `package.json` without PHP files means Node.js; a `composer.json` or a `.php` file means PHP; a folder with only HTML files means PHP serving the files. You can still pick another runtime.

### The domain and aliases

<a id="rules-domain"></a>The **Domain** field takes only the name. The [domain suffix](README.md#domain-suffix) stands fixed beside it: `.localhost` unless you changed it in **Settings** › **Web and domains**. An [alias](README.md#alias) is another name for the same project. See [Domains and aliases](#domains-and-aliases) for what they do.

- Each part between dots uses lowercase `a-z`, digits and `-`, one to 63 characters, and does not start or end with `-`. PenDevo trims the text and makes it lowercase.
- A name typed without the suffix gets it. A typed `.localhost` stays.
- Aliases are separated by commas or spaces, and each is read like a domain.

| Message | When |
|---|---|
| The domain may use a-z, 0-9 and -. | The domain field holds another character. |
| {domain} needs a suffix, for example {domain}.localhost. | A full name was needed and has no suffix. |
| Add a name in front of .{suffix}. | Only a suffix was typed. |
| {domain}: use lowercase letters a-z, digits and '-' between the dots. | A part has a bad character. |
| The alias {} is not a valid name. | An alias in the list is not a valid name. |
| {domain} is used by PenDevo's Adminer. | `adminer` is the route of the Adminer page. Pick another name. |

**A name must end in the suffix or in `.localhost`.** The message is "{domain} must end in .{suffix} or .localhost: other names never reach PenDevo and get no certificate." With the suffix `.localhost` it reads "{domain} must end in .localhost: other names never reach PenDevo and get no certificate." Under **Aliases** the text turns red, **Save and restart** stays grey and a red note shows in the footer. Names already saved are not checked again. To get past it, end the alias in the suffix or in `.localhost`, or remove it. A name such as `shop.example.com` never reaches PenDevo, because the browser asks the internet for it.

**A name is used once.** The messages are "{domain} is already used by {other}." and "{name} is used by the project {}." A name that clashes only through its `.localhost` twin gives: "{domain} clashes with {theirs} of {other}: the proxy answers both on {shared}, so only one project could get it. Pick another name." In the dialog: "{name} clashes with {theirs} of the project {}: the proxy answers both on {shared}." For example, with the suffix `.test`, `shop.test` and `shop.localhost` are one name to the Web proxy, because the [Web proxy](README.md#web-proxy) (the one Nginx program that sends each domain to its project) answers every `.test` name also as its `.localhost` [twin](README.md#localhost-twin). Names that clashed before you read this page still load.

The rules for the suffix itself are under [The domain suffix](#the-domain-suffix).

### What a template needs

<a id="rules-template-needs"></a>Each [template](README.md#template) runs on a PHP, Node.js or Bun runtime and has needs of its own. The templates are explained in [Templates](#templates).

- **Laravel needs Node.js.** Laravel builds its CSS and JS with [Vite](README.md#vite-hmr-public-hot), a development server and build tool for JavaScript (for example, `npm run dev` starts it). The Node.js list has no **None**. The messages: "Laravel needs a Node.js version for Vite. Pick one, or install Node.js in Components." The field says "Required: Laravel builds its CSS and JS with Vite." For `pendevo create`: "Laravel needs a Node.js for Vite; leave out --node none." For `pendevo config`: "{name} is a Laravel project and needs a Node.js for Vite." Install Node.js on the Components page, then pick it.
- **Laravel needs Composer 2.** "Laravel needs Composer 2. Install it in Components." PenDevo checks this before it downloads anything. If the catalog (the list of builds that PenDevo knows from the official download sites; see [Versions and builds](#rules-versions)) has no Composer version: "Laravel needs Composer, and the catalog has no Composer version."
- **Node.js must be new enough.** Next.js needs `>=20.9.0`, Vite and Laravel need `^20.19.0 || >=22.12.0`, and Nuxt needs `^22.22.3 || ^24.15.0 || >=26.0.0`. Builds that do not fit are left out of the list. A default that does not fit is replaced by the newest one that does. A grey line says so: "{who} needs Node.js {}; older builds are not offered." (`{who}` is Vite for Laravel.) For `pendevo create`: "The {} template needs Node.js {}, and {} is older. Pick a newer one with --node (pendevo create --list shows them)."
- **The new project is checked after the scaffolder.** A [scaffolder](README.md#framework-scaffolder) is the tool that makes a framework's files, such as `create-vite`. When it has run, PenDevo reads `engines.node` in the new `package.json`. When it does not fit the Node.js you picked, PenDevo stops, removes the files it made and says: "This {template} needs Node.js {range}; the project uses {version}. Install Node.js {major} in Components and create it again." **Blank** and **Existing folder** are never refused this way; the [project check](#project-check) notes it instead.
- **A template and its runtime must fit.** "The {template} template runs on {needs}. Pick a {needs} version." Laravel, WordPress and Joomla run on PHP; Next.js, Nuxt and Vite run on Node.js or Bun. For `pendevo create`: "The {} template runs on PHP; leave out --js and --bun." · "The {} template runs on Node.js or Bun; leave out --php and --web-server." · "--php and --web-server go with a PHP project, and this one runs on Node.js or Bun." · "--bun goes with a Node.js or Bun project, not a PHP one." · "--js takes node or bun, not \"{other}\"." · "--vite takes react or vue, not \"{other}\"." · "--vite goes with --template vite." · "There is no template \"{word}\". The templates are {}."

### Versions and builds

<a id="rules-versions"></a>A [build](README.md#build) is one installed folder of a [component](README.md#component), for example `bin\php\php-8.4.16-nts-Win32-vs17-x64`. The **catalog** is the list of builds that PenDevo knows from the official download sites. The **Check for new versions** button on the Components page reads it again. A build that is in the catalog but not installed shows "(download)" in the list. PenDevo downloads it first, as the first step of the create, and checks its [SHA-256](README.md#sha-256) (a checksum that proves the file is the one expected). You can press **Cancel** while it downloads.

| Message | How to get past it |
|---|---|
| No PHP version is installed or in the catalog. | Install PHP on the Components page, or press **Check for new versions** there. |
| No {} version is installed or in the catalog. | The same for the web server, Node.js or Bun the message names. |
| {} {version} is not installed and not in the catalog. Pick another version. | Pick another version. |
| {kind} {version} is not in the catalog. Check for new versions first. | Press **Check for new versions** on the Components page, then try again. |
| Cannot read the latest {cms} release: {message}. Try again later. | WordPress or Joomla could not be looked up. Check your internet connection. |
| The download of {url} is damaged (expected checksum {expected}, got {actual}). Try again. | The download did not match its checksum and was thrown away. Try again. |

### Ports

<a id="rules-ports"></a>A [port](README.md#port) is a number that a program listens on. PenDevo gives a PHP project a **Backend port** (the port of its web server, from 8080 up) and one php-cgi port per [PHP worker](README.md#php-cgi-fastcgi-php-workers) (from 9100 up). A Node.js or Bun project gets an **App port** (from 3000 up). **Auto** picks the first free port. You can change the start of each range in **Settings** › **Ports and network**. A port is free when `127.0.0.1` lets PenDevo use it. A port saved in any project is never given twice, and a project that is being created counts as taken.

| Message | When |
|---|---|
| The port must be a number from 1 to 65535. | The **Backend port** or **App port** field holds something else. |
| Port {port} is used by another program. Pick another port or leave it on Auto. | The port you typed is busy. Another program holds it. |
| Port {} is used by another program. Pick another port. | The same message when you save on the project page. |
| Port {port} is already reserved by {other}. Use Reassign ports. | Another project saved that port. |
| Port 0 is not a valid port. | A saved port is 0. |
| Port {port} is used twice in this project. | The backend port and a php-cgi port are the same. |
| A PHP project needs at least one PHP worker. | **PHP workers** is 0. |
| The web root {} must be a folder inside the project. | The **Web root** points outside the project folder. |
| No free port from {start} upwards. Free some ports or pick another range in Settings. | **Auto** found no free port. |

### Start with

<a id="rules-start-with"></a>[Start with](#start-with) names database instances that a project starts first. An [instance](README.md#instance) is one running copy of a database engine, for example `mysql-8.4` on port 3307. The checks are made by `pendevo create` and when a project loads:

- "There is no database instance named {name}. Run pendevo list to see them, or add one on PenDevo's Databases page."
- "Several {}{version} instances fit ({}): ask the user which one the project uses, then give it with --start-with NAME (with the other instances it needs)."
- When a name that a project uses no longer exists, PenDevo skips it and says: "{project}: Start with names {name}, which is not a database instance any more; it is skipped".

### Only for the `pendevo` command

<a id="rules-command-options"></a>These checks belong to options of [`pendevo create`](command.md#create) and [`pendevo config`](command.md#config) and are explained with the command:

- "--web-server takes apache or nginx, optionally with a version: --web-server nginx@1.28, not \"{typed}\"."
- "No {} build is installed, and switching does not download one. Name the version to download, such as --web-server {word}@{example}, or install one first: pendevo components install {word}."
- "--write-env goes with an existing folder: it fills the .env from the folder's .env.example. Leave it out with --template." · "--write-env had nothing to write: the folder has no .env.example and the project gets no database or service." · ".env.example could not be read, so its services were left out."
- "--web-root takes a folder inside the project folder, such as public, not \"{root}\"."
- "The app must listen on the port PenDevo gives it: put {port} in the command where the port goes, or have the app read the PORT variable." · "PenDevo does not know this framework, so it cannot add the port to the start command: make sure the app listens on the port in the PORT variable (PenDevo sets it), or give the command with --command and {port} where the port goes."

### Parked folders

<a id="rules-parked-folders"></a>The rules for the folders you park, and for the subfolders PenDevo skips, are in [Parked folders](#parked-folders).

### Delete and duplicate

<a id="rules-delete-duplicate"></a>The messages of **Delete project…** and **Duplicate with another version…** are in [Delete](#delete) and [Duplicate](#duplicate).

## New project

<a id="new-project"></a>Press **+ New project** (or `Ctrl+N`) on the Projects page. The dialog **New project** opens. For a first project with every step, see [Getting started](getting-started.md#first-project). This section explains each part of the dialog.

![The New project dialog](images/new-project.png)

The dialog has these parts, from top to bottom:

| Part | What it does |
|---|---|
| **Template** | Eight tiles: **Blank**, **Joomla**, **WordPress**, **Laravel**, **Next.js**, **Nuxt**, **Vite** and **Existing folder**. Each says what it needs under its name, for example "Composer · PHP" or "React or Vue". See [Templates](#templates). |
| **Name** | The name of the project. See [the name](#rules-name). |
| **Folder** and **Browse** | Where the code goes. **Browse** opens a folder picker. See [the folder](#rules-folder). |
| **Domain** | The name in the address, with the [domain suffix](README.md#domain-suffix) fixed beside it, such as `.localhost`. |
| **Aliases** | Other names for the same project, optional, for example `j5.localhost`. |
| **Runtime** | **PHP**, **Node.js** or **Bun**. A template that needs PHP (Joomla, WordPress, Laravel) does not show this row, and Next.js, Nuxt and Vite offer only **Node.js** and **Bun**. |
| **PHP version**, **Web server** | For a PHP project: the PHP build, **Apache** or **Nginx**, and the version of the web server. |
| **Node.js version** or **Bun version** | For a Node.js or Bun project: the build to use. |
| **Framework** | Only for **Vite**: **React** or **Vue**. |
| **Backend port** or **App port** | The port of the project. It says **Auto** with the number PenDevo will take; leave it empty to use that number. See [ports](#rules-ports). |
| **Node.js version** (PHP projects) | An optional Node.js for `npm` commands. See [Node.js for PHP projects](#node-for-php). |
| **Start with** | Database [instances](README.md#instance) the project starts first. See [Start with](#start-with). |
| **On start** and **Edit** | One line that says what runs when the project starts, and a button for [On start commands](#on-start-commands). |
| A grey line | "Mail from PHP goes to [Mailpit](README.md#mailpit) (:1025). Create databases in **Databases**." A Node.js or Bun project gets only the second sentence. |
| A note | What the template does (see the next section). |

**Create project** makes the project. **Cancel** closes the dialog. While a project is being made, the footer shows the step, with a percentage during a download, and **Cancel** stops it. A cancelled create removes what it made. It removes the folder only when this create made it, so a folder that was there before stays.

When the project is made, a [toast](README.md#toast) says "Project {name} created." and the project shows in the list as **Stopped** (or **Not set up**, see [Blank](#blank-node-or-bun)).

The dialog keeps the **Name**, **Folder** and **Domain** in step until you edit one of them: type a name and the folder and domain follow it. (With **Existing folder** the name follows the folder instead.) The suffix beside **Domain** is read from **Settings** › **Web and domains**; the default builds and ports come from **Settings** › **New projects** and **Ports and network**.

### Create and open terminal

<a id="create-and-open-terminal"></a>A **Blank** project is an empty folder, so you fill it in a terminal. For a Blank project the dialog shows a box **Open a terminal in the folder after creating**. It is ticked at first, and PenDevo remembers your choice. While it is ticked the button reads **Create and open terminal**; PenDevo then also opens a [project terminal](README.md#project-terminal): a shell in the new folder with the project's PHP, Composer and Node.js on its PATH. Untick the box and the button reads **Create project**.

### Versions and builds

<a id="versions-and-builds"></a>A project is [pinned](README.md#pin) to one **build**, which is one installed folder, such as `php-8.4.16-nts-Win32-vs17-x64`. It is never pinned to a version number alone. A newer build that you install later does not change a project. The lists of builds in the dialog show installed builds first, then builds that PenDevo can download, marked "(download)". Archived releases, such as older Node.js major versions that are no longer supported, are not offered for download; they are listed only when they are installed. The defaults come from **Settings** › **New projects**. See [Versions and builds](#change-versions) for changing them later.

## Templates

<a id="templates"></a>A [template](README.md#template) says how a project is made. Each tile of **Template** has a note under the form that says what it will do.

![A Blank project with Node.js](images/new-project-blank-node.png)

### Blank PHP

<a id="blank-php"></a>**Blank** with **PHP** makes an empty folder. The folder must be missing or empty. PenDevo writes nothing into it, not even an `index.php`. The note says: "PenDevo creates an empty folder and opens a terminal with PHP 8.4 and Composer on PATH. Run any setup tool there, for example `composer create-project laravel/laravel:^10.0 .` {the web server} serves the folder as soon as the project starts; nothing is written into it." The PHP version in the note is the one you picked. When you also pick a Node.js, it reads "PHP 8.4, Composer and Node.js 24".

![A Blank PHP project](images/new-project-blank-php.png)

Make a file such as `index.php` in the folder, or run a tool in the terminal, then press **Start**.

### Blank Node.js or Bun

<a id="blank-node-or-bun"></a>**Blank** with **Node.js** or **Bun** makes an empty folder in the same way. The note says: "PenDevo creates an empty folder and opens a terminal with Node.js 24 on PATH. Run any setup tool there, for example `npm create astro@latest .` or `npm create hono@latest .` The project shows **Not set up yet** until it has a start command." With **Bun** the examples read `bun create astro@latest .` and `bun create hono@latest .`.

The project is saved as **Not set up** because it has no start command yet. Its row says so, offers **Open terminal** and shows a bar with a suggested command when `package.json` appears, for example `npm run dev`. See [On start commands](#on-start-commands).

![A Blank project that is not set up yet](images/project-blank-not-set-up.png)

### Laravel

<a id="laravel"></a>**Laravel** needs PHP, Composer 2 and a Node.js (see [what a template needs](#rules-template-needs)). PenDevo runs `composer create-project laravel/laravel` with no version. Composer picks the newest Laravel that the PHP you chose can run. Then PenDevo runs `npm install`, and `npm run build` once. A Laravel that builds with Laravel Mix has no `build` script. For it PenDevo runs `npm run production` when `package.json` has that script, and no build otherwise.

The web root is `public`. The first start runs `composer install` and `npm install` only when they are needed (see [On start commands](#on-start-commands)). PenDevo starts no Vite process. For Vite's hot reload you run `npm run dev` yourself, in the project terminal (see [Node.js for PHP projects](#node-for-php)).

The note says: "Composer installs the newest Laravel that runs on PHP 8.4 (needs Composer 2). `npm install` and `npm run build` run once when the project is created. For Vite's hot reload, run `npm run dev` in a terminal (the terminal icon on the project's row)."

![The Laravel template](images/new-project-laravel.png)

Composer decides which Laravel a PHP can run, and PenDevo does not filter the PHP versions. A very old PHP may fail at `composer create-project`. For an older Laravel, see [Old framework versions](#old-framework-versions).

**Start with** suggests the first MySQL instance, or the first MariaDB instance when there is no MySQL.

### WordPress

<a id="wordpress"></a>**WordPress** downloads the latest release from `api.wordpress.org`, checks its SHA-1 (the checksum WordPress publishes), unpacks it and removes the extra folder level. PenDevo also adds `WP_HOME` and `WP_SITEURL` to the new `wp-config-sample.php`, so WordPress builds its address from the address the browser opened. See [WordPress and a new domain](#wordpress-address). After the project starts, open its domain and finish the WordPress installer. The note says: "The latest WordPress is downloaded from wordpress.org. After the project starts, open {domain} to finish the WordPress installer."

![The WordPress template](images/new-project-wordpress.png)

**Start with** suggests the first MySQL instance, or MariaDB. PenDevo makes no database. Make one on the Databases page (see [Databases and other instances](databases.md)) and give the installer its name and user.

### Joomla

<a id="joomla"></a>**Joomla** downloads the latest full package from the Joomla releases on GitHub and checks its SHA-256. It makes no database either. The note says: "The latest Joomla full package is downloaded from GitHub. After the project starts, open {domain} to finish the Joomla installer." **Start with** suggests the first MySQL or MariaDB instance, as for WordPress.

### Next.js, Nuxt and Vite

<a id="node-frameworks"></a>These three run on **Node.js** or **Bun**. PenDevo runs the framework's [scaffolder](README.md#framework-scaffolder) in the empty folder with flags that never ask a question, and writes its output to `create.log`. A scaffolder may run for 20 minutes at most, and you can cancel it. The note shows the command it will run. The first start installs the packages.

| Template | Command PenDevo runs (Node.js) | Start command it saves |
|---|---|---|
| **Next.js** | `npx --yes create-next-app@latest . --yes --use-npm --skip-install --disable-git --no-agent-feedback` | `npm run dev -- -p {port} -H 127.0.0.1` |
| **Nuxt** | `npx --yes nuxi@latest init . --template minimal --packageManager npm --no-install --no-gitInit --force` | `npx nuxi dev --port {port} --host 127.0.0.1` |
| **Vite** | `npm create vite@latest . -- --template react` (or `vue`) `--no-interactive` | `npm run dev -- --port {port} --strictPort --host 127.0.0.1` |

![The Next.js template](images/new-project-nextjs.png)

![The Nuxt template](images/new-project-nuxt.png)

![The Vite template with the Framework row](images/new-project-vite.png)

`{port}` stands for the **App port**. With **Bun** the commands use `bunx`, `bun create` and `bun run` instead (for example `bunx create-next-app@latest . --yes --use-bun ...`, and `bun run dev -p {port} -H 127.0.0.1` to start). The **Framework** row of **Vite** picks **React** or **Vue**. A project made with an older PenDevo keeps working: PenDevo rewrites an old Next.js start command to the current form when the project opens.

The **Node.js version** list leaves out builds that are too old for the template (see [what a template needs](#rules-template-needs)).

### Existing folder

<a id="existing-folder"></a>**Existing folder** adds code you already have. PenDevo reads `composer.json`, `package.json`, the lockfiles, the `.php` files at the top of the folder and any HTML files, and changes nothing in the folder. The note says: "PenDevo uses the files already in the folder and changes nothing in them. Its composer.json and package.json fill in the On start commands."

Type or **Browse** to the folder. The **Name** follows the folder name. The **Runtime** follows what the folder holds (see [what an Existing folder must hold](#rules-existing-folder)) until you pick one yourself. **Create project** stays grey, with a red reason, until the folder is one PenDevo can run.

![Existing folder with a PHP folder picked](images/new-project-existing-folder.png)

For a PHP folder with a `package.json`, the **Node.js version** row suggests the default Node.js from **Settings** › **New projects**.

PenDevo does not have a tile for every framework. For Astro, SvelteKit, Remix, Symfony and the like, make the files with the framework's own tool, in a folder or a terminal, then add the folder with **Existing folder**. The `pendevo create` command can also read a repository and pick the PHP, Node.js, extensions and databases for you, and says where each choice came from (see [The `pendevo` command](README.md#the-pendevo-command)). For PHP projects, `pendevo create` also turns on the PHP extensions that `composer.json` requires with `ext-*` (see [Extensions](#extensions)).

## Node.js for PHP projects

<a id="node-for-php"></a>Many PHP projects build their CSS and JS with Node.js. Every PHP template has a row **Node.js version** with **None** as the first choice and the builds that are installed or can be downloaded after it. The grey line says: "For npm commands such as `npm run build`. PenDevo runs `npm install` on start when package.json exists." **Laravel** has no **None**, because it builds with Vite. [npm](README.md#npm-pnpm-yarn-bun) is Node.js' package manager (for example `npm install` reads `package.json` and fills `node_modules`).

A PHP project with a Node.js gets two things:

- On start, PenDevo runs `npm install` when `package.json` has dependencies, as it runs `composer install` (see [On start commands](#on-start-commands)).
- Its [project terminal](README.md#project-terminal) has Node.js and npm on PATH.

### npm run dev in the project terminal

<a id="npm-run-dev"></a>PenDevo does not run a Vite dev server for a Laravel project. For hot reload you start it yourself:

1. On the project's row, press the terminal icon. Its tooltip reads "Open terminal with this project's PHP, Composer and Node.js". PenDevo opens a terminal in the project folder.
2. Run `npm run dev`.
3. Open the project in the browser. Laravel writes a file `public/hot` while Vite runs, and pages then load their CSS and JS from Vite's dev server on `http://127.0.0.1:5173`. Browsers treat `127.0.0.1` as secure, so this works on an `https://` page without a mixed-content error.

When you stop Vite, `public/hot` can stay behind and the page then looks broken. PenDevo checks this and warns you (see [the project check](#project-check)): the warning has a **Remove public/hot** link. Stop Vite before you share a Laravel project on the internet (see [Sharing](#sharing)).

## Old framework versions

<a id="old-framework-versions"></a>The tiles of **New project** always make the newest version of a framework that your PHP or Node.js can run. To make an older version, use **Blank**:

1. Choose **Blank** and the runtime and version that the old framework needs (for example an older Node.js, or a PHP that fits the Laravel you want). Leave **Open a terminal in the folder after creating** ticked.
2. In the terminal that opens, run the framework's own command with the version you want. The note of a Blank PHP project shows one: `composer create-project laravel/laravel:^10.0 .`. For a Node.js framework the command is the framework's, for example `npx create-next-app@14 .`.
3. Start the project. A Node.js or Bun project shows **Not set up** until it has a start command: press **Use this** on the suggested command, or set one in [On start commands](#on-start-commands).

Composer and npm give their own messages when a version cannot be installed. PenDevo does not change their checks.

The same way works for any framework that has no tile.

## The project list

<a id="project-list"></a>The Projects page lists every project. The line under the title counts them, for example "10 projects · 4 running · 1 crashed · 5 stopped". **+ New project** sits at the top right. Above the list:

- **Search projects** finds a project by its name or domain. Upper and lower case do not matter.
- The status tabs **All**, **Running**, **Crashed** and **Stopped** each show a count. A project that is starting or stopping counts as running, and a [Not set up](README.md#not-set-up) project counts as stopped.
- **Filter** opens a popup with three groups: **Runtime** (PHP, each PHP version, Node.js, Bun), **Web server** and **Template**. Inside one group a project must match any of your picks; across groups it must match all of them. A badge shows how many filters are on, a row of chips lists them, a line says "N of M shown", and **Clear all** removes them. **Done** closes the popup.
- **Sort** orders the list by **Name**, **Status** (crashed first) or **Last started**.

PenDevo remembers the status tab, the filters and the sort for the next start. When nothing matches, the list says "No projects match" and "Try another tab, search or filter.", with **Clear filters**. With no projects at all it says "No projects yet" and "Create one, or add a folder you already have."

![The Filter popup](images/project-list-filter.png)

Each row shows a status dot, the name, the domain, the runtime, the web server (or the framework for a Node.js or Bun project), the status and the actions. A window wider than 1400 points also shows **Port** and **On start** columns. A double click on the empty part of a row opens the project page. A strip above the list, **Services**, shows a chip for every database instance, the Web proxy and Mailpit, with a **Manage** link. An instance's chip shows its name, such as "shop-db · :3307"; point at it for the engine and version. The line at the bottom of the window shows the latest notable event.

The status words are **Not set up**, **Starting**, **Running**, **Stopping**, **Stopped**, **Crashed** and **Running in terminal**. A project whose build was deleted shows its build as missing, for example "PHP 8.4.15 missing", with an **Install** button. See [Versions and builds](#change-versions).

The buttons on a row depend on the status:

| Status | Buttons |
|---|---|
| Running | **Open**, **Stop**, the terminal icon, **Share** (see [Sharing](#sharing)) |
| Starting | **Open** (it shows the [start page](#start-on-first-visit)), **Stop**, the terminal icon, **Share** greyed out ("Share once the project runs") |
| Crashed | **View log**, **Restart**, the terminal icon |
| Stopped | **Start**, the terminal icon |
| Not set up | **Open terminal** (see [Blank](#blank-node-or-bun)) |
| Running in terminal | **Open**, **Stop…**, the terminal icon |

**Start** is outlined in blue and **Stop** is red. The **···** button opens [the project menu](#project-menu). The domain in the row is a link: see [Start on first visit](#start-on-first-visit).

A row opens by itself to show more when a project is Crashed, Starting, Not set up, Running in terminal or has a warning. Under it you find a chip for each process (with **Restart** and **View log**), an error line, the state of [Xdebug](#xdebug), a bar with a suggested start command, and the warnings. At the start of PenDevo only projects that start with PenDevo open this way. The box **Start when PenDevo opens** in an open row sets that option, the same as on the [Behaviour tab](#behaviour-tab).

A project that was found in a parked folder shows a blue **New** tag (see [Parked folders](#parked-folders)). An amber triangle after a name, "This project needs a look", comes from [the project check](#project-check).

You can also start, stop and restart projects from the [tray](README.md#tray) menu and with the [`pendevo` command](command.md#start-stop) (`pendevo start|stop|restart`). A **Restart** on a Crashed project also opens the browser (see [Start on first visit](#start-on-first-visit)).

### Terminal icon and activate command

<a id="terminal-and-activate"></a>The terminal icon on every row, in every status, opens a terminal in the project folder. It is a [project terminal](README.md#project-terminal): the project's PHP, Composer and Node.js (or Bun) are first on its PATH, so `php -v` there shows the project's PHP. The tooltip says what is on PATH, for example "Open terminal with this project's PHP and Composer". The shell comes from **Settings** › **General** › **Terminal**.

**Copy activate command** in the **···** menu copies a line that does the same in a terminal you opened yourself. It loads an [activate script](README.md#activate-script) that PenDevo keeps for each project in `<data>\projects\<name>\` (never in your code folder): `activate.ps1` for PowerShell and `activate.cmd` for Command Prompt. In PowerShell the line looks like `. 'D:\PenDevo\data\projects\shop\activate.ps1'`, and in Command Prompt `call "D:\PenDevo\data\projects\shop\activate.cmd"`. PenDevo writes the scripts again when you change a runtime and says so in a toast.

## The project menu

<a id="project-menu"></a>The **···** button on a row opens a menu. It has four groups:

![The project menu](images/project-menu.png)

| Item | What it does |
|---|---|
| **Open folder** | Opens the code folder in Explorer. |
| **Open in editor** | Opens the folder in the editor from **Settings** › **General**; with no editor set it uses the Windows default. |
| **Open terminal here** | Opens a terminal as the terminal icon does. |
| **Copy activate command** | See above. |
| **Copy URL** | Copies the project's address, with `https://` when [local HTTPS](#local-https) is on. |
| **Copy internal URL** | Copies `http://127.0.0.1:<port>/`, the address that never needs a name to resolve. See [Calls between projects](#calls-between-projects). |
| **Open by port** | Opens that internal address in your browser. |
| **View logs** | Opens the project page on the **Logs** tab. |
| **Share on the internet…** or **Stop sharing** | See [Sharing](#sharing). |
| **On start commands…** | See [On start commands](#on-start-commands). |
| **Reinstall dependencies** | A clean install at the next start (or at once, when the project runs). See [On start commands](#on-start-commands). |
| **Project settings…** | Opens the project page. |
| **Duplicate with another version…** | See [Duplicate](#duplicate). |
| **Reassign ports** | Gives a new port to every port of the project that another program holds. See below. |
| **Delete project…** | See [Delete](#delete). |

**Reassign ports** keeps the ports that are free and changes only the busy ones. The project must be stopped: "Stop {name} before reassigning its ports." When nothing is busy PenDevo says "Every port of {name} is free. Nothing changed." Otherwise: "New ports for {name}: {}."

### Duplicate

<a id="duplicate"></a>**Duplicate with another version…** makes a second project on the same code folder, so you can try the code on another PHP or web server. A [duplicate](README.md#duplicate) of `shop-api` on PHP 8.4.16 is named `shop-api-8416` at first.

![The Duplicate dialog](images/duplicate-project.png)

You can change the **Name**, the **Domain**, the **PHP version** (or the Node.js or Bun version) and the **Web server**. The **Folder** is the same folder and cannot change. The same checks as for a new project apply to the name, the domain and the ports. The duplicate gets its own ports, the php.ini settings and the environment of the source, and the same database settings in `.env`. A box lists the source's [On start commands](#on-start-commands), each with a tick box. They are **off** for the duplicate, because two projects on one folder would get in each other's way. A grey reason says why, for example "would rewrite the shared vendor" (an install step), "both would rebuild the same assets" (a `dev`, `watch`, `vite` or `build` command), "both would take jobs from the same queue" (`queue:` or `horizon`), "scheduled tasks would run twice" (`schedule:`), "port is taken by shop-api" (`reverb:` or `websockets`), or "runs in the same folder as shop-api". Tick one to keep it.

Press **Create duplicate**. The toast says "{name} created. It uses the folder of {source}." If the source is gone: "{source} is not a project any more." Deleting a duplicate never touches the folder.

### Delete

<a id="delete"></a>**Delete project…** asks "Delete {name}?". What it does depends on where the code folder is.

**The folder is inside a [parked folder](#parked-folders).** PenDevo would find the project again by itself, so the dialog moves the code folder to the Recycle Bin, where you can undo it. Restore the folder from there and PenDevo picks it up again as a project. The dialog has two boxes. **Deleted** lists the code folder (to the Recycle Bin), the project settings and On start commands, the proxy route, the generated config in `etc\<name>` and the logs in `logs\<name>`. **Kept** says that all databases stay, and names the databases linked to the project (manage them on the Databases page). You type no name. The red button is **Move to Recycle Bin**.

![Delete a project in a parked folder](images/delete-project.png)

When the Recycle Bin cannot take the folder (a network or removable drive, or a folder that is too large), an amber box gives the reason, such as "The Recycle Bin cannot take it (too large).", and the button becomes **Delete permanently**. You must type the project name first. The message is: "{name} was not deleted: its code folder {} cannot go to the Recycle Bin: {reason}. Nothing was deleted. The folder can now be deleted for good instead, which cannot be undone." If Windows cannot delete the folder: "{name} was not deleted: its code folder {} could not be deleted: {reason}. Part of it may be gone. Close what still has the folder or a file in it open (a terminal or an editor in the folder) and delete it again."

**The folder is not in a parked folder.** The button is **Remove from PenDevo**. The code folder is never touched. You type no name.

In every case the databases are never dropped. A project that is being deleted cannot start: "{name} is being deleted, so it cannot start."

For `pendevo delete` the options are explained with the command. Its messages are: "--permanent is only for a code folder the Recycle Bin refused, and it has not refused {name}'s. Run pendevo delete {name} --yes first: …" and "{name} is not in a parked folder, so pendevo delete keeps its code folder {} and --permanent does not apply. Leave out --permanent."

## The project page

<a id="project-page"></a>Click a project's name (or double-click its row) to open its page. At the top are a back button (**Back to Projects**), the name, a status line (the state, the domain as a link, the framework and the folder) and the actions: **Open**, **Stop**, the terminal icon, **Share** and **···**. A stopped project has **Start**, a crashed one **View log** and **Restart**. A project whose build is missing shows "PHP 8.4.15 missing" and **Install**.

![The project page](images/project-page.png)

The page has tabs on the left: **Logs**, **General**, **Runtime**, **PHP**, **Node**, **Environment**, **Proxy** and **Behaviour**. **PHP** shows only for a PHP project. A small hint after a tab name says what changed or how things stand, for example "3 changed" or "PHP 8.3". **Logs** shows "exit 1" in red when a process ended with exit code 1 (and "terminal" when the app runs in a [terminal window](#terminal-window)), **Node** shows its start timeout ("120 s") and **Environment** the number of lines. The page opens on **Logs** when the project is crashed or starting, otherwise on **General**.

**Save and restart.** You edit values in the tabs and save them all at once. A bar at the bottom says how many changes are waiting and what saving will restart ("1 unsaved change · saving stops Apache and starts Nginx 1.30.8 on :8080 for this project only (about 2 seconds)"). **Cancel** drops your edits. **Save and restart** saves them. A running project restarts only what changed: a change to `php.ini` restarts php-cgi only. Fields that you changed show a **changed** chip with **Undo**.

**Changed elsewhere.** When another page, the tray or the `pendevo` command changes the project while you have unsaved edits, a band at the top lists each changed value with its old and new value, and offers **Keep my edits** and **Load the new values**. A save that would overwrite a newer change is refused: "{} changed elsewhere (another page, the tray or the pendevo command) while this change was made, so it was not saved. Look at the new values, then save again." Other refusals are "{} is starting or stopping. Save again when it is done." and "{} is not a project any more."

### Logs tab

<a id="logs"></a>The **Logs** tab shows what the project's processes print. A picker at the top chooses **All** or one process (PHP, the web server, each app process). **Follow** keeps the view at the newest line. **Clear** clears the view only; the log file stays. **Open file** and **Show in folder** open the log file. The view keeps the last 5000 lines. A log file that grows over the limit in **Settings** › **General** (**Max size of one log file**, 20 MB at first) is rotated while it runs, and two old files are kept. A log that grows faster than the view can follow jumps to its newest lines.

While a process shown in the view writes more than 2,000 lines a second, a small amber chip **high log rate** appears left of **Follow**. Its tooltip says "This log gets more than 2,000 lines a second, so the view may skip some. The process is not slowed down and the log file keeps every line." Nothing is throttled: the chip only tells you why the view jumps. It goes away after a quiet second.

![The high log rate chip in the Logs tab](images/project-logs-high-rate.png)

![The Logs tab of a crashed project](images/project-tab-logs.png)

When PenDevo recognises a known problem in the newest 300 lines, a **Hint** box says what to do. The hints cover a database that the app reached over IPv6, a `.localhost` name that a process cannot resolve (see [Calls between projects](#calls-between-projects)), a connection that MySQL closed while the PC slept, and a `node-gyp` build that failed because Python or the Visual Studio Build Tools are missing.

### General tab

<a id="general-tab"></a>**General** shows where the project lives and the addresses it answers on.

- **Name** and **Folder** are shown and do not change: the name is also the folder of the project's logs and settings. Under **Folder** a note says what a delete does (see [Delete](#delete)).
- **Web root** is the served folder inside the project folder, such as `public` for Laravel. Empty serves the folder itself. See [ports and folder checks](#rules-ports) for the rule.
- **Domain** takes only the name; the suffix is set in **Settings** › **Web and domains** and is the same for every project.
- **Aliases** are other names for the same project, separated by commas. A name typed without the suffix gets it.

The rules for domains and aliases are in [Domains and aliases](#domains-and-aliases). For a WordPress project, a box under **Domain** offers to add the site address settings (see [WordPress and a new domain](#wordpress-address)).

### Runtime tab

<a id="runtime-tab"></a>**Runtime** shows the versions the project runs with. Only the parts you change restart.

![The Runtime tab](images/project-tab-runtime.png)

- **PHP**: the PHP build. "Restarts php-cgi only."
- **Web server**: **Apache** or **Nginx**, and the build. The backend port stays the same and the Web proxy's route does not change.
- **Node.js** (or **Bun** for a Bun project): the build, and for a PHP project an optional one.
- **Ports**: **Backend** and **php-cgi**. "Reassign ports in the ··· menu picks free ones."
- **PHP workers**: the number of [php-cgi](README.md#php-cgi-fastcgi-php-workers) processes that serve requests at the same time (4 at first).
- **Start with**: see [Start with](#start-with).
- For a Node.js or Bun project, **Package manager** (found from the [lockfile](README.md#lockfile): "Detected from the lockfile; pnpm and yarn run through [corepack](README.md#corepack), Node.js' tool that provides them.") and **Dev command**, with `{port}` where the port goes.

#### Change versions

<a id="change-versions"></a>A project is pinned to a build (see [Versions and builds](#versions-and-builds)). On the **Runtime** tab you pick another build.

- **A new PHP** makes PenDevo write the project's `php.ini` again. If `composer.json` requires a PHP that the new build does not satisfy, PenDevo warns.
- **Switching Apache and Nginx** keeps the backend port. Moving to Nginx shows a warning about `.htaccess` (see [URL rewriting](#url-rewriting)). Your own lines go in `apache.override.conf` or `nginx.override.conf`, which PenDevo reads and never rewrites.
- **A new Node.js or Bun** after a major change, or a change between Node.js and Bun, marks the project "dependencies need reinstall": native modules are built for one version, so the next **Start** removes `node_modules` and installs again. PenDevo also warns when the folder names another version in `.nvmrc`, `.node-version` or `engines.node`.
- A build that is not installed shows "PHP 8.4.15 missing" with **Install**. **Install** is greyed out when the catalog has no such version. Then pick another build, or put the folder back in `bin`. PenDevo says: "The {} build of {} is missing and its version is not known. Choose another build on the Runtime tab." or "{} {version} is not in the catalog. Install another {} build in Components, then choose it on the Runtime tab."

### PHP tab

<a id="php-tab"></a>**PHP** is for PHP projects. It has the Xdebug card, a table of settings, the **Extensions** card and a link to **Open php.override.ini**.

![The PHP tab](images/project-tab-php.png)

The table lists `memory_limit`, `upload_max_filesize`, `post_max_size`, `max_execution_time`, `max_input_vars`, `display_errors` and `date.timezone`. Each shows **Value for this project**, the **Default** (from **Settings** › **New projects**), and a **changed** chip with **Reset**, or **default**. `post_max_size` is never smaller than `upload_max_filesize`: it shows **auto** and follows the bigger value. The web server's upload limit (**LimitRequestBody** on Apache) and the **FastCGI timeout** are **Kept in step for you** with these values.

Any other setting goes in the project's `php.override.ini`, the [override file](README.md#php-override-ini) that PenDevo loads last and never rewrites. **Open php.override.ini** opens it.

#### Extensions

<a id="extensions"></a>The **Extensions** card has a tick box for every `php_<name>.dll` in the `ext` folder of the project's PHP build. A usual list is on by default (the tooltip says "On by default" or "Off by default"). PenDevo stores only the difference from that list. OPcache and Xdebug are not in the list. Tick or untick and press **Save and restart**: php-cgi restarts with the new `php.ini`. When an extension is turned on but not in this build, an amber line says "Turned on but not in this PHP build, so it does not load: {names}." with **Turn off**.

**PECL extensions PHP does not ship.** [PECL](README.md#pecl) is PHP's extension repository. **redis**, **apcu**, **imagick** and **mongodb** are not part of the PHP download. Under this heading the card lists them with **Install · {size}**. Install puts the extension into the project's PHP build, after PenDevo checks the file against a SHA-256 that it carries. These builds exist for PHP 7.4 to 8.6. **mongodb** (the MongoDB driver) is version 2.5.10 for PHP 8.1 to 8.6, from the driver's GitHub releases, and 1.20.1 for PHP 7.4 and 8.0, from the PECL builds. Install only adds the extension to the build: tick it in each project that needs it. imagick brings ImageMagick with it into `<php>\imagick\`. **Remove** takes an extension out of the build again. It is refused while a project that runs has it loaded; stop that project first. In projects that do not run, PenDevo turns it off.

`pendevo create` turns on the extensions that a repository's `composer.json` requires as `ext-*`, for example `ext-redis`, and says where each choice came from.

#### Xdebug

<a id="xdebug"></a>[Xdebug](README.md#xdebug) is PHP's step debugger. The card at the top of the **PHP** tab has a switch, off at first. It reads "Xdebug · off" and, when on, "Xdebug · step debugging on", with the line "Port 9003 · starts with every request · path mapping not needed (same folder)". The switch works at once, without **Save and restart**. The first time you switch it on for a PHP version, PenDevo downloads the right Xdebug DLL once (from `xdebug.org`, for PHP 7.1 and newer, checked against its SHA-256, kept in the build's `ext` folder). The card then reads "Xdebug · downloading…" with the PHP version and a percentage, "turns on when done", and a **Cancel** link that takes only this project out of the download. With Xdebug on, the project's `php.ini` has `xdebug.mode = debug`, `xdebug.start_with_request = yes`, `xdebug.client_host = 127.0.0.1` and `xdebug.client_port = 9003`. An "Xdebug" chip shows on the project while it is on. **Copy VS Code launch.json** copies a debug configuration for VS Code (named "Listen for Xdebug", port 9003), and **PhpStorm help** opens JetBrains's guide to Xdebug. The DLL of a PHP series is removed with **Remove** on the Components page; the button is greyed out while a project uses it.

### Node tab

<a id="node-tab"></a>**Node** is about the project's Node.js commands. For a PHP project without a Node.js it says "This project runs no Node.js commands. Pick a Node.js version in the Runtime tab first."

![The Node tab](images/project-tab-node.png)

- **Start timeout** (120 seconds at first): how long PenDevo waits for the app's port to answer before the start fails. "A first Next.js compile can be slow."
- **NODE_OPTIONS**: options for Node.js. "PenDevo puts its own preload in front of these."
- **\*.localhost**: the box "Resolve *.localhost (and the custom suffix) to 127.0.0.1 inside the project's Node processes", on at first. See [Calls between projects](#calls-between-projects).

### Environment tab

<a id="environment-tab"></a>**Environment** holds `KEY=value` lines, one per line, that PenDevo passes to every process of the project. "The app's own .env file is left to the framework; these come on top of it." PenDevo never writes them into your project files.

### Proxy tab

<a id="proxy-tab"></a>**Proxy** shows how the Web proxy and the project's web server answer requests.

![The Proxy tab](images/project-tab-proxy.png)

- **Read timeout** (300 seconds at first) is `proxy_read_timeout` for this project's route: how long the proxy waits for the project to answer.
- **URL rewriting** is for a PHP project on Nginx. See below.

#### URL rewriting

<a id="url-rewriting"></a>[URL rewriting](README.md#url-rewriting) decides what happens to a URL that is not a file or a folder, such as `/blog/hello` on a WordPress or Laravel site. **Auto**, **Send to index.php** and **Files only** are the choices. **Send to index.php** hands such a URL to `index.php`, as frameworks and CMSs need for pretty URLs. **Files only** answers 404. **Auto** follows the folder and changes by itself when it does: a line says "Now: {mode} · {reason}", for example "Now: Send to index.php" for a Laravel project, or "Auto found no front controller" for a cloned repository where it found none.

On **Apache** the control is gone and the tab says "Apache reads .htaccess", because Apache reads the folder's [`.htaccess`](README.md#htaccess) itself. The setting is kept for the day you switch to Nginx, which does not read `.htaccess`. Node.js and Bun projects have no such control either: their dev server answers every URL itself.

### Behaviour tab

<a id="behaviour-tab"></a>**Behaviour** is about how the app processes run and when the project starts. It is for the project's own processes, such as a Node.js dev server; web servers and php-cgi always run in the background.

![The Behaviour tab](images/project-tab-behaviour.png)

- **Run app processes in**: **PenDevo (logs)** keeps the output in the Logs tab and can restart the process after a crash. **Terminal window** runs it in a real console window (see below).
- **Window**: the terminal that is used comes from **Settings** › **General** › **Terminal**. The box "Keep the window open after the app exits, so the error stays readable" works only in Terminal window mode.
- **After a crash**: the box **Restart automatically**. "At most 3 restarts a minute; after that the app stays crashed and waits for you." It is not available in Terminal window mode, where the window stays open on the error instead.
- **When PenDevo opens**: the box **Start this project**. It is the same option as **Start when PenDevo opens** in an open row. See [Start order](#start-order).
- **Live reload** (PHP projects only): the first row of the tab. See [Live reload](#live-reload).

On a PHP project the tab's subtitle reads "Live reload, how the app processes run and when the project starts." A Node.js or Bun project has no **Live reload** row and keeps the shorter subtitle "How the app processes run and when the project starts."

#### Live reload

<a id="live-reload"></a>[Live reload](README.md#live-reload) updates the pages you have open in your browser when you change a file of a running PHP project, so you do not press F5. Example: you save `style.css` in your WordPress theme and the open page shows the new colours at once, with your scroll position and half-typed form fields untouched.

![The Live reload row on a running project](images/project-live-reload.png)

**What a change does.** PenDevo looks at the file's name only:

| File | What the open pages do |
|---|---|
| `.css` | Swap that stylesheet. The page does not reload. |
| `.js`, `.php`, `.twig`, `.html`, `.ini` (Joomla language files), `theme.json`, `joomla.asset.json` | Reload once, as if you pressed F5. |
| Anything else: `.scss`, `.map`, images, other `.json` files | Nothing. |

A stylesheet the page has inline instead of linked, as WordPress does for small theme files, reloads the page once.

Only the finished `.css` file counts, whoever made it. PenDevo does not compile Sass or any other source: your own build does that, and PenDevo only tells the page that the `.css` file changed (see [The watch script](#live-reload-watch-script)).

PenDevo waits until the folder has been quiet for 200 ms before it tells the pages, and tells them at the latest 2 seconds after the first change, so a long build still updates. A build that writes many files gives one update. If the batch holds any file that reloads the page, the page reloads once and swaps nothing.

**Which projects have it.** PHP projects only. A Node.js or Bun project has no switch, because its dev server reloads its pages itself. The switch is saved per project:

- A new WordPress, Joomla, or Blank or Existing folder project on PHP starts with it **on**. `pendevo create` does the same.
- A new Laravel project starts with it **off**: you run Vite yourself (see [Laravel](#laravel)).
- A project you made before live reload existed has it **off**. Turn it on when you want it.

**The row.** **Live reload** has a switch, "Reload the open pages when files change", with the **changed** tag and **Undo** like the other rows. Under it, while the saved setting is on, one line says where it stands:

| Line | Meaning |
|---|---|
| "Watching the folder · connected to a browser" (green dot) | At least one page is open and listening. |
| "Watching the folder · no page open yet" (grey dot) | PenDevo watches, but no page is open. |
| "Starts when the project runs" (grey dot) | The project is not running. |
| "The Web proxy is not running, so pages get no live reload" (amber dot) | Start the Web proxy on the **Services** page. |
| "Starts watching the folder when you save" (grey dot) | You switched it on and did not save yet. |

Saving only this row on a running project reads "1 unsaved change · saving reloads the Web proxy; nothing restarts". It is true: the project does not restart, and your pages stay open.

**When it works.** Only while the project is **Running**, the switch is on, and the [Web proxy](README.md#web-proxy) runs. It works on every local name of the project (the domain, the [aliases](README.md#alias) and their [`.localhost` twins](README.md#localhost-twin)), over `https` and plain `http`. It stays out of the admin pages by default: see [No live reload on these paths](#live-reload-skip-paths). WordPress and Joomla still ask "Leave page?" before they reload an editor with unsaved changes.

- **Never through a share.** A [share](#sharing) visitor's page never gets the script and never listens.
- **A stopped project stays stopped.** When you press **Stop**, an open page waits. It does not show the start page and does not start the project. When the project runs again, the page reloads once. The same happens after PenDevo itself restarts.
- **Every open tab updates.** Tabs of one site in one browser share one connection.
- **Nothing shows on the page.** There is no badge. Once, when the page connects, the browser console (F12) says "PenDevo live reload is on: CSS changes swap in, other changes reload the page."

<a id="live-reload-skip-paths"></a>**No live reload on these paths.** While the switch is on, a second field appears under the note: **No live reload on these paths**. A page whose path starts with one of these gets no live reload at all: no stylesheet swap and no reload. Example: you fill in a long form in `/wp-admin`, or WordPress writes plugin files while it installs an update. A reload in the middle would lose what you typed or cut the install short.

A **path** is the part of the address after the domain: for `https://blog-wp.test/wp-admin/post.php?id=5` it is `/wp-admin/post.php`. A **prefix** is the start of a path: `/wp-admin` is a prefix of that path.

The defaults:

| Project | Paths with no live reload |
|---|---|
| WordPress | `/wp-admin`, `/wp-login.php` |
| Joomla | `/administrator` |
| Laravel, Blank, Existing folder | none (the field is empty) |

New projects and `pendevo create` get these. A project you made before this field existed gets the default of its template when PenDevo loads it. To add your own admin area, type its prefix in the field, separated by commas from the others, for example `/wp-admin, /wp-login.php, /admin`. The field has the **changed** tag and **Undo** like the other rows, and saving it works like saving the switch: the Web proxy reloads its route and nothing restarts.

How a prefix matches:

- It matches whole parts of the path, from the start. `/admin` covers `/admin` and `/admin/users`, but not `/administrator`.
- `/wp-login.php` covers that one file.
- The part after `?` is ignored.
- Upper and lower case do not matter: Windows opens `/WP-Admin` too.
- A `/` at the end changes nothing: `/files/` is the same as `/files`.
- `/` alone matches every page, so it turns live reload off everywhere. Use the switch for that.

**Save** refuses an entry that is not valid and shows an error notice with the entry in it. An entry must:

- start with `/` (otherwise the notice says: "is not a path: a path with no live reload starts with /, for example /admin.");
- hold only letters, digits and `/ - _ . ~` (so no spaces, `*` or `?`);
- have no empty part (`//`) and no `..` part;
- be at most 200 characters long.

Other pages of the project still update when a file changes. When the admin writes files (for example it installs a plugin), the open front-end pages reload once, as they do for any change.

**What PenDevo watches.** One watch on the project folder. PenDevo reads no folder tree when the project starts, so a slow hard disk does not wait. These folders are left out, and you cannot change the list:

- at any depth: `node_modules`, `.git`, `vendor`, `.idea`, `.vscode`, `cache`, `tmp`, `logs`;
- from the project folder or the web root: `wp-content/uploads`, `wp-content/cache`, `administrator/cache`, `storage`, `bootstrap/cache`, `var`, `wp-content/upgrade`.

If Windows reports that too many changes came at once, PenDevo reloads the page once. A page that writes a file each time it loads would reload forever, so when the same file is in five reload batches in a row, each less than 2 seconds after the previous reload, PenDevo ignores that file until the project starts again, and a Warning notice says: "Live reload now ignores wp-content/wflogs/config.php in blog-wp: it changes each time the page loads."

**How the page gets the script.** While the switch is on, the Web proxy adds one `<script>` line before `</head>` of each HTML page of the project, and asks the project's web server for uncompressed answers (so Joomla's Gzip page compression turns itself off while live reload is on). It also sends `Cache-Control: no-cache` for the project's `.css` and `.js` files, so a reload asks for them again; the browser gets a short "not changed" answer when nothing changed. Other answers keep the header the project sent. A page under a [path with no live reload](#live-reload-skip-paths), a page the project sends compressed anyway, a page without `</head>`, and a page whose [Content-Security-Policy](README.md#csp) forbids scripts or connections to its own site get no live reload, and nothing else changes. `script-src 'self'` works.

<a id="live-reload-watch-script"></a>**The watch script.** PenDevo never builds your CSS. If your theme builds it from Sass or Tailwind with `npm run watch`, that command must run while the project runs. When the project's `package.json` has such a script, the row shows a blue bar with a button:

![The Live reload row with a hint](images/project-live-reload-on.png)

(The picture shows the row with an amber hint box. The blue bar looks like this: "package.json has a watch script. Add `npm run watch` to On start, so your CSS is built while blog-wp runs." with the button **Add to On start**.)

**Add to On start** adds the command as an [On start](README.md#on-start-commands) process, named after the script and with its output in the **Logs** tab, adds the package install before start, and saves. PenDevo then says "blog-wp runs npm run watch from its next start." A running project is not restarted: the process starts the next time the project starts. Nothing is added unless you press the button.

PenDevo looks for, in this order: a `watch` script; else a `dev` script whose command does not run `vite` (a Vite dev server is not a file builder); else a `start` script that runs `wp-scripts start`. The bar shows only when On start has no process that runs that script yet. The command follows the package manager of the folder: `npm run watch`, `pnpm watch` or `yarn watch`; for the other two scripts the bar says "a dev script" or "a start script". A project with no Node.js version shows the bar without the button and adds "Pick a Node.js version on the Runtime tab first." Laravel projects get no bar.

**Hints.** While the switch is on, small notices explain why a change may not show:

- **Cache and minify plugins** (an amber box under the note): "**Autoptimize is installed.** When it is active it sends its own copies of CSS and JS, and a change may not show. Turn it off while you work." The same text appears for WP Rocket and LiteSpeed Cache (WordPress, found in `wp-content/plugins`) and for JCH Optimize (Joomla, `plugins/system/jchoptimize`). On Joomla, a `cache\page` folder that holds files gives "**Page cache found.** The folder `cache\page` holds cached pages. While System - Page Cache is on, Joomla sends those copies and a change may not show. Turn it off while you work." PenDevo reads the folder when the project starts, when its window gets focus, and when a watched file changes.
- **A stale `.min.css`.** A [minified](README.md#minified) file is the same stylesheet with the spaces removed, such as `style.min.css` next to `style.css`. Many themes load `style.min.css` when debug is off. If `style.css` changed but the `style.min.css` beside it is older, a Warning notice appears once per file in a PenDevo session: "blog-wp: style.css changed, but style.min.css next to it is older. A page that loads style.min.css shows no change: turn on debug, or build style.min.css too." In the page, when a changed stylesheet matches none that the page loads but a `.min` one of the same name is loaded, the browser console says: "PenDevo live reload: style.css changed, but this page loads style.min.css. Turn on debug (WordPress: SCRIPT_DEBUG; Joomla: Debug System) or build style.min.css too." To turn on debug, add `define( 'SCRIPT_DEBUG', true );` to WordPress's `wp-config.php`, or set **Debug System** to Yes in Joomla's Global Configuration, so the page loads `style.css`.
- When no loaded stylesheet matches a changed `.css` file (for example a Laravel file in `resources/css`, outside the web root), the page fetches every stylesheet of its own site again.

At most 64 live reload connections are open at once. One more page is told to try again and does so after 30 seconds.

**Turning it off.** Switch it off and save: the watch ends and open pages stop listening. You can also run `pendevo live off` (see [`pendevo live`](command.md#live)).

#### Terminal window

<a id="terminal-window"></a>With **Terminal window**, a Node.js or Bun app runs in its own console window. It is a real terminal: the framework's shortcuts (for example `r`, `o` and `h`), prompts and `Ctrl+C` work. PenDevo still starts, stops and watches the process, but keeps no log of it: "PenDevo keeps no log of this process." Install steps still run in PenDevo first. The **Logs** tab then says "Running in its own terminal window" and offers **Bring window to front** and **Show logs here instead**.

#### Running in terminal

<a id="running-in-terminal"></a>When you start the app yourself in a terminal (for example `npm run dev` on the project's port), PenDevo sees the program that listens on the project's port and shows the project as **Running in terminal**. **Stop…** asks "Stop {program} (PID {number})?" and, when you confirm with **Stop**, ends that process and everything it started. If you press **Start** while the app runs in a terminal, PenDevo does not start a second one. It says: "{name} is already running in a terminal ({} PID {}). Stop it with Stop… first."

## On start commands

<a id="on-start-commands"></a>[On start commands](README.md#on-start-commands) are the steps and processes a project runs when it starts. **On start commands…** in the **···** menu, and **Edit** in New project, open the dialog.

![The On start commands dialog](images/on-start-commands.png)

- **Install before start**: `composer install`, `npm install`, `pnpm install`, `yarn install` or `bun install`. "Runs only when vendor/ or node_modules/ is missing, or the lockfile changed since the last install." More exactly: Composer runs when `vendor` is missing or `composer.lock` changed after the last successful install (PenDevo compares it with the date of `vendor/composer/installed.json`, which it renews after each successful `composer install`); the others run when `node_modules` is missing (npm 6 uses a marker file `.pendevo-npm-install`) or the lockfile is newer. Nothing is installed when `package.json` has no dependencies.
- **Processes**: long-running commands, each with a name and a command, and an auto-restart switch. `{port}` in a command is replaced by the project's port. **+ Custom process** adds your own command. "Scripts from package.json" are listed with a tick box; the ticked ones run as `npm run <script>` (or the project's manager).
- **Save** saves them. "Saving restarts the project's processes."

For a Node.js or Bun project the **Dev command** on the **Runtime** tab is the same command. A project that has none shows **Not set up**.

**Suggested start command.** For a **Not set up** Node.js or Bun project, a bar in the open row suggests a command read from `package.json`: **Use this** saves it and **Edit** opens the dialog. PenDevo knows Astro, Vite, SvelteKit, Remix, Next.js, Nuxt, Angular, NestJS, Hono, Elysia, Fastify, Koa and Express. Without a start command, a start says: "{project} has no start command yet. Set one in On start commands." The app must listen on the port in the `PORT` variable (PenDevo sets it), or the command must have `{port}` where the port goes.

**Reinstall dependencies** (in the **···** menu) makes a clean install: "{name} reinstalls its dependencies at the next start." for a stopped project, now for a running one. If the project has no install step: "{name} has no npm or Bun install step. Add one in On start commands." If it is starting or stopping: "{name} is starting or stopping. Try again when it is done." The messages of the suggestion bar are "{name} has no suggested start command." and "{name} has its start command. Press Start to run it."

Other messages of a start: a step that fails says "{step} failed with exit code {code}. Its output is in {log}." and a build that is not there says "The {} build {pin} is missing from the bin folder. Choose another build in the project's settings, or put the folder back." or "{kind} {pin} is not installed. Install it in Components, or choose another version."

## Changing a project with pendevo config

<a id="rules-config-command"></a>`pendevo config` changes the same settings as the project page (see [`pendevo config`](command.md#config)). It refuses what the page does not offer, with these messages:

- "Nothing changed: {name} already has these settings."
- "{name} runs on Node.js or Bun, whose dev server answers every URL itself; --url-rewriting goes with a PHP project."
- "{name} runs on Apache, which reads the folder's .htaccess, so --url-rewriting does nothing there; it is for Nginx. Add --web-server nginx to switch."
- "{name} runs on {} and has no PHP. A PHP project for the same folder is a new project: pendevo create --folder \"{}\" --php {typed} --name {name}-php."
- "{name} runs on Node.js or Bun and needs one; --node none goes with a PHP project."
- "{name} is a PHP project; --bun goes with a Node.js or Bun project."
- "Give --node or --bun, not both."
- "{name} runs on Node.js or Bun and has no web server of its own; --web-server goes with a PHP project."
- "{name} was saved, but it did not run again: {error} Run pendevo logs {name} to see why."
## Domains and aliases

<a id="domains-and-aliases"></a>Every project has a **domain**: `<name>.<suffix>`, such as `shop.localhost`. You type that address in the browser, and the [Web proxy](README.md#web-proxy) (the one Nginx program on port 80 that sends each domain to its project) passes it to the project. An [alias](README.md#alias) is a second name for the same project, for example `www.shop.localhost`. The rules for what you can type are in [The domain and aliases](#rules-domain).

The [domain suffix](README.md#domain-suffix) is the ending of every name. It is `.localhost` at first. Browsers send `*.localhost` names to your own PC, so you need no line in the Windows [hosts file](README.md#hosts-file) and no administrator rights. You set the suffix in **Settings** › **Web and domains**, once for all projects.

![Settings, Web and domains](images/settings-web-and-domains.png)

The domain of a project is a link in the list and in the project page's header. It opens the project's address in your browser, and starts the project when it is stopped (see [Start on first visit](#start-on-first-visit)).

### The domain suffix

<a id="the-domain-suffix"></a>**Settings** › **Web and domains** › **Domain suffix** takes `.localhost` or one of these: `.test`, `.example`, `.invalid`, `.internal`, `.local` and `.home.arpa`. These are the endings that the internet keeps for local use, so no real website is hidden by them. For example, `shop.test` is a good name; `shop.com` or `shop.dev` is not. The CA for [local HTTPS](#local-https) signs only your suffix and `.localhost`.

The messages of the field:

- "Type a domain suffix, for example .test."
- "Use one word as the suffix, for example .test (no dots inside)." (`.home.arpa` is the one exception.)
- "Use only letters a-z, digits and '-' in the suffix."
- "The suffix needs 2 to 63 characters."
- "The suffix cannot be only digits."
- For a suffix that is not on the list, in red, and **Save** stays grey: ".{suffix} is a real top-level domain: browsers would go to the internet for it. Use .test, .localhost, .example, .invalid, .internal, .local or .home.arpa." for a common real domain such as `.com`, or ".{suffix} is not kept for local use. Use .test, .localhost, .example, .invalid, .internal, .local or .home.arpa." for any other.

A suffix that you saved before PenDevo had this list keeps working, with an amber line. PenDevo then checks it by the older rules: ".{suffix} opens only over HTTPS in every browser. Pick another suffix, such as .test." (for a suffix that is on the [HSTS](README.md#hsts-https-only-suffix) list, such as `.dev` or `.app`: browsers open it only over HTTPS), ".{suffix} is a real internet domain; using it would hide real websites. Pick another suffix, such as .test." and for special ones, such as ".local is used by mDNS (Bonjour) on the local network." A suffix that someone edits by hand in `settings.json` into something unsafe falls back to `.localhost`.

**Changing the suffix.** When you press **Save**, a dialog **Change the domain suffix** says "Project domains move from .localhost to .test. Running projects keep running; the proxy reloads its routes, and the .localhost names keep working." It lists every name that PenDevo will rename (`shop.localhost  →  shop.test`), or says "No project uses .localhost names." Press **Change suffix** to go on. Domains and aliases are renamed and the Web proxy reloads its list. Running projects keep running. The `.localhost` names keep working too (see [the `.localhost` twin](README.md#localhost-twin)): `shop.localhost` answers beside `shop.test`. With local HTTPS on, PenDevo also makes a new CA for the suffix: "Local HTTPS: PenDevo makes a new CA for .{new}. Windows asks twice: to add it and to remove the old one."

**The DNS rule.** `.localhost` needs nothing from Windows. Any other suffix needs one Windows rule, a [DNS rule](README.md#dns-rule), so that Windows asks PenDevo about `*.test` names. Once the suffix is not `.localhost`, a group **DNS for .test** shows under the suffix field. It says "PenDevo's DNS server answers on 127.0.0.1:53." and one of:

- "Windows rule: set up. Browsers and tools find *.{suffix}."
- "Windows rule: missing. *.{suffix} does not resolve until it is set up."
- "Windows rule: set up for {} — set it up again for .{suffix}." (the rule is for an earlier suffix)
- "Windows rule: could not be read."

![DNS for .test, rule missing](images/settings-dns-rule.png)

Press **Set up** and answer **Yes** in the Windows prompt (a [UAC](README.md#uac) prompt, "One Windows prompt."). This happens once: the rule stays after restarts, and PenDevo does not ask again while it is right. **Remove** deletes the rule the same way, with one prompt. If PenDevo's DNS server is not running, the group says "PenDevo's DNS server is not running."

What **Set up** does: PenDevo runs a small DNS server on `127.0.0.1:53` that answers only `<name>.test` (with `127.0.0.1`) and refuses every other name. **Set up** adds one Windows NRPT rule (the Name Resolution Policy Table, Windows' list of which DNS server answers which names) that sends only `.test` lookups to it. For that PenDevo starts one elevated Command Prompt that runs `reg.exe add` for each value of the rule and then `sc.exe control Dnscache paramchange` (so Windows reads the change), by their System32 paths. PenDevo itself never runs as administrator. While PenDevo is closed, `.test` names do not resolve; nothing else is affected.

Checked on Windows 11 Pro (build 26300): with the rule set up, Windows resolved `<name>.test` to 127.0.0.1 at once (`crates/core/tests/all/real_dns_rule.rs`).

### Node.js dev servers on another suffix

<a id="dev-servers-and-suffix"></a>Vite (also inside Nuxt), Next.js and Nuxt answer only `localhost` and `*.localhost` names by default. When a project's names use another suffix, PenDevo helps them accept the name. It sets `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS` for the project's processes, with the domain and the aliases that do not end in `.localhost` (an environment variable of your own can override it). The Web proxy also passes `/_next`, `/__nextjs` and `/__nuxt_dev__` to the dev server with the `.localhost` name as the `Host`. No file of your project (`next.config`, `vite.config`, `nuxt.config`) is changed.

### WordPress and a new domain

<a id="wordpress-address"></a>WordPress keeps its address in the database, so after a new suffix or domain it redirects to the old one. A new WordPress project avoids this: PenDevo adds `WP_HOME` and `WP_SITEURL` ([WP_HOME and WP_SITEURL](README.md#wp-home-wp-siteurl) are the two WordPress settings for its address) to the new `wp-config-sample.php`, built from the address the browser opened, and WordPress copies them into `wp-config.php` when you run its installer. For a project made earlier, the confirmation of a suffix change and the **Domain** field of the project's **General** tab offer to add them. The box reads "Add the site address settings to wp-config.php, so WordPress does not redirect to the old domain". The same is possible with `pendevo config --domain` (use `--keep-site-address` to leave the file as it is).

- `wp-config.php` is copied to `<data>\backups\wordpress\<project>\` first (never next to the file, where the web server would hand it out as text). The copy is deleted when the change is written.
- A read-only `wp-config.php` is made writable for the change and read-only again after. The box says so: "wp-config.php is read-only: PenDevo makes it writable for the change and read-only again after. A copy is kept until the change is written."
- When the change fails, PenDevo puts the file back and keeps the copy, and says: "Cannot change {path}: {source}. The file is unchanged; a copy is kept at {backup}." Add these lines by hand above `/* That's all, stop editing! */`:

```php
if ( ! empty( $_SERVER['HTTP_HOST'] ) ) {
    $pendevo_scheme = ( ( $_SERVER['HTTPS'] ?? '' ) === 'on' ) ? 'https' : 'http';
    define( 'WP_HOME', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
    define( 'WP_SITEURL', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
}
```

Other messages: "{project} has no wp-config.php." · "{path} has no \"stop editing\" line to add the settings before." · "{name}: WordPress now uses the address it is opened on." · "{name}: {error} Add WP_HOME and WP_SITEURL to wp-config.php by hand (user guide › Projects › WordPress and a new domain)." The lines to add are the ones above.

Links already saved in posts keep the old address. If you use WP-CLI, change them with `wp search-replace "old.localhost" "new.test" --skip-columns=guid`.

## Calls between projects

<a id="calls-between-projects"></a>A project may call another one, for example a shop that asks `http://shop-api.localhost/` for data. Browsers resolve `<name>.localhost` on their own. Server-side code (PHP, Node.js, Bun, Composer, curl) asks Windows instead. PenDevo loads a small DNS preload, `pendevo-dns.cjs`, into every Node.js process of a project, through `NODE_OPTIONS` (`--require`): the box "Resolve *.localhost (and the custom suffix) to 127.0.0.1 inside the project's Node processes" on the **Node** tab, on at first. Bun works without it.

When a call still fails, the **Logs** tab shows a **Hint**: "This process can't resolve {host}. Use http://127.0.0.1:{port} for calls between projects (··· → Copy internal URL)." For a custom suffix it adds that Windows resolves the suffix only through PenDevo's DNS rule (see [The domain suffix](#the-domain-suffix)). When a script replaces `NODE_OPTIONS` (for example `cross-env`), the hint adds the `--require` flag to add back, with a **Copy flag** button.

**Copy internal URL** in the **···** menu copies `http://127.0.0.1:<port>/`, the address of the project's [backend port](README.md#backend-port), which always works. The port is the one PenDevo shows under **Ports** on the **Runtime** tab. **Open by port** opens it.

A project's web server refuses a request that comes straight to its port with a `Host` that is not one of its names, `127.0.0.1` or `localhost`, unless it carries the Web proxy's key. It answers 403. So use the project's name, `127.0.0.1` or `localhost` with the port.

This was checked by a test, `server_side_localhost_matrix` (`cargo test -p pendevo-core --test all real_services::server_side_localhost_matrix -- --ignored --nocapture`): a server listens on 127.0.0.1 only and each client requests `http://shop-api.localhost:<port>/`.

| Client | Windows 11 (10.0.26300) | Windows 10 |
| --- | --- | --- |
| Node 24 `fetch`, `http.get`, axios, with the preload | works | not checked yet |
| Node 24 `fetch`, `http.get`, axios, without the preload | works | not checked yet |
| Bun 1.4 `fetch` and `http.get` (no preload; `--preload` and `BUN_OPTIONS` accepted) | works | not checked yet |
| PHP 7.4 to 8.6 curl (Guzzle, Laravel HTTP client, Composer) | works | not checked yet |
| PHP 7.4 to 8.6 `file_get_contents('http://…')` | works | not checked yet |
| `curl.exe` from Windows | works | not checked yet |

On this Windows 11 build the Windows resolver itself answers `shop-api.localhost` with `::1` and `127.0.0.1`, so every client works even without the preload. Older Windows builds may not; there the preload covers Node.js, and the Hint and **Copy internal URL** cover the rest.

## Local HTTPS

<a id="local-https"></a>With [local HTTPS](README.md#local-https) every project answers at `https://<name>.localhost` (and on a custom suffix such as `.test`) as well as on `http://`, and the browser shows no warning. It needs a [certificate](README.md#certificate-ca) from a [CA](README.md#certificate-ca) (a certificate authority: the signer that a browser trusts) that PenDevo makes for you.

**Settings** › **Web and domains** › **Local HTTPS** › **Set up HTTPS** makes a PenDevo CA for this data folder (it is named "PenDevo Local CA") and asks Windows to trust it. Windows shows its own Security Warning dialog; you need no administrator rights. PenDevo says "Waiting for the Windows Security Warning dialog…" while it waits. When it is done, the group says "On: projects open at https://<name>.localhost/ and still answer on http://." The **Open** buttons then use `https://`.

![Local HTTPS on, with the CA's last day and Renew](images/settings-local-https.png)

- **The CA belongs to your Windows account.** Its key is encrypted with [DPAPI](README.md#dpapi) (Windows' way to encrypt for one account) in `<data>\certs\ca.json`. A data folder copied to another account or PC needs **Remove** and **Set up HTTPS** again there. The CA is valid for three years, and the group shows "Valid until {day}, {days} days from now", as a warning when fewer than 90 days are left.
- **The CA signs only your names.** It is limited to your domain suffix and `.localhost`. A CA made before this limit says: "This CA can sign the name of any website. Renew it once so it signs only {names}. Windows asks twice; HTTPS keeps working until then." After a suffix change: "This CA does not sign .{suffix} names, so browsers warn on them; .localhost names still work. Renew it for .{suffix}. Windows asks twice." **Renew** makes a new CA; Windows asks twice, to add the new one and to remove the old one.
- **Each project gets its own certificate** for its domain and aliases. It is valid for 730 days, made again when the names change, and made again when fewer than 30 days are left (PenDevo checks daily).
- **Servers trust the CA too.** PHP (curl, `file_get_contents`), Node.js and Bun trust it on the server side (PHP through its CA bundle, Node.js and Bun through `NODE_EXTRA_CA_CERTS`), so one project can call another over HTTPS. Restart running projects after **Set up HTTPS**.
- **PHP sees `$_SERVER['HTTPS'] = 'on'`** for HTTPS requests, so WordPress, Laravel and plain PHP build `https://` links without extra config. The Web proxy also sends `X-Forwarded-Proto`, `X-Forwarded-Host` and `X-Forwarded-Port`.
- **Laravel's Vite dev server** is loaded from `http://127.0.0.1:5173`. Browsers treat `127.0.0.1` as secure, so this is not mixed content.
- **HTTPS uses port 443** (the **HTTPS port** field). When another program holds it, pick another port, **Save**, and **Set up HTTPS** again.
- **Remove** takes the CA out of Windows (Windows asks first) and deletes it and every project certificate. The Web proxy goes back to HTTP only.

The messages:

- "Local HTTPS is already set up."
- "Port {port} is used by another program. Pick another HTTPS port in Settings › Web and domains, Save, then Set up HTTPS again."
- "Local HTTPS was not set up: Windows was not allowed to trust the PenDevo CA."
- "Local HTTPS is not set up, so there is no CA to renew."
- "The PenDevo CA was not renewed: {error}. The old one still works."
- "The CA files do not match. Remove local HTTPS and set it up again."
- "Ended on {day}. Renew it now: browsers warn on every project."
- "Windows does not trust the PenDevo CA, so browsers warn. Set up HTTPS asks again."

**Firefox** uses the Windows certificate store only when `security.enterprise_roots.enabled` is `true` (type `about:config` in its address bar). If Firefox warns about a PenDevo certificate, set it to `true`.

## Start on first visit

<a id="start-on-first-visit"></a>You do not have to start a project before you open it. Open the link of a stopped project, for example a bookmark to `https://shop.localhost`, and PenDevo starts it. This is [start on first visit](README.md#start-on-first-visit). While it starts, the Web proxy shows the [start page](README.md#start-page): a page with the project's address, one row for each part the project needs, in start order, and the time since the start began. A part is a linked database [instance](README.md#instance), an install step, PHP, the web server, the Node.js or Bun dev server, and last "Open https://<domain>". Each row says **Waiting**, **Starting** with its time, **Running** (**Done** for an install step, **Answers** for the last row), **Failed**, **Stopped**, **Not started**, or **Stopping, then starts** (a database instance that another project stops and starts again).

![The start page](images/start-page.png)

When every part runs, the page says "{domain} is ready" and "Opening it now…", and loads your address. If a part fails, the page says "{domain} did not start", the row gets a red cross and **Failed**, the rows after it say **Not started**, and a box shows the last log lines of the part. The line under the title says "Fix the cause, then try again. PenDevo shows the full log on the project page." or, for a database, "Its database {instance} did not start. Fix the cause, then try again. PenDevo shows the full log on the Databases page." **Try again** starts the project again: what still runs stays and shows its tick at once, and what stopped with the failure starts again in order. A reload does the same. Nothing is tried again by itself.

What starts a project:

- Only a page load: a typed address, a link or a reload. Images, `fetch` requests, websockets and requests through a [share](#sharing) never start a project; they get a plain 502 answer. Projects opened by their port (`127.0.0.1:3001`) are not started either.
- The Web proxy and PenDevo must run. When the Web proxy does not run, nothing answers the link. When PenDevo closes, the Web proxy stops with it.
- A project that is already starting shows the start page with the progress so far and starts nothing more. A Crashed one starts again, as **Restart** does.

The same page is used by the buttons of the app. **Start** on a Stopped project, **Restart** on a Crashed project, and **Open** on a Starting project, in the row and on the project page, open the browser at the start page. The domain link of a Stopped, Crashed or Starting project does the same. The tooltips say so, for example "Starts the project and opens https://shop.localhost" and "Open https://shop-next.localhost to follow the start". When the Web proxy does not run, the domain is plain grey text with the tooltip "The Web proxy is stopped", and the tooltip of **Start** says "Starts the project". For a project that runs in a terminal window the browser does not open. **Start with PenDevo** (see below), the start order, a restart after you save settings, an automatic restart after a crash and the `pendevo` command never open the browser.

### Start order

<a id="start-order"></a>When PenDevo opens, it starts things in this [order](README.md#start-order): the Web proxy and Mailpit first, then the database instances that are set to start, one at a time, then all projects together. Items that wait show **Starting**. A project that is in this order and is opened by its link starts at once.

- A project joins this order when its **Start this project** box is ticked under **When PenDevo opens** (see [Behaviour tab](#behaviour-tab)). The setting **Restart projects that were running when PenDevo closed** in **Settings** › **General** adds the projects that ran when PenDevo closed.
- While an item waits for its turn, **Start** starts it now, and **Stop** takes it out of the order (it shows **Stopped**). Closing PenDevo clears the order.
- Starting a project also starts an installed Web proxy that is not running. If that fails, a toast says so and the project is not failed.
- Inside one project the order is: its linked database instances, install steps, php-cgi and the web server, then the app processes. A stop goes in reverse.
- The Web proxy, [Mailpit](README.md#mailpit), php-cgi and the web servers wait up to 5 minutes for their port while the process lives. [Adminer](README.md#adminer), the page for MySQL, MariaDB and PostgreSQL, waits 15 seconds. A Node.js dev server waits as long as the **Start timeout** on the **Node** tab (120 seconds at first).
- A project stays **Starting** until its address answers over HTTP. When it does not answer within the start timeout, it stays **Running** with an amber warning, and PenDevo checks again every 3 seconds.

## Parked folders

<a id="parked-folders"></a>A [parked folder](README.md#parked-folder) is a folder whose every direct subfolder PenDevo shows as a project. A folder you make or `git clone` there appears in the Projects list by itself. For example, park `D:\code` and `git clone` a repository into `D:\code\invoice-app`: the project `invoice-app` shows in the list with a blue **New** tag. The [projects folder](README.md#projects-folder) (`www` in the PenDevo folder) is parked at first.

![Projects found in a parked folder](images/parked-folders-list.png)

PenDevo makes the project as `pendevo create` in that folder would, with the same defaults and the same reading of the folder (see [Existing folder](#existing-folder)). Nothing is started, no database is made and nothing is downloaded.

**Park a folder.** In **Settings** › **General** › **Parked folders** the projects folder has a box **Park the projects folder** (ticked at first). **+ Add folder** adds another folder. "Removing a folder keeps the projects found in it." You can also use `pendevo park` and `pendevo unpark`.

![The Parked folders group](images/settings-parked-folders.png)

What PenDevo looks at: only the direct subfolders of a parked folder. It looks when PenDevo opens, when its window gets focus, and a moment (about two seconds) after the entries of a parked folder change, so a copy or a clone has settled first.

- **Skipped silently:** folders whose name starts with `.` or `_`, hidden and system folders, and folders that are already a project.
- **Waiting:** an empty folder, a folder that a Git clone still writes (it has a fresh `.git\index.lock`) and a folder with nothing PenDevo can run. PenDevo watches them and adds them when they have files.
- **Skipped, with a note** in the group: "Nothing PenDevo can run yet: no composer.json, PHP files, package.json or HTML files. It is added once it has them." · "PenDevo does not run this kind of project: {}." · "\"{folder_name}\" cannot be a project name: {message} Rename the folder to add it." · "PenDevo cannot read it: {error}."
- **A taken name or domain** gets a number: `api-2`, `api-3`, up to `api-99`. The **New** tag's tooltip says why: "Named api-2: api is used by …". When every number is taken, the folder is skipped with "The names {id} to {id}-{N} are all used by other projects. Rename the folder to add it."
- **A folder with a `package.json`** that has no `dev` or `start` script becomes a project that is **Not set up**. A folder with only HTML files becomes a Blank PHP project.
- **A renamed folder** is a new project. When a folder is deleted or renamed and you never opened, started or changed its project, PenDevo removes the project and says "{name} was removed: its folder {} is gone." A project that you changed stays, and the project check says "The project folder is gone". Nothing is removed while the parked folder itself cannot be reached, such as a drive that is not plugged in.
- **The New tag** stays until you open the project, start it or change it. Its tooltip reads "Found in {folder} · New until you open or start it".
- **Watching** covers the project folder only, never the web root.

**Rules for the folders you park.** A parked folder must be a folder that holds projects. These are refused:

- "{} is a whole drive. Park the folder that holds your projects, such as {}."
- "{} is PenDevo's own folder. Park the folder that holds your projects."
- "{} is in the folder of the project {}, so its subfolders are not projects. Park the folder that holds your projects."
- A folder that is in the list already: "{} is in the list already."

`pendevo unpark` says "{} is not a parked folder. {known}" for a folder that is not parked, and otherwise "{} is no longer parked. The projects found in it stay; new subfolders are no longer added."

**Delete in a parked folder** moves the code folder to the Recycle Bin, because the project would come back by itself (see [Delete](#delete)). Restoring the folder brings the project back.

## The project check

<a id="project-check"></a>The [project check](README.md#project-check) reads a project's folder and tells you what needs a look. It only reports: it never changes your folder or the project, and a problem never stops **Start**, **Stop** or anything else. When there is something to see, an amber triangle shows after the project's name in the list, with the first problem in its tooltip. The project page shows a one-line amber band "This project needs a look", with the first problem, "(+N more)" and **Details**.

![The band on the project page](images/project-check-band.png)

**Details** opens a list with each problem: what is wrong, what PenDevo found (file names and versions), and a hint. A second heading, **Good to know**, holds notes: things that are fine or that PenDevo or the project deals with, such as `node_modules/` missing, which the next start installs. "PenDevo checks again when these files change." **Close** closes it.

![The Details dialog](images/project-check-dialog.png)

**What it checks**, with the text of each message:

| Message | Hint |
|---|---|
| The project folder is gone | (the folder path is shown) |
| The project folder is empty | |
| Created as {}, but the folder now looks like {} | For example a Laravel project whose folder now holds WordPress. |
| Created as {label}, but package.json has {other}, not {package} | |
| The web root {} is gone | Put the folder back, or change the web root in Project settings |
| The web root has no index file | |
| PHP {version} does not fit composer.json | Pick a PHP that fits in Project settings |
| vendor/ is missing while composer.json is there | Run pendevo composer install |
| node_modules/ is missing; the packages are installed on the next start | (a note) |
| package.json is gone | |
| The start command runs the {script} script, but package.json has no {script} script | Change the start command in Project settings |
| Node.js {version} does not fit this folder (package.json `engines.node` {engines}, `.nvmrc`) | Pick a Node.js that fits in Project settings |
| {first} is {}'s lockfile, but the project installs with {} | Remove {} if the project no longer uses it |
| .env is missing (`.env.example` is there, `.env` is not) | Copy .env.example to .env and set its DB_ lines |
| wp-config.php is missing: WordPress is not set up yet, or the file was removed | Open the site to run the WordPress installer |
| configuration.php is missing (Joomla) | |
| {} points at port {port}, where PenDevo has no {} instance | "Add a {} instance in Databases", or when one instance fits, for example "Set DB_PORT={port} in .env ({instance})" |
| The database {database} is not on {} | Run pendevo db create {database} --instance {} |
| The user {user} is not on {} | |
| The app listens on {}; PenDevo gave it {given} through PORT | A hint that names the start command to change (found after a start that timed out) |

Two more warnings show on the open row of a project. A running Laravel project with a stale `public/hot` file (a Vite dev server that stopped) shows "`public/hot` is left from a Vite dev server that stopped. The page loads CSS and JS from Vite and looks broken." with the link **Remove public/hot**. A Node.js app that listens on another port than the one PenDevo gave it shows "Listening on :{listening}, not on its port :{expected}, so {domain} can't reach it." with the link **Fix start command**, which opens [On start commands](#on-start-commands).

**When it runs.** The check runs when PenDevo opens, when you press **Start**, when a watched file changes (`package.json`, `composer.json`, the lockfiles, `.htaccess`, `.env`, `wp-config.php`, `configuration.php`, `.nvmrc` and `artisan`), when you open the project page, when the PenDevo window gets focus, after you change the project's settings, and after an instance's list of databases is read. The same problems show in `pendevo describe --json` (as `problems`) and in a failed `pendevo start`.

## Start with

<a id="start-with"></a>[Start with](README.md#start-with) names the database [instances](README.md#instance) that a project starts first. An instance is one running copy of a database engine with its own port, for example `mysql-8.4` on port 3307 (see [Databases and other instances](databases.md)). In **New project** and on the **Runtime** tab the field **Start with** is a list with a tick box for each instance, grouped by engine, with the port of each. "Started before the project; never stopped with it."

![Start with in New project](images/new-project-start-with.png)

- When you start the project, PenDevo starts its linked instances first and waits for them. Instances that already run are used as they are.
- **Joomla**, **WordPress** and **Laravel** suggest the first MySQL instance, or the first MariaDB instance when there is no MySQL, until you pick.
- When an instance does not start, the project is **Crashed** and says "{instance} did not start: {reason}". The project is not started. Fix the instance and press **Start** again.
- **Stop** on the project never stops an instance, because other projects may use it. Stop it on the Databases page.
- A name that no longer exists is skipped when the project loads: "{project}: Start with names {name}, which is not a database instance any more; it is skipped".

**Connection details.** For each instance that a project starts with, the **Runtime** tab shows a card **Connection details · {instance}** with **Host** (`127.0.0.1`), **Port**, **User** (for example `root`, "or a user made in Databases"), the **Password** (hidden), the **Database** names to pick from, and **Copy** buttons. **Copy URL** copies the connection address and **Open in Databases** opens the instance. A Meilisearch instance also has **Copy .env** and **Master key** lines for Laravel Scout. "For the project's own config. PenDevo does not write them into project files." You put these values into the project's own `.env` or config.

![Connection details on the Runtime tab](images/project-runtime-start-with.png)

## Sharing

<a id="sharing"></a>**Share on the internet…** in a project's **···** menu puts a running project on the internet through [cloudflared](README.md#cloudflared-tunnel) (Cloudflare's tunnel program; install it on the Components page first). A [share](README.md#share-quick-link-your-domain) gives a public address, for example `https://random-words.trycloudflare.com`, that anyone can open while the share lasts. Sharing goes through the Web proxy, which must be running, and the project must run too.

![The Share dialog](images/share-dialog.png)

The dialog says **Public on the internet.** every time: "While it is shared, anyone with the link can open {name} from anywhere: its pages, forms and admin. Share only what you would show in public, and stop sharing when you are done." Then you pick an address:

- **Quick link**: no account. Cloudflare gives a random `https://….trycloudflare.com` address. It changes every time you share. Cloudflare limits how many quick links one network can make; when it refuses, wait a few minutes.
- **Your domain**: needs a Cloudflare account that you connect first. In **Settings** › **Web and domains** › **Sharing** press **Connect Cloudflare**. PenDevo opens Cloudflare's login page ("Waiting for you to log in and pick a domain in the browser…"); pick the domain to use. If Cloudflare does not name it, you can type the domain and press **Save domain**. PenDevo creates one tunnel, `pendevo-<computer>`, and shares each project at a hostname such as `shop.example.com` (a DNS record is added for it). The group then says "Connected: tunnel pendevo-… on example.com." The certificate and tunnel files stay in `<data>\cloudflared\`. **Disconnect** stops the shares on your domain and deletes the tunnel; delete the DNS records in the Cloudflare dashboard if you no longer need them. Until you connect, **Your domain** says "Connect Cloudflare in Settings › Web and domains to share on your own domain." with an **Open Settings** link. In the dialog, type the **Hostname**; it must be on the domain you connected.

If **cloudflared** is not installed, the dialog says "Sharing needs cloudflared, Cloudflare's tunnel program. It is not installed yet." with **Install cloudflared**. If the project is not running: "Start {name} before sharing it."

Press **Share**. The row and the project page show a blue **Shared** bar: "Shared at {address}" with **Copy link** (and a QR code in a popup, which you can scan with a phone), **Open**, **Check again** and **New link**, and **Stop sharing**. A quick link that does not reach the project yet shows an amber "Not reachable yet" with the reason; **Check again** tries again and **New link** asks Cloudflare for a new address.

![A shared project with its QR code](images/share-qr.png)

On the project page the same blue bar sits under the header, and the **Share** button turns into a blue **Shared** button.

![The share bar on the project page](images/project-shared.png)

How the project sees the share: it sees the public address. PHP gets `HTTPS=on` and the public host, so WordPress, Laravel and plain PHP build links on it. The share hides paths that start with a dot, except `.well-known`. A share ends with **Stop sharing**, when the project stops and when PenDevo closes. It is not restored after PenDevo restarts.

Things to know:

- **Laravel with Vite's dev server** (`public/hot`): visitors get no CSS or JS. The dialog says "Vite's dev server is running (public/hot), so visitors get no CSS or JS." Run `npm run build` and stop Vite before sharing.
- **WordPress projects created before PenDevo set `WP_HOME`** keep their address in the database. The dialog says "This WordPress site keeps its address in the database, so its links and redirects point to {domain} and visitors cannot follow them. Add the site address settings to wp-config.php so it follows the address it is opened at." with the button **Add the site address settings** (see [WordPress and a new domain](#wordpress-address)).

The messages: "{project} is shared at {address}. Anyone with the link can open it." · "{project} is shared at {address}, but the link does not open it yet." · "{project} is no longer shared because it stopped." · "The tunnel for {project} ended. Share it again to get a new address." · "The Cloudflare tunnel did not start. {reason}" · "Start the Web proxy before sharing: the tunnel goes through it." · "Install cloudflared in Components before sharing." · "{other} is already shared at {host}." · "{host} is not on {domain}, the domain picked when Cloudflare was connected." · "\"{host}\" is not a hostname, such as {project}.example.com." · "\"{domain}\" is not a domain name, such as example.com." · "Install cloudflared in Components before connecting Cloudflare." · "Connect Cloudflare in Settings › Web and domains before sharing on your own domain." · "Cloudflare is connected: projects can be shared on {domain} through the tunnel {}." · "Cloudflare is not connected. {reason}" · "The login took too long. Connect again and pick a domain in the browser." · "The login ended without a certificate. See {}." · "The tunnel could not be deleted ({reason}); delete it in the Cloudflare dashboard under Networks › Tunnels." · "The DNS records of {} still point at the old tunnel; delete them in the Cloudflare dashboard if you no longer need them." A hostname that already has a DNS record somewhere else is refused.

For `pendevo share`, which needs `--yes`, the messages are: "{name} is {status}; only a running project can be shared. Start it with `pendevo start {name}`, then run `{again}` again." · "--host shares on your own domain through a Cloudflare account, and none is connected. …" · "Vite's dev server is running (public/hot), so visitors get no CSS or JS. Run `pendevo npm run build` and stop Vite (or delete public/hot) for visitors to see the site as it is." · "{name} is not shared; nothing was stopped."
