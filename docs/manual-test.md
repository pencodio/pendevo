# Manual test of the MVP (plan step 7.8f)

The manual run of every item in "MVP features" of the spec, on a real Windows machine.
Tick an item when it behaves as written; for a failure, note the item number and what
happened, and attach **Settings → Copy diagnostics** when it helps.

## Setup

1. Build: `cargo build --release --locked -p pendevo` (Claude can do this).
2. Make an empty folder with a short path, such as `D:\PenDevoTest\`, and copy
   `target\release\pendevo.exe` into it. Everything PenDevo creates stays in that folder;
   delete the folder to start over.
3. Port 80 must be free: stop Laragon, IIS or anything else on 80 first.
4. Run `pendevo.exe` by double-click (not from a terminal that sets `PENDEVO_HOME`).

Not tested here, because they are built later: re-attach after a crash and Clean up orphans
(milestone 8), custom domain suffix (milestone 10). Known gaps found before the run are
listed at the end.

## A. First run and Components

- [ ] A1. First start creates `data\` and `www\` next to the exe; the Projects screen shows the
      empty state with **Install the basics** (Nginx ticked and locked, PHP, Node.js, MySQL).
- [ ] A2. **+ New project** is disabled until the Web proxy (Nginx) is installed.
- [ ] A3. **Install N components**: one download at a time, a progress bar per row, Cancel works;
      a failed row shows Retry and the others go on.
- [ ] A4. After the install the box never comes back; MySQL has one instance on :3307.
- [ ] A5. Components: install and remove a second PHP version, Apache, Redis, Mailpit, Bun.
      Version lists of PHP, Node, Redis, Mailpit, Bun, Composer, MariaDB, Adminer,
      cloudflared and Meilisearch refresh from the internet.
- [ ] A6. Removing a version that a project uses is refused with the project's name.
- [ ] A7. Pull the network cable (or turn Wi-Fi off) during a download: a clear error, Retry works
      afterwards.

## B. Projects: create

- [ ] B1. Blank PHP project (Nginx): created with a one-line `index.php`, starts, opens at
      `http://<name>.localhost`.
- [ ] B2. Blank PHP project with Apache: same as B1.
- [ ] B3. WordPress: downloads, starts; install it through the domain with a database made in
      Databases (C2).
- [ ] B4. Joomla: same as B3.
- [ ] B5. Laravel (Composer): `composer install`, `npm install`, `npm run dev` all run; the site opens.
- [ ] B6. Next.js, Nuxt, Vite (React) and Vite (Vue): created, installed, Running, open through the
      domain; editing a file hot-reloads through the domain.
- [ ] B7. Blank Node project with "Open a terminal after creating": the row is **Not set up**
      (dashed), a terminal opens in the folder with the project's Node on PATH.
- [ ] B8. In that terminal run `npm create vite@latest .` (or `npm init -y` and add a `dev` script):
      the suggestion bar appears with the framework and a command; **Use this** saves it.
- [ ] B9. Existing folder (PHP and Node): detected from `composer.json` / `package.json` and the
      lockfiles; a folder with `.nvmrc` suggests that Node version.
- [ ] B10. A missing runtime version shows "(download)" in New project and Create downloads it
      with progress in the footer.
- [ ] B11. Two projects never get the same port.

## C. Databases and services

- [ ] C1. MySQL instance: Start, Stop, Restart; Log opens the Service log dialog.
- [ ] C2. Create database with a new user; Copy ▾ › URL and Copy ▾ › .env lines give working values.
- [ ] C3. Users: Edit access (untick a database revokes it), Reset password, Delete.
- [ ] C4. Root password: set, change; "forgot root" resets it to empty.
- [ ] C5. Backup, then Drop (name must be typed; a backup is made first).
- [ ] C6. Import a `.sql`, a `.sql.gz` and a `.zip`; restore a PenDevo backup; Cancel mid-way.
- [ ] C7. Add a second MySQL instance (8.0 on :3308) and a Redis instance; both run side by side.
- [ ] C8. Adminer opens at `adminer.localhost` pointed at the instance; HeidiSQL button (installed
      or "Install HeidiSQL").
- [ ] C9. Mailpit: Start; PHP `mail()` from a project arrives; the message count in Services
      goes up.
- [ ] C10. "Start when PenDevo opens" on an instance and on Mailpit works after a restart of PenDevo.

## D. Project list, page and settings

- [ ] D1. Status tabs with live counts; Starting/Stopping count as Running.
- [ ] D2. Filter popup (Runtime, PHP version, Web server, Template): chips under the toolbar,
      × removes one, Clear all, "N of M shown", "+N more" when chips need a third line.
- [ ] D3. Search by name and domain; Sort by Name, Status, Last started; all three are restored
      after closing and opening PenDevo.
- [ ] D4. Rows open by themselves when Crashed, Starting, Not set up, Running in terminal or warned;
      the open state is remembered for the session.
- [ ] D5. ··· menu: Open folder, Open in editor, Open terminal here, Copy URL, Copy internal URL,
      Open by port, View logs, On start commands…, Project settings…, Reassign ports, Delete.
- [ ] D6. Project page: opens from the name (Logs tab when crashed or starting), double-click on a
      row, and Project settings…; Back and Esc return to the list.
- [ ] D7. Change domain and add an alias: both open; a duplicate domain is refused.
- [ ] D8. Change the PHP version and the web server (Apache ↔ Nginx) of a running project.
- [ ] D9. Change the Node version 22 → 24: "dependencies need reinstall", the next start runs
      `npm ci` ("Step 1 of 2"); a mismatch with `.nvmrc` / `engines.node` warns before saving.
- [ ] D10. Environment variables tab: a variable reaches PHP (`getenv`) and Node (`process.env`).
- [ ] D11. PHP overrides (memory limit, upload size): visible in `phpinfo()`.
- [ ] D12. Xdebug on: downloads if needed, `phpinfo()` shows it; off removes it. Only php-cgi
      (and PHP workers) restart: the web server keeps its PID (Task Manager, Details).
- [ ] D13. Reassign ports when a port is taken by another program.
- [ ] D14. Delete a running project: stopped first; settings, config, route and logs removed; code
      folder and databases kept.
- [ ] D15. Reinstall dependencies (Node): stops, installs with live output, starts again.
- [ ] D16. Copy activate command, paste it in a normal PowerShell: `node -v` and `php -v` show the
      project's versions.

## E. Running, logs and terminals

- [ ] E1. Start and Stop a whole project; Restart one process chip.
- [ ] E2. Kill `php-cgi.exe` in Task Manager: it restarts by itself, at most 3 times a minute, then
      Crashed with the reason and the last log lines.
- [ ] E3. Kill a Node dev server: Crashed, no automatic restart.
- [ ] E4. Logs tab: live lines, ANSI colours, Follow, Clear view, All merges sources with prefixes;
      Open file ▾ lists rotated files; Show in folder.
- [ ] E5. A chatty process (a loop printing fast) keeps the UI smooth and shows "high log rate".
- [ ] E6. Hints: a failing `node-gyp` install, a `::1:3307` MySQL error and an unresolved
      `.localhost` name each show their hint box.
- [ ] E7. Start the dev server yourself in Open terminal here: the row shows **Running in
      terminal**; Stop… asks first and leaves the terminal open; Start offers "Stop it and
      start here" / "Keep it".
- [ ] E8. Run Vite on 5173 in that terminal: amber "wrong port" warning with Fix start command.
- [ ] E9. Behaviour → Run in a terminal window: the app opens in its own console window titled
      "PenDevo · <project> · <process>"; Bring window to front; closing the window → Stopped.
- [ ] E10. Server-side call between projects: a Next.js server component fetching
      `http://<other>.localhost` works (DNS preload), and so does PHP curl.

## F. Web proxy

- [ ] F1. `http://localhost` shows the project list page; a stopped project shows the
      "This project is not running" page.
- [ ] F2. Uploading a large file (over 100 MB) through the domain gets no 413.
- [ ] F3. Creating, renaming or deleting a project while the proxy runs reloads it without a stop
      ("Web proxy reloaded").
- [ ] F4. Start something on port 80 first (for example `python -m http.server 80`): the proxy
      shows the owner; change the proxy port in Settings, domains then include the port.
- [ ] F5. Kill the proxy's `nginx.exe`: it restarts by itself.

## G. Settings and app

- [ ] G1. Theme, terminal choice, editor, defaults for new projects, port ranges, log size: saved
      and used.
- [ ] G2. Copy diagnostics: plain text with versions, folders, services, routes and errors; no
      passwords or database names.
- [ ] G3. Check for updates: one request, shows the result.
- [ ] G4. Change the data folder: everything stops, is copied, starts again; the old folder stays.
- [ ] G5. Exe in a OneDrive folder or a path with spaces: a warning, nothing blocked.
- [ ] G6. Shortcuts: Ctrl+N, Ctrl+F, Ctrl+L, Ctrl+S, Esc.
- [ ] G7. Toasts: success and info fade, errors stay; a new error while the window is in the
      background flashes the taskbar button. Kill `mysqld.exe` (or a Node dev server) in Task
      Manager: one error toast with **View log** (opens that log) and **Restart** (restarts it).
- [ ] G8. Starting `pendevo.exe` again (also while minimised) brings the first window to front.
      A copy in another folder shows a message naming the running folder; OK shows it, and
      the copy starts nothing.
- [ ] G9. "Restart projects that were running when the app closed" works.

## H. Close, crash and sleep

- [ ] H1. Close the window with projects and MySQL running: "Stopping services" card, MySQL stops
      cleanly (no crash recovery in its log on the next start), the window then closes.
- [ ] H2. End `pendevo.exe` in Task Manager: every service it started is gone (Job Objects).
- [ ] H3. Sleep test: one project Starting, one Running and MySQL running; sleep the machine for
      10 minutes; after wake nothing is Crashed and the Starting one finishes or keeps waiting.
- [ ] H4. `data\logs\pendevo.log` has the state changes, toasts and power events.
- [ ] H5. Services left from a previous session (hard to cause by hand, since the jobs end
      them; the real test `services_left_by_a_previous_session_are_re_attached` covers it):
      the next launch shows **Services still running** and starts nothing until a choice;
      **Re-attach** shows them Running with the same PIDs, **Stop** ends them (MySQL cleanly).
- [ ] H6. Start a `php-cgi.exe` or `nginx.exe` from `data\bin` by hand on a project's port,
      then Start the project: the error says "left over from a previous PenDevo session" with
      **Stop**; Stop ends it and the next Start works.
- [ ] H7. Settings → **Clean up orphans**: with such a process running it is listed (a dev server
      in a PenDevo terminal is not); **Stop all** ends it and the list empties.
- [ ] H8. Sign out of Windows (or restart) with MySQL running: Windows shows "PenDevo is stopping
      its services" for a moment; on the next start MySQL's log shows no crash recovery.

## Known gaps before the run

None known.
