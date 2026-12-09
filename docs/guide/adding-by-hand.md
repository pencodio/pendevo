# Adding by hand

PenDevo installs builds for you from **Install component** (see [Install and remove builds](components-services-settings.md#install-and-remove)). Sometimes the build you need is not in its list: an older PHP, a Node.js that your old project needs, a build that you compiled yourself, or a PHP extension from [PECL](README.md#pecl) that PenDevo does not offer. This page shows how to put such a thing in place by hand and how PenDevo finds it. Words in a [glossary](README.md#glossary) link are explained there, each with an example.

Two things to know first:

- You copy files only into the `bin` folder of your [data folder](README.md#data-folder). PenDevo never downloads anything for a build that you add by hand, so it never checks one against a checksum either (see [Files added by hand are not checked](#no-sha-256)).
- Try the safe ways first: **Install component**, then **Check for new versions**, then a newer PenDevo (see [Updates](getting-started.md#updates)), which brings new builds. Add by hand only when none of them has the version.

<a id="components-by-hand"></a>
## Components by hand

A [component](README.md#component) is a program such as PHP, Nginx or Node.js, and one installed copy of it is a [build](README.md#build). Every build lives in a folder of its own, `<data>\bin\<component>\<folder>`. PenDevo does not care how the folder got there.

### The steps

1. Download the official Windows build as a zip file from the vendor's site. PenDevo does not do it for you.
2. Unpack the zip. Find the folder that holds the program directly (see the table below). That is the folder to copy, not the folder around it.
3. Copy that folder into `bin\<component>`. On the **Components** page, the button **Open bin\php** (**Open bin** on **All**) opens that folder in Explorer. Give the folder any name you like. Plain names such as `php-8.3.14` are fine, and the [names PenDevo reads](#folder-names) help when the program cannot say its version.
4. Press **Rescan**. PenDevo looks at the folder, and the build appears in the table with a chip **added by hand**.

PenDevo looks at `bin` when it starts, and again after it installs or removes something, but not when you copy a folder in while it runs. So press **Rescan** (or `pendevo components rescan`, see [builds in the command](command.md#components)). The **Rescan** button reads **Scanning…** while it works. PenDevo runs the programs of folders that are new or changed. **Rescan** runs every folder that has no `pendevo.json` yet, even when it did not change (a runtime that you installed since may have made it work).

![The Components page: a build added by hand, and two folders that need attention](images/components.png)

<a id="where-it-goes"></a>
### Where each build goes

The folder must hold the component's main program directly inside, at the place in this table. Without it the folder is **Not recognised**: "no {file} inside". The third column shows the shape of folder names that PenDevo can read a version from (`x.y.z` is the version).

| Component | Folder under `bin` | The main program, directly inside the folder | Names PenDevo reads a version from |
|---|---|---|---|
| PHP | `php` | `php-cgi.exe` (and `php.exe` for the terminal) | `php-x.y.z-nts-Win32-vs17-x64`, `php-x.y.z-Win32-vs17-x64` (no `nts` means thread-safe), `php-5.6.40-nts-Win32-VC11-x86` |
| Apache | `apache` | `bin\httpd.exe` | `httpd-x.y.z-250724-Win64-VS17`, `apache-x.y.z` |
| Nginx | `nginx` | `nginx.exe` | `nginx-x.y.z` |
| MySQL | `mysql` | `bin\mysqld.exe` | `mysql-x.y.z-winx64` |
| MariaDB | `mariadb` | `bin\mariadbd.exe` | `mariadb-x.y.z-winx64` |
| PostgreSQL | `postgresql` | `bin\postgres.exe` | `postgresql-x.y-1-windows-x64-binaries`, `postgresql-x.y`, `pgsql x.y` (two numbers) |
| MongoDB | `mongodb` | `bin\mongod.exe` | `mongodb-windows-x86_64-x.y.z` |
| MongoDB Shell | `mongosh` | `bin\mongosh.exe` | `mongosh-x.y.z-win32-x64` |
| MongoDB Database Tools | `mongodb-tools` | `bin\mongodump.exe` | `mongodb-database-tools-windows-x86_64-x.y.z` |
| Redis | `redis` | `redis-server.exe` | `redis-x.y.z` |
| Meilisearch | `meilisearch` | `meilisearch.exe` | `meilisearch-x.y.z` |
| Mailpit | `mailpit` | `mailpit.exe` | `mailpit-x.y.z` |
| Node.js | `node` | `node.exe` | `node-vx.y.z-win-x64`, `node-vx.y.z-win-x86` |
| Bun | `bun` | `bun.exe` | `bun-vx.y.z` |
| Composer | `composer` | `composer.phar` | `composer-x.y.z` |
| Adminer | `adminer` | `adminer.php` | `adminer-x.y.z` |
| cloudflared | `cloudflared` | `cloudflared.exe` | none (the program says its version) |
| Git | `git` | `cmd\git.exe` | `Git-x.y.z.n-64-bit`, `PortableGit-x.y.z-64-bit`, `MinGit-x.y.z-64-bit`, `git-x.y.z` |
| CA bundle | `cacert` | `cacert.pem` | `cacert-2026-11-04` (a date) |

A zip often has one folder around the build. Copy the folder inside it that has the main program, for example the `Apache24` folder of an Apache zip (its `bin\httpd.exe` is the file in the table), or `xampp\php` out of a XAMPP download: copy only the PHP folder, not all of XAMPP. A folder inside `bin\<component>` whose name starts with a dot is skipped, and a loose file there is ignored.

<a id="folder-names"></a>
### How PenDevo finds the version

PenDevo tries three ways, in this order, and moves to the next when one gives no answer:

1. **It runs the program** with its version option, hidden, for at most 5 seconds: `php -n -v` (`php.exe` when the folder has it, else `php-cgi.exe`), `httpd -v`, `nginx -v`, `mysqld --version`, `mariadbd --version`, `node -v`, `bun --version`, `mailpit version`, `redis-server --version`, `postgres --version`, `mongod --version`, `cloudflared --version`, `git --version`, `meilisearch --version`. For Composer it runs `composer.phar --version` with a PHP build that PenDevo already knows, so add a PHP first. The run also tells PHP's thread safety, its [compiler](README.md#toolset) and x64 or x86.
2. **It reads the version stored inside the program files** (`php8.dll`, `httpd.exe`, `node.exe` and the like), without running them. That is how a build that cannot run yet, for lack of a Visual C++ runtime, still shows its right version. For `composer.phar` it reads the version written in the file.
3. **It reads the folder name**, as in the last column of the table. A folder named `8.4.15` (only the version) counts too. This is the last resort: the name is used only when the first two ways found nothing.

When the program says another version than the folder name does, PenDevo trusts the program and shows the chip **folder name says {version}**. It never renames your folder.

When a build is recognised, PenDevo writes a small file, `pendevo.json`, into its folder. It holds a random id, the component, the version, PHP's thread safety and compiler, the processor, "hand" as its source, how the version was found, and the time. Projects are [pinned](README.md#pin) to the id, so you can rename the folder later and the projects keep working. If you delete `pendevo.json`, the next scan gives the folder the id it had before, unless another folder holds that id now.

<a id="needs-attention"></a>
### Needs attention

A folder that PenDevo cannot use goes under **NEEDS ATTENTION** on a red background, with the reason in the **Used by** column (see [Builds that need attention](components-services-settings.md#needs-attention-in-components)). These are the cases and what to do:

| Text | When | How to get past it |
|---|---|---|
| **Not recognised:** no {file} inside, for example "no php-cgi.exe inside" | The main program is not where the table above puts it. Usual causes: you copied the folder around the build (`xampp` and not `xampp\php`), or one folder too deep. | The row has no **Remove** button. Use the folder button to open the folder, move the build to the right level (or delete the folder), then press **Rescan**. |
| **Not recognised:** This is MariaDB: put it in the mariadb folder | The program in `bin\mysql` says it is MariaDB. | Move the folder to `bin\mariadb`, then **Rescan**. |
| **Not recognised:** This is not MariaDB: MySQL goes in the mysql folder | The program in `bin\mariadb` is not MariaDB. | Move the folder to `bin\mysql`, then **Rescan**. |
| **Not recognised:** {dll} is missing from the folder | The program needs a DLL that belongs to the build and is not in the folder: the copy is half done. | Copy the whole folder again, then **Rescan**. |
| **Can’t run:** needs {runtime} {x64 or x86} · **Get it** | The build needs a [Visual C++ runtime](README.md#vc-runtime) that is not installed, for example "VC++ 2012 x86". Hover the text to see the missing DLL. | **Get it** opens Microsoft's download page. PenDevo never installs a runtime itself. Install it, then **Rescan**. |
| **Version unknown:** it did not say its version | The program runs and has no version inside, and the folder name has none. | Rename the folder so that its name holds the version (for example `php-8.3.14`), then **Rescan**. |
| **Missing:** no {file} inside | A build that PenDevo already knew has lost its main program. | Copy the build again, or **Remove** the folder. |

The command says the same in other words. `pendevo components rescan` ends with "Scanned bin: 20 usable builds, 1 folder needs attention." and lists each folder with its reason, and `pendevo components list` shows the reason as `problem`: "Cannot run: it needs the VC++ 2012 x86 runtime (msvcr110.dll is missing). Install it from Microsoft, then run pendevo components rescan.", "PenDevo cannot tell its version; rename the folder to include it, then run pendevo components rescan." or "Its main program is gone; install it again or remove the folder." See [`pendevo components`](command.md#components).

A folder that you copied from the `bin` of another PenDevo already has a `pendevo.json`. PenDevo reads it and runs nothing. If another folder holds the same id (you copied a build on this PC), the folder that was there first keeps the id and the copy gets a new one and the chip **added by hand**. Two builds of the same version are two builds, side by side: each has its own row, **Used by** and **Remove**, and a version list shows both, with the folder name added.

<a id="older-builds"></a>
## Older PHP and Node.js builds

PenDevo's version list starts at PHP 5.6 (x64 only) and at Node.js 10, so a project that needs a PHP below 5.6, any x86 PHP build, or a Node.js below 10 needs a build by hand. These versions are old and get no fixes. The [**Old build** box](components-services-settings.md#install-and-remove) of **Install component** warns about the same things.

An example: an old project needs the x86 build of PHP 5.6.40, and the list has only its x64 build.

1. On `windows.php.net`, in the old releases (the archives), download the zip of the **Non Thread Safe** (`nts`) build. Its name is `php-5.6.40-nts-Win32-VC11-x86.zip`. Take the **NTS** one: PenDevo runs PHP with `php-cgi.exe`, which needs it.
2. Unpack it into a folder and copy that folder into `bin\php`, for example as `bin\php\php-5.6.40-nts-Win32-VC11-x86`. The `php-cgi.exe` must be directly inside.
3. Press **Rescan**. The row reads "5.6.40 · NTS x86". It may say **Can’t run:** needs VC++ 2012 x86 · **Get it**. A PHP 5.6 build is made with Visual C++ 2012 (the `VC11` in its name), and a PC without that runtime cannot start it. Install the runtime for the processor (x86) that the row names, then press **Rescan** again.
4. Pick the build in the project's **Runtime** tab (see [Change versions](projects.md#change-versions)), or in **New project**.

A PHP x86 build has 32-bit integers and cannot work with files over 2 GB, and a PHP series past its end of life gets no security fixes. Keep such a project on your own PC.

For Node.js, take the zip `node-v<version>-win-x64.zip` (or `win-x86`) of the exact version from `nodejs.org/dist`, unpack it, and copy the folder that holds `node.exe` (it is named `node-v<version>-win-x64`) into `bin\node`. PenDevo's list keeps the newest patch of every major from Node.js 10 up.

<a id="catalog-extra"></a>
## catalog.extra.json: your own versions

When you want a version in the list of **Install component**, so that PenDevo downloads it itself, write it in a file named `catalog.extra.json` in your data folder (`<data>\catalog.extra.json`; the file is not there at first). It adds to PenDevo's [version list](README.md#version-list) (see [Check for new versions](components-services-settings.md#check-for-new-versions)). This route is better than copying by hand when you know the download address and the checksum: PenDevo downloads over HTTPS, and checks your SHA-256 before it unpacks.

```json
{
  "schema": 1,
  "releases": [
    {
      "kind": "nginx",
      "version": "1.99.1",
      "build": "stable",
      "urls": ["https://nginx.org/download/nginx-1.99.1.zip"],
      "sha256": "<64 lowercase hex characters>"
    }
  ]
}
```

The version here is only an example. The fields are:

| Field | Meaning |
|---|---|
| `schema` | Always `1`. The file does not load without it. |
| `kind` | The component: `php`, `apache`, `nginx`, `mysql`, `mariadb`, `redis`, `postgresql`, `mongodb`, `mailpit`, `node`, `bun`, `composer`, `ca_bundle`, `adminer`, `cloudflared`, `git`, `meilisearch`, `mongosh` or `mongodb_tools`. |
| `version` | Letters, digits, `.`, `-` and `_` only. It becomes part of the folder name. |
| `urls` | One or more download addresses, tried in order. Each must start with `https://`. |
| `sha256` | The SHA-256 of the download as 64 **lowercase** hex characters. In PowerShell: `(Get-FileHash .\file.zip -Algorithm SHA256).Hash.ToLower()`. Without it (and without `sha1`) the install can only check that the zip opens and the program reports the version: the dialog says so in the amber **Checksum** line. |
| `sha1` | A 40-character lowercase SHA-1, for a source that publishes only that. |
| `build` | The words shown next to the version, for example `NTS x86 VC11`. |
| `arch` | `x64` (the default) or `x86`. |
| `size` | The size of the download in bytes, for the size cap and the progress bar. |
| `archive` | `zip` (the default), `file` (a single file such as `composer.phar`; needs `file_name`) or `tar_bz2`. |
| `root` | The folder inside the zip to install (for Apache, `Apache24`). Without it a zip with one folder around everything is unpacked without that folder. |
| `skip` | Paths inside the build that are left out, such as `doc` or `bin/*.pdb`. |
| `file_name` | The file name of a single-file download. |
| `lts`, `end_of_life`, `support_until`, `note`, `archived` | The marks the list shows (LTS, end of life and its last day, a note, "older builds"). |

An entry with the same component, version and processor as one in the list replaces it. PenDevo reads the file when it starts and after **Check for new versions**, so restart PenDevo or press that button after you change it. It never writes the file. The **Check for new versions** button keeps your entries, which come after the ones it reads. A broken file does not stop PenDevo: it uses its own list and says so in a message when it starts.

| Message | When | How to get past it |
|---|---|---|
| catalog.extra.json is not valid JSON: {message}. Fix the file or delete it. | The file is not valid JSON, or a field has the wrong type or is missing (`schema`). | Fix the file, or delete it, then restart PenDevo. |
| catalog.extra.json: {component} {version}: {message}. Fix this entry or remove it. | One entry breaks a rule. The message is one of the next six lines. | Fix that entry. |
| the version may only contain letters, digits, '.', '-' and '_' | The `version` has another character (a space, `/`, …). | Use a plain version. |
| no download address · {url} is not an HTTPS address | `urls` is empty, or an address does not start with `https://`. | Give an HTTPS address. |
| sha256 must be 64 lowercase hex characters · sha1 must be 40 lowercase hex characters | The checksum has the wrong length, or a capital letter (`Get-FileHash` prints capitals). | Write 64 (or 40) lowercase characters. |
| root "{root}" must be one plain folder name | `root` holds a path, a colon or a wildcard. | Name one folder. |
| skip "{path}" must be a path inside the build, such as "doc" or "bin/*.pdb" | `skip` points outside the build. | Use paths inside the build; `*` only in the last name. |
| a single-file download needs file_name · file_name "{name}" must be one plain file name | `archive` is `file` and `file_name` is missing or not a plain name. | Add a plain `file_name`. |
| Cannot read {path}: {error} | Windows refused to read the file. | Check the file's permissions. |

<a id="pecl-extensions"></a>
## PHP extensions from PECL

A PHP [extension](README.md#extension) is a DLL that PHP loads from the `ext` folder of its build. The **Extensions** card in a project's **PHP** tab lists every file `ext\php_<name>.dll` of the project's PHP build with a tick box (see [Extensions](projects.md#extensions)). PenDevo installs four extensions from [PECL](README.md#pecl) itself: `redis`, `apcu`, `imagick` and `mongodb`, with a SHA-256 that it carries, for the PHP series it has a build for (7.4 to 8.5 for `redis`, 7.4 to 8.6 for the others). By hand you can add any other extension, or one of these for a PHP that is not covered: for example PHP 7.3.33 or an older series, or a series so new that PenDevo's list has no build for it yet. PECL publishes its Windows builds at `https://downloads.php.net/~windows/pecl/releases/`.

### Pick the right file

A PHP extension is a compiled program that works only with the PHP it was made for. Four things must match your PHP build exactly:

| What | Where to read it | Example |
|---|---|---|
| The PHP series (two numbers) | The PHP folder name, or the **Folder** column on **Components** | `8.4` of `php-8.4.16-nts-Win32-vs17-x64` |
| NTS or TS | The folder name (`nts`; no `nts` means thread-safe) or the **Build** words under the version | `nts` |
| x64 or x86 | The folder name or the **Build** words | `x64` |
| The [compiler](README.md#toolset) | The folder name, or the output of `php -v`: Visual C++ 2022 is `vs17`, 2019 is `vs16`, 2017 is `vc15` (PHP 7.4 uses `vc15`), 2015 is `vc14`, 2012 is `vc11` | `vs17` |

For the builds PenDevo pins, the compiler is `vc15` for PHP 7.4, `vs16` for 8.0 to 8.3, `vs17` for 8.4 and 8.5, and `vs18` for 8.6. Always use the NTS build: PenDevo runs PHP as `php-cgi.exe`.

On the PECL page, open the folder of the extension, then the folder of its version, and take the zip whose name has your four values:

```
php_<extension>-<extension version>-<series>-nts-<compiler>-<x64 or x86>.zip
php_redis-6.3.0-8.4-nts-vs17-x64.zip
```

Take the newest version that has a zip for your series. The newest version often has no build for an old PHP: look in the folder of an older version. PECL does not publish a build for every combination.

### Copy it in, Rescan, tick it

1. Unpack the zip. Copy `php_<name>.dll` into the `ext` folder of your PHP build, for example `bin\php\php-8.4.16-nts-Win32-vs17-x64\ext`. Leave out the `.pdb` files and the documents.
2. If the zip holds other DLLs (libraries that the extension needs), copy them into the PHP folder, next to `php-cgi.exe`. PenDevo puts the PHP folder first on PATH for the project's processes.
3. Press **Rescan** on **Components**. PenDevo reads the `ext` folder again.
4. Open the project, **PHP** tab, **Extensions** card. The new extension has a tick box, named after the file without `php_` and `.dll`. Tick it and press **Save and restart**: the project gets a new `php.ini` with the `extension=` line, and `php-cgi` restarts. A terminal command does the same: `pendevo ext enable <name>` (see [`pendevo ext`](command.md#exec)).

Opcache and Xdebug are never in the list: OPcache is always on, and Xdebug has its own switch (see [Xdebug](projects.md#xdebug)). An extension is off at first, except the usual list that PenDevo turns on (see [Extensions](projects.md#extensions)). Only a file named `php_<name>.dll` is listed.

If PHP cannot load the DLL (the series, the thread safety, the processor or the compiler does not match), the extension does not work, and PHP writes why to `php-error.log` of the project. Open the project's **Logs** tab and pick `php-error.log`.

### imagick and ImageMagick

[imagick](README.md#extension) is a PHP extension for images. It does not work alone: it needs the ImageMagick libraries, which come in the same zip. PenDevo puts them in `<php>\imagick\`. By hand, do the same with the zip of `php_imagick-<version>-<series>-nts-<compiler>-x64.zip`:

| File in the zip | Where it goes |
|---|---|
| `php_imagick.dll` | `<php>\ext\` |
| The ImageMagick libraries (`CORE_RL_*.dll`), the coders and filters (`IM_MOD_RL_*.dll`, and the like): every other `.dll` at the top of the zip | `<php>\imagick\` |
| The `config` folder (for example `config\policy.xml`) | `<php>\imagick\config\` |
| The `.pdb` files, the documents and the examples | Leave them out. |

When the folder `<php>\imagick` exists, PenDevo puts it on PATH and sets the variable `MAGICK_HOME` to it for the project's PHP and terminals. That is how imagick finds its libraries and coders. Then do the steps above: **Rescan**, tick **imagick** in the **PHP** tab, **Save and restart**.

**An example: imagick for PHP 7.3.33.** The list of PenDevo has PHP 7.3.33, but its pinned PECL builds start at PHP 7.4, so the **PHP** tab offers no **Install** for imagick there. Its folder is `php-7.3.33-nts-Win32-VC15-x64`, so the series is `7.3`, the build NTS, the processor x64 and the compiler `vc15`.

1. Open `https://downloads.php.net/~windows/pecl/releases/imagick/`, then the folder of the newest version that has a zip with `7.3-nts-vc15-x64` in its name.
2. Download that zip, and unpack it.
3. Copy `php_imagick.dll` into `bin\php\php-7.3.33-nts-Win32-VC15-x64\ext`.
4. Create the folder `bin\php\php-7.3.33-nts-Win32-VC15-x64\imagick`. Copy into it every other `.dll` from the top of the zip, and the `config` folder.
5. Press **Rescan**. Open a project that runs PHP 7.3.33, **PHP** tab, tick **imagick**, press **Save and restart**.

The same steps work for a PHP series that PenDevo does not pin yet, such as one that was just released: use the series and the compiler of that PHP in the file name.

<a id="no-sha-256"></a>
## Files added by hand are not checked

PenDevo checks every download that it makes itself against a [SHA-256](README.md#sha-256) (or a SHA-1 when only that is published, with an amber note). It has nothing to compare with for a file you copied in, so it checks nothing:

- A build that you copy into `bin` is recognised by running it, so PenDevo runs a program that you chose. Take builds only from the vendor's own site, over HTTPS.
- A PECL extension DLL that you copy into `ext` is loaded by PHP into every project that ticks it.
- PenDevo does not check a `pendevo.json` that came with a folder either.

**When PenDevo installs a PECL extension for you** (**Install** on the **PHP** tab, or `pendevo ext enable`, which downloads the extension first), these messages tell you what went wrong or done:

| Message | When | What to do |
|---|---|---|
| {extension} {version} is installed in {php_label}. Turn it on in a project's PHP tab. | The install worked. | Tick the extension on the project's **PHP** tab. |
| PenDevo has no {extension} build for PHP {series}. | PenDevo has no pinned build for that PHP series. | Add the DLL by hand, as above. |
| The {extension} download does not match its SHA-256 (expected {expected}, got {actual}). | The download is not the pinned file. It is thrown away. | Try again. |
| The {extension} zip has no php_{extension}.dll. | The zip holds no extension DLL. | Try again; if it keeps failing, add the DLL by hand. |
| The {extension} zip cannot be read: {message} | The zip is damaged. | Try again. |
| The {extension} zip unpacks to more than {limit}, far more than the extension needs, so it was not installed. | The zip is far bigger than an extension. | Try again later. |
| The install was cancelled. | You pressed **Cancel**. | Nothing to do. |
| PHP {version} has no extension {wanted}, and PenDevo has no PECL build of it for this PHP. Its extensions: {list}. Run pendevo ext list to see them. | `pendevo ext enable` for an extension that PHP has not got. | Pick one from the list. |
| PHP {version} has no extension {name} ({from}), and PenDevo has no PECL build of it for this PHP. The project is created without it (a warning only); tell the user, as the project may not run without it. | `pendevo create` finds an `ext-*` requirement that PHP lacks. | Add the DLL by hand, or accept that the project may not run. |

The pinned PECL builds that PenDevo installs have a SHA-256 taken when they were pinned (the PECL site publishes none). If the vendor gives you a checksum, compare it yourself: `(Get-FileHash .\file.zip -Algorithm SHA256).Hash`. If you want PenDevo to check the download, use [`catalog.extra.json`](#catalog-extra) with the `sha256` that you got from the vendor.

<a id="removing"></a>
## Removing what you added

- **A build.** On **Components**, **Remove** deletes the folder of a build, also one that you added by hand, at once and without a question (see [Remove a build](components-services-settings.md#remove)). It is greyed out while a project, an instance or the Web proxy uses the build: hover it to see who, switch them to another build, then remove. A **Not recognised** row has no **Remove** button: delete its folder in Explorer, then press **Rescan**. If you delete a build in Explorer while a project uses it, the project says "PHP 8.4.15 missing" (see [Versions and builds](projects.md#versions-and-builds)); press **Rescan** to make the Components page match, and **Remove** says "{folder} is not in the {component} folder any more." when you press it too late.
- **A PECL extension.** In the **PHP** tab, the four extensions `redis`, `apcu`, `imagick` and `mongodb` have **Remove**, also when you copied the file in by hand. It deletes `php_<name>.dll` (for imagick also the `imagick` folder) from the PHP build, and is refused with "{extension} is loaded by {projects}. Stop it first." while a running project has it on. Success: "{extension} is removed from PHP {version}." Any other extension that you added has no button: untick it in each project, delete the DLL in Explorer, then press **Rescan**.
- **An entry of `catalog.extra.json`.** Delete its lines, then restart PenDevo or press **Check for new versions**. Builds that you already installed from it stay.
- **The Terminal PATH.** When you remove a build that is on the Terminal PATH, that row goes to **None**.

### What PenDevo will not touch

- It never renames or deletes your folders in `bin` while it scans. It deletes only its own unfinished installs (folders named `.tmp-…`) when it starts.
- It writes only `pendevo.json` into a folder that it recognised. It writes nothing else into your build, and it does not change the build's own `php.ini`: every project has its own, in PenDevo's data folder.
- It puts files into a PHP build only when you press **Install** on an extension or Xdebug in the **PHP** tab.
- It never writes `catalog.extra.json`.
- Database data is not in the build folder (it is in `<data>\databases`), so removing or replacing a database build does not delete a database.
- It never changes a PATH of yours: the Terminal PATH page works with a folder of its own (see [Terminal PATH](components-services-settings.md#terminal-path)).
