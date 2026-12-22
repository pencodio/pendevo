# Troubleshooting

This page lists the problems that people meet most, with what you see, why it happens and what to do. Every message is quoted as PenDevo shows it. Words in a [glossary](README.md#glossary) link are explained there, each with an example. For the details of a feature, the sections here link to the page that explains it.

Start with the table. If your problem is not in it, read [Where the logs are](#where-the-logs-are) and use **Copy diagnostics** (see [Copy diagnostics](#copy-diagnostics)) to get a report you can send.

| What you see | Go to |
|---|---|
| A toast or a project says a [port](README.md#port) "is in use" | [A port is in use](#a-port-is-in-use) |
| A project is **Crashed**, stays **Starting**, or the page does not open | [A project does not start](#a-project-does-not-start) |
| The browser warns about the certificate | [The browser warns about the certificate](#the-browser-warns-about-the-certificate) |
| A row on **Components** has a red background | [A component needs attention](#a-component-needs-attention) |
| An amber line under **Projects folder** in **Settings** | [Warnings about the PenDevo folder](#folder-warnings) |
| The `pendevo` command says it cannot reach PenDevo | [The pendevo command cannot reach PenDevo](#the-pendevo-command-cannot-reach-pendevo) |
| A database connection broke after the PC slept | [After the PC sleeps](#after-the-pc-sleeps) |
| PenDevo is slow to open or to start things | [PenDevo starts slowly on a hard disk](#pendevo-starts-slowly-on-a-hard-disk) |
| You need a log, or a report for a bug | [Where the logs are](#where-the-logs-are) |

<a id="a-port-is-in-use"></a>
## A port is in use

A [port](README.md#port) is a number that a program listens on, such as 80 for the Web proxy or 3307 for a database. Only one program can listen on a port. When another program already holds it, the service that needs it cannot start.

PenDevo checks the port before it starts a program. It then shows the reason as "port {number} is in use" and names the program that holds it. The name comes from Windows, so the message tells you what to stop.

### The Web proxy and port 80

The [Web proxy](README.md#web-proxy) listens on port 80. When something else holds it, a toast says:

> The Web proxy did not start. Port 80 is in use by httpd.exe (PID 7120). Stop it, or pick another Web proxy port in Settings › Web and domains.

`httpd.exe` is the program's file name. The [PID](README.md#pid) is the number that Windows gives to that running program. Use them to find it: `Ctrl+Shift+Esc` opens the Task Manager, where the **Details** tab lists programs by PID. Stop the program, or leave it and give PenDevo another port: open **Settings** › **Web and domains**, change **Web proxy port**, press **Save**, and start the Web proxy again (see [Web proxy](components-services-settings.md#web-proxy)).

**The program is "Windows (HTTP.sys, PID 4)".** PID 4 is Windows itself. Windows web services such as IIS (Microsoft's web server) and the World Wide Web Publishing service listen on port 80 through a part of Windows named [HTTP.sys](README.md#http-sys). In that case the toast says:

> The Web proxy did not start. Port 80 is in use by Windows (HTTP.sys, PID 4): IIS or another Windows web service holds it; netsh http show servicestate lists them. Stop it, or pick another Web proxy port in Settings › Web and domains.

To see which service it is, open a terminal and run:

```
netsh http show servicestate
```

Stop that service (for IIS, stop the World Wide Web Publishing service in the Windows **Services** list), or pick another **Web proxy port**.

**A leftover from an earlier PenDevo session.** When the program that holds the port is one from PenDevo's own `bin` folder, that PenDevo did not stop (for example, it crashed), the message adds where it came from, and the toast has a **Stop** button:

> The Web proxy did not start. Port 80 is in use by nginx.exe (PID 5120), left over from a previous PenDevo session. Stop it, or pick another Web proxy port in Settings › Web and domains.

Press **Stop** on the toast. PenDevo ends that program and its child programs, and says "{program} (PID {pid}) stopped. Start the service again." Then start the service again. The dialog **Services still running** and **Clean up orphans** do the same for every such program at once (see [Orphans and leftovers](components-services-settings.md#orphans-and-leftovers)).

**A warning about `[::1]`.** Port 80 can be free on `127.0.0.1` and busy on `[::1]`, the IPv6 address of your own PC. The Web proxy then still starts, with this warning: "Port 80 on [::1] is used by {program}, so the Web proxy listens on 127.0.0.1 only. Programs that try [::1] first, such as Node 18, cannot open .localhost domains until it is free and the proxy restarts." Browsers still work. Stop that program and restart the proxy if a Node.js program cannot open a `.localhost` name.

### Other services and projects

The same clause appears in the toast for a [database instance](README.md#instance), a project's web server, php-cgi and an app that cannot start. It reads "port {number} is in use by {program} (PID {pid})", or the "left over" form with **Stop**, or the HTTP.sys form above.

What to do:

1. Read the program name. If it is one you do not need, stop it. If it is `mysqld.exe` or another program from `bin` and the message says "left over from a previous PenDevo session", press **Stop** on the toast.
2. If you need that program, give the project another port. For a project, stop it, then use **Reassign ports** in the **···** menu (see [The ··· menu](projects.md#project-menu)): it changes only the ports that another program holds. Or type another number in **Backend port** or **App port** on the **Runtime** tab. The messages are "Port {port} is used by another program. Pick another port or leave it on Auto." and "Port {port} is already reserved by {other}. Use Reassign ports." (see [Ports](projects.md#rules-ports)).
3. For Mailpit, change its ports in **Settings** › **Ports and network** (see [Mailpit](components-services-settings.md#mailpit)). For local HTTPS, change **HTTPS port** in **Settings** › **Web and domains** (see [Local HTTPS](projects.md#local-https)).
4. A database instance keeps its port. Stop the program that holds it, then start the instance again. To change an instance's port you add a new instance, because **Auto** takes the first free port from the engine's range (see [Add an instance](databases.md#add-instance)).

To find a program yourself, run `netstat -ano | findstr :3307` in a terminal (change `3307` to your port). The last number on the line is the PID. `tasklist /FI "PID eq 5120"` shows the program's name.

![Toasts: the message, View log, Restart and the copy icon](images/toasts.png)

<a id="a-project-does-not-start"></a>
## A project does not start

A project that cannot start shows **Crashed** (red) in the list, or stays **Starting** (blue) for a long time. Work through these steps in order.

1. **Open the row.** A Crashed project opens by itself. It shows one chip for each process (PHP, the web server, each app process), with **Restart** and **View log**, an error line and the warnings. See [The list of projects](projects.md#project-list).
2. **Read the log.** **View log** opens the log of that process. The **Logs** tab of the project page shows the same, with a **Hint** box when PenDevo knows the problem (see [Logs tab](projects.md#logs) and the list of hints in [Where the logs are](#where-the-logs-are)).
3. **Read the reason.** The **Logs** tab names it after the process ("crashed · {reason}"), and **Copy diagnostics** does too. It is one of these:

| Reason you see | What it means | What to do |
|---|---|---|
| port {number} is in use | Another program holds a port the project needs. | See [A port is in use](#a-port-is-in-use). |
| did not open port {number} | The program runs, but nothing answers on its port within the start limit. For a Node.js or Bun project, the app may listen on another port than the one PenDevo gave it. | Read the log. For a dev server, check the start command: PenDevo gives the port in `PORT` and in `{port}` (see [Node tab](projects.md#node-tab)). The project check names a start command that listens elsewhere. |
| exited during start | The program ended before its port answered. | Read the log: the last lines say why (a wrong `php.ini` line, a missing extension, a syntax error in a config file). |
| stopped unexpectedly | The program ran and then ended. | Read the log, then press **Restart**. |
| {instance} did not start: {reason} | A database that the project starts first ([Start with](README.md#start-with)) failed. The project is not started. | Fix the instance on the **Databases** page, then press **Start** again (see [Start with](projects.md#start-with)). |
| PHP 8.4.15 missing | The PHP build or Node.js build that the project is pinned to is not installed. | Press **Install**, or pick another build on the **Runtime** tab (see [Change versions](projects.md#change-versions)). |

4. **Look at the project check.** An amber triangle after the name, or the band "This project needs a look", names a problem in the folder: a missing `vendor/`, a start command that runs a script that `package.json` does not have, a `.env` that points at a port where PenDevo has no database. See [The project check](projects.md#project-check).
5. **Try again.** **Restart** on a Crashed project starts it once more. The crash toast says "{process} of {project} stopped unexpectedly (exit code {n}). Check its log, then restart it." and has **View log** and **Restart** buttons.

**How many automatic restarts there are.** PenDevo restarts php-cgi and a project's web server by itself after a crash, up to 3 times in 60 seconds. After that the project stays Crashed and waits for you. For an app process the box **Restart automatically** on the **Behaviour** tab turns this on or off (see [Behaviour tab](projects.md#behaviour-tab)).

**Start timeouts.** The Web proxy, Mailpit, php-cgi and the web servers may take up to 5 minutes to open their port while their process lives, and a database up to 20 minutes (see [Start order](projects.md#start-order) and [Start order and a slow disk](databases.md#start-order-on-a-slow-disk)). A project that is **Starting** for a while on a slow disk is usually not stuck; the log shows whether it works.

**The page does not open, but the project runs.** Open the project with its port to see whether the app answers: **Open by port** in the **···** menu opens `http://127.0.0.1:{port}`. If that works and the domain does not, check that the Web proxy runs (**Services** page) and that the domain ends in your [suffix](README.md#domain-suffix) or `.localhost` (see [Domains and aliases](projects.md#domains-and-aliases)). If a `.localhost` name does not resolve inside a project's own code, see [Calls between projects](projects.md#calls-between-projects).

**Opening the link of a stopped project.** The [start page](README.md#start-page) shows each part with its state. A part that fails shows **Failed** and the last log lines. See [Start on first visit](projects.md#start-on-first-visit).

![The Logs tab of a crashed project](images/project-tab-logs.png)

<a id="the-browser-warns-about-the-certificate"></a>
## The browser warns about the certificate

A browser warns when it does not trust the [certificate](README.md#certificate-ca) of a site. For `https://shop.localhost` the certificate comes from a [CA](README.md#certificate-ca) that PenDevo makes. Windows must trust that CA, once. Check these causes in order.

1. **Local HTTPS is not set up.** Open **Settings** › **Web and domains**, find **Local HTTPS** and press **Set up HTTPS**. Windows asks once to trust the PenDevo CA. If you press **No**, PenDevo says "Local HTTPS was not set up: Windows was not allowed to trust the PenDevo CA." Press **Set up HTTPS** again and answer **Yes**. See [Local HTTPS](projects.md#local-https).
2. **Windows does not trust the CA any more.** The group says "Windows does not trust the PenDevo CA, so browsers warn. Set up HTTPS asks again." Press **Set up HTTPS**.
3. **The CA has ended.** The group says "Ended on {day}. Renew it now: browsers warn on every project." A CA lasts three years. Press **Renew**. Windows asks twice, to add the new CA and to remove the old one.
4. **The domain suffix changed.** After you change the suffix, the group says "This CA does not sign .{suffix} names, so browsers warn on them; .localhost names still work. Renew it for .{suffix}. Windows asks twice." Press **Renew**. An older CA may say "This CA can sign the name of any website. Renew it once so it signs only {names}. Windows asks twice; HTTPS keeps working until then." Renew it once as well.
5. **The data folder came from another PC or Windows account.** The CA's key is [encrypted](README.md#dpapi) for one Windows account. On the new account, press **Remove**, then **Set up HTTPS**.
6. **You use Firefox.** Firefox uses the Windows store only when `security.enterprise_roots.enabled` is `true`. Type `about:config` in its address bar, search for that name and set it to `true`, then reload the page.
7. **You opened a port, not a domain.** `https://127.0.0.1:8080` has no certificate, because a [backend port](README.md#backend-port) speaks plain HTTP. Open `http://127.0.0.1:8080`, or use the project's domain.
8. **The name is not one of the project's.** A certificate covers the project's domain and its aliases. Another name never reaches PenDevo and gets no certificate (see [Domains and aliases](projects.md#domains-and-aliases)).

A project's own certificate is made again by itself when its names change and when fewer than 30 days are left. No action is needed.

<a id="a-component-needs-attention"></a>
## A component needs attention

A folder under `bin` that PenDevo cannot use goes under **NEEDS ATTENTION** on a red background on the **Components** page. The column **Used by** says why.

![The Components page, with builds that need attention](images/components.png)

| Text | What to do |
|---|---|
| **Not recognised:** {reason}, for example "no php-cgi.exe inside" | The folder is not the build that the component expects. Fix or delete the folder in Explorer, then press **Rescan**. See [Where each build goes](adding-by-hand.md#where-it-goes). |
| **Can’t run:** needs {runtime} {x64} · **Get it** | A [Visual C++ runtime](README.md#vc-runtime) (Microsoft's libraries that some programs need) is not installed. Press **Get it**, which opens Microsoft's download page. PenDevo never installs it for you. Install the package for the processor the row names (x64 or x86), then press **Rescan**. |
| **Version unknown:** it did not say its version | Rename the folder so that its name holds the version, for example `php-8.3.14`, then press **Rescan**. |
| **Missing:** no {main program} inside | Install the build again, or press **Remove** on the row. |

A build that you just installed from **Install component** can also fail: "a DLL it needs is missing. Install the latest Microsoft Visual C++ Redistributable (x64) from Microsoft, then install again." and "{program} does not run: {message}". Install the runtime, then install the build again. The older a PHP build is, the older the runtime it needs: PHP 5.6 needs the Visual C++ 2012 x86 runtime (see [Older builds](adding-by-hand.md#older-builds)).

The full list of states and what each button does is in [Builds that need attention](components-services-settings.md#needs-attention-in-components). A build that you copied in by hand is explained in [Adding by hand](adding-by-hand.md).

<a id="folder-warnings"></a>
## Warnings about the PenDevo folder

**Settings** › **General** shows an amber line under **Projects folder** when the data folder or the projects folder has a known problem. **Copy diagnostics** lists the same lines. Nothing is blocked; the lines only warn. They are:

- "The data folder is inside OneDrive: sync locks node_modules and database files. Use a short path outside it, such as D:\PenDevo\." The same is said for Dropbox and Google Drive. A sync program locks files while PenDevo and your tools write them. Move the PenDevo folder out of the synced folder.
- "The data folder has spaces in the path, which break some native module builds. A short path such as D:\PenDevo\ avoids this." Some npm packages build native code with tools that fail on spaces.
- "The data folder has characters other than plain English letters in the path (such as é or ü), which break some native module builds. A short path such as D:\PenDevo\ avoids this."
- "The data folder path is longer than 45 characters: deep node_modules folders can pass Windows' 260-character limit. A short path such as D:\PenDevo\ avoids this." Windows stops many programs at 260 characters in a path, and `node_modules` folders nest deeply.

Where the problem is in both folders, the line says "The data and projects folders" and uses the plural. For the projects folder it says "The projects folder". To fix it, move the PenDevo folder (copy the whole folder, close PenDevo first) or pick another projects folder in **Settings** › **General**. The details and a picture are in [Getting started](getting-started.md#folder-warnings).

<a id="the-pendevo-command-cannot-reach-pendevo"></a>
## The pendevo command cannot reach PenDevo

The `pendevo` command talks to the running PenDevo through a [command pipe](README.md#command-pipe). Three cases are common.

- **PenDevo is not running.** The command opens it in the tray and waits up to 120 seconds. In an [elevated terminal](README.md#elevated-terminal) it does not, because PenDevo must not run as administrator: "PenDevo is not running, and this terminal runs as administrator: PenDevo is never opened from it, because it would run as administrator too. Start PenDevo from the Start menu, or run the command in a terminal that is not elevated." The other messages are in [When PenDevo is not running](command.md#when-pendevo-is-not-running).
- **Another Windows account holds the pipe.** On the **Terminal PATH** page the row of the command shows a red chip **Cannot reach PenDevo** and a **Try again** button. Sign that account out or restart Windows, then press **Try again**.
- **Another PenDevo of yours answers.** The chip is amber, **Reaches another PenDevo**, and a box names its program. The command then works on that PenDevo, not on this one. Close it, then press **Try again**.

![The pipe is taken by another account](images/terminal-path-pipe-taken.png)

The command's error kinds `not_running`, `elevated`, `not_loaded`, `closing`, `unreachable` and `protocol` are in [Exit codes and error kinds](command.md#json-and-exit-codes). `unreachable` reads "Cannot talk to PenDevo: {error}. Run the command again; if it keeps failing, restart PenDevo."

<a id="after-the-pc-sleeps"></a>
## After the PC sleeps

When the PC sleeps or hibernates, Windows freezes every program and wakes it as it was, so your services keep running. PenDevo only has to keep its own timers right:

- **A start does not time out because of the sleep.** PenDevo counts its start timeouts and its restart counter without the time the PC slept. After the PC wakes, PenDevo waits 10 seconds, and a start that was running then gets its full time again.
- **A database connection may have been closed.** MySQL closes idle connections after a time (`wait_timeout`). Within 5 minutes after the PC wakes, PenDevo recognises a log line such as `MySQL server has gone away`, `Lost connection to MySQL server`, `PROTOCOL_CONNECTION_LOST`, or `ECONNRESET` on a MySQL port of `127.0.0.1`. The **Hint** box of the **Logs** tab then says: "The app's database connection was closed while the PC slept (MySQL closes idle connections after wait_timeout). It reconnects on the next try, or restart the app."
- **PenDevo's own log** has the lines "the PC is going to sleep" and "the PC woke up" with their times (see [Where the logs are](#where-the-logs-are)).

**When Windows shuts down or you sign out.** PenDevo asks Windows to wait while it stops the services, and Windows shows "PenDevo is stopping its services (MySQL shuts down cleanly)." So a database is closed in the proper way.

<a id="pendevo-starts-slowly-on-a-hard-disk"></a>
## PenDevo starts slowly on a hard disk

On a hard disk (HDD) the first start after you switch on the PC is slow, because Windows reads each part of the program from the disk when it is used first. PenDevo does these things to help:

- It shows the window first, with the sidebar locked and "Loading…" under the title, and names the step it is on ("Reading settings…", "Reading projects…", "Scanning components in bin…"). See [First start](getting-started.md#first-start).
- After the first frame it reads its own file once, in a quiet background thread, so that later pages open from memory. Nothing waits for this.
- It does not read the database backup folders at start. An instance's folder is read the first time its page is shown, and again after each backup, import and delete.
- It starts things one after another: the Web proxy and Mailpit, then the database instances one at a time (light ones before heavy ones), then the projects together. See [Start order](projects.md#start-order).
- It waits as long as a program lives: up to 5 minutes for the Web proxy, php-cgi and web servers, up to 20 minutes for a database. See [Start order and a slow disk](databases.md#start-order-on-a-slow-disk).

What you can do: wait for the first start, keep the PenDevo folder on an SSD if you have one, and untick **Start this project** (under **When PenDevo opens** on the **Behaviour** tab) and **Start when PenDevo opens** (on an instance) for what you do not need every day (see [Start order](projects.md#start-order)).

<a id="where-the-logs-are"></a>
## Where the logs are

Every log is a plain text file under the `logs` folder of your [data folder](README.md#data-folder) (`<data>\logs`). **Settings** › **General** › **Editor and logs** has the links **Open PenDevo log** (opens `logs\pendevo.log` in your editor) and **Show logs folder** (opens `logs` in Explorer).

| What | Where |
|---|---|
| PenDevo itself: every change of state of a service, every toast, and an error such as a crash of PenDevo (a line that starts with `panic:`) | `<data>\logs\pendevo.log` (the older one is `pendevo.1.log`) |
| A project's processes (PHP, the web server, each app process, installs) | `<data>\logs\projects\<project>` |
| A database instance | `<data>\logs\instances\<instance>` |
| The Web proxy | `<data>\logs\proxy` |
| Mailpit | `<data>\logs\mailpit` |
| A shared project (cloudflared) | `<data>\logs\share` |

**The easy way.** A project's **Logs** tab and **View log** buttons open the right file for you, and the **Log** button of a service or a database instance does the same (see [Logs tab](projects.md#logs) and [Service logs](components-services-settings.md#service-logs)). **Open file** and **Show in folder** in those views open the file itself. The `pendevo logs` command prints the last lines in a terminal (see [The pendevo command](command.md)).

**How big a log gets.** A log over **Max size of one log file (MB)** in **Settings** › **General** (20 at first) is moved to a file with `.1` in its name while it runs, and two old files are kept. **Clear** in a log view clears the view only; the file stays.

**Hints.** In the newest 300 lines of a project's log, PenDevo looks for four known problems, and the **Hint** box says what to do:

| What the log shows | The hint says |
|---|---|
| An install failed and the log has `node-gyp` | "A package builds a native module with node-gyp, which needs Python and the Visual Studio Build Tools (Desktop development with C++). Install them, then run Reinstall dependencies." |
| The app tried `::1:{port}` or `[::1]:{port}` of a MySQL instance | "The app tried ::1:{port}. MySQL listens on 127.0.0.1 only. Set DB_HOST to 127.0.0.1 in the project's .env (Databases › Copy › .env lines gives the right lines)." |
| A name of your suffix or `.localhost` that did not resolve (`ENOTFOUND`, `getaddrinfo`, `Could not resolve host`) | "This process can't resolve {host}. Use http://127.0.0.1:{port} for calls between projects (··· → Copy internal URL)." See [Calls between projects](projects.md#calls-between-projects). |
| A lost MySQL connection within 5 minutes after the PC woke up | The hint in [After the PC sleeps](#after-the-pc-sleeps). |

<a id="copy-diagnostics"></a>
### Copy diagnostics

**Copy diagnostics** (the third link under **Editor and logs**) puts a report on the clipboard and says "Diagnostics copied to the clipboard. Passwords, environment values and database names are left out." Paste it into a bug report. It holds:

- the PenDevo version (and whether it is a release build), the Windows version and the display scaling;
- the folders (root, data, projects), marked "(fallback: the root folder is not writable)" when the data folder is not next to `pendevo.exe`, and each folder warning as a line "Warning: …";
- the installed components with their versions and folder names;
- each project with its runtime, status, folder, processes, ports and PIDs, and its error;
- each database instance with its engine, version, port and state, the Web proxy and Mailpit, and the proxy routes;
- **Recent errors**: the error toasts of this session and the last 50 error lines of `pendevo.log`.

It never holds passwords, the values of environment variables or the names of your databases.

**The copy icon on a toast.** A toast that is a warning or an error has a small copy icon. Its tooltip says "Copy the message, its log and diagnostics for a bug report". It copies the message, when it happened, the last lines of the log that belongs to it and the full diagnostics report.
