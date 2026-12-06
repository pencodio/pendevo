# Maintainability review (step 35.1)

Survey of the Rust workspace on 2026-12-05: 262 files, about 165,000 lines (`crates/core`,
`crates/app`, `crates/cli`, `crates/fakesvc`). No code was changed. Tools used:
`cargo clippy` run once with extra lints (`too_many_lines`, `cognitive_complexity`,
`missing_docs_in_private_items`; nothing committed), `rg --no-ignore`, and a small duplicate
finder (blocks of 10 or more identical code lines, and functions with the same name and body).

## What this means for the app (plain summary)

- Nothing here is a bug. The app works the same before and after every proposed change; the work
  only makes the code easier to read, review (including the security review in milestone 34) and
  change later.
- **10 files hold several jobs each** and are worth splitting into folders of smaller files, each
  with one job. Nine more files are long but each does one thing, or is mostly tests; they stay.
- **93 functions are longer than 100 lines** (40 more are tests). Two stand out: the CLI help
  text (666 lines) and the planning of `pendevo create` (586 lines, also the hardest to follow).
- **About 25 pieces of code are copied** between files: the same size formatting, clock reading,
  name checks, MySQL/PostgreSQL/MongoDB helper functions, and some dialog and card code. Each copy
  is a place where a later fix could be made in one copy and forgotten in the other.
- **Rules from CLAUDE.md hold almost everywhere**: every UI file names its design screens, Windows
  API calls stay in `crates/core`, names are clear. 72 small functions have no docblock.

## 1. Files over about 1,500 lines

"Code" is the size without the file's own unit tests. Unit tests move with the code they test.
Each split keeps the old path working (`pub use` in the new `mod.rs`), so callers do not change.

### Split (the 10 files on the roadmap)

**`core/src/engine/databases.rs`: 4,190 (code 2,828, tests 1,362).** Jobs: the queue of admin jobs
(users, databases), backups, drop, and the whole import pipeline. Split into `engine/databases/`:
| New file | What goes there | Size |
|---|---|---|
| `mod.rs` | job types, `run_admin_job` queue, `on_admin_done`, read lists, `run_sql`, `run_statements`, `list_databases`, `apply_change` | ~650 |
| `users.rs` | `create_database`, `new_user`, `create_user`, `change_access`, `reset_password`, `delete_user`, `set_root_password`, `explain_admin_error` | ~420 |
| `backups.rs` | `backup_database`, `start_backup`, refresh/read/delete backups, `BackupTask`, `make_backup`, `dump_backup`, `ensure_database_tools`, `end_backup` | ~620 |
| `drop.rs` | `drop_database`, `DropPlan`, `StepwiseDelete`, process list checks, `drop_statement`, `explain_drop_error` | ~300 |
| `import.rs` | `import_database`, `check_import`, `ImportSteps` and its `ImportJob`, `run_import`, `roll_back`, `import_outcome`, MongoDB/PostgreSQL import | ~1,000 |

**Done (35.2):** split as proposed. With their tests: `mod.rs` 823, `users.rs` 699,
`backups.rs` 1,020, `drop.rs` 328, `import.rs` 1,411, and `test_support.rs` (39) for the test
fixtures the files share. The end-of-backup drop tests sit with `end_backup` in `backups.rs`.

**`core/src/platform/windows.rs`: 4,026 (code 3,597).** Every Windows API wrapper in one file:
processes, registry, network, certificates, tray icon. Split into `platform/windows/`:
| New file | What goes there | Size |
|---|---|---|
| `mod.rs` | `OwnedHandle`, `to_wide_null`, `size_of_u32`, the `pub use` list | ~150 |
| `spawn.rs` | `Job`, `SpawnRequest`, `ChildProcess`, `spawn*`, `run_in_console`, Ctrl+C, `start_on_its_own`, `AttributeList`, `build_command_line`, `quote_argument`, `build_environment_block` | ~1,150 |
| `processes.rs` | `process_is_running`, `process_identity`, `is_in_a_job`, `open_process`, `process_list`, `process_image_path`, `handle_count`, `terminate_process` | ~330 |
| `files.rs` | junctions, `shell_open`, `free_disk_bytes`, SHA-1, DPAPI `protect_secret` / `unprotect_secret` | ~350 |
| `network.rs` | listening ports and listeners | ~170 |
| `registry.rs` | PATH and environment, uninstall entries, Windows version, `run_elevated` | ~530 |
| `desktop.rs` | named mutex, message box, bring to front, flash, power and session-end watchers, local time, crash dialog | ~420 |
| `cert_store.rs` | trusted root add/remove/check | ~150 |
| `tray_icon.rs` | the `tray_icon` module as it is | ~580 |

**Done (35.3):** split as proposed, with each file's unit tests: `mod.rs` 134, `spawn.rs` 1,105,
`processes.rs` 351, `files.rs` 386, `network.rs` 224, `registry.rs` 584, `desktop.rs` 377,
`cert_store.rs` 164, `tray_icon.rs` 575, and `pipes.rs` 282 for the command pipe
(`current_user_sid`, `listen_pipe`, `open_pipe`), which the table above left out.
`platform::windows::*` paths are unchanged (`pub use` in `mod.rs`); the forbidden API test now
allows DPAPI decryption only in `platform/windows/files.rs`.

**`app/src/dev/fixtures.rs`: 3,963 (no tests).** The design sample data for every screen. Split
into `dev/fixtures/`: `mod.rs` (`snapshot`, `screen_size`, `loading`, clock, ~450),
`builders.rs` (`project`, `php`, `js`, `view`, `process`, `instance`, `database`, `log_file`, ~450),
`projects.rs` (`projects`, project page, logs, http wait, first run, blank states, ~900),
`databases.rs` (`databases`, `add_*` instances, backups, linked instances, ~800), `components.rs`
(builds, releases, version check, install, ~600), `settings.rs` (updates, suffix, sharing,
terminal path page, ~450), `ui_state.rs` (`set_up`, `set_up_databases`, `set_up_project_page`,
~570).

**`cli/src/output.rs`: 3,012 (code 2,308).** Two jobs: formatting answers (lines 1–1,149) and the
help text (1,150–2,308). Split: `output.rs` (~1,150) and a new `help.rs` (`HELP`, `TOPICS`,
`help_topic`, `command_help`, `control_help`, the help constants, ~1,160). The help text stays
byte for byte the same (`help_json.rs` reads it).

**Done (35.4):** `output.rs` 1,667 with its tests, and the help in a `help/` folder instead of
one `help.rs`: `mod.rs` 421 (`HELP`, `TOPICS`, `help_topic`, `AI_HELP`, `command_help` and the
help tests), `projects.rs` 389, `exec.rs` 68, `db.rs` 257, `components.rs` 161 (with `ext`),
`app.rs` 101 (version, update, help, ai). The output of `help`, `help <command>`, `help ai`,
`help --json`, `help <command> --json` and the usage errors was compared before and after each
CLI commit: byte for byte the same.

**`core/src/command_pipe/projects.rs`: 2,852 (code 2,795).** Jobs: version picking, service
planning, the create plan, running a create, config, save/delete. Split into
`command_pipe/projects/`: `mod.rs` (constants, `refused`/`failed`, word helpers,
`save_project`, `delete_project`, ~330), `versions.rs` (`pick_*`, `create_versions`,
`config_versions`, `check_node_minimum`, `create_choices`, ~430), `plan.rs` (`plan_services`,
`plan_extensions`, `plan_create`, ~1,050), `create.rs` (`create_project`, `wait_running`,
`prepare_instance`, `finish_create`, `without_dry_run`, `install_release`, ~730), `config.rs`
(`project_config`, `config_of`, `Wanted`, ~300).

**Done (35.2):** `mod.rs` 374, `versions.rs` 365, `plan.rs` 553 (`plan_services` in named
steps), `plan_create.rs` 1,027 (`plan_create` in named steps, in its own commit so it can be
reverted alone), `create.rs` 727, `config.rs` 313.

**`cli/src/args.rs`: 2,822 (code 1,897).** One parser per command group. Split into `args/`:
`mod.rs` (constants, `Command` enums, `Invocation`, `UsageError`, `parse`, `control`, ~600),
`db.rs` (`parse_db`, `DbOptions`, ~360), `components.rs` (`parse_components`, `parse_ext`,
`group_options`, ~280), `project.rs` (`parse_project_command`, ~300), `exec.rs` (~145),
`share.rs` (~130), `update.rs` (~90).

**Done (35.4):** split as proposed, with each parser's tests: `mod.rs` 781, `db.rs` 646,
`components.rs` 375, `project.rs` 464, `exec.rs` 326, `share.rs` 208, `update.rs` 137, and
`test_support.rs` (22) for the `read` and `strings` test helpers.

**`core/src/catalog/refresh.rs`: 2,739 (code 1,784).** A refresh driver plus one parser per
download source. Split into `catalog/refresh/`: `mod.rs` (driver, `TextSource`, `SourceError`,
`RefreshReport`, shared helpers such as `date_from_unix`, ~520), `php.rs` (~110), `node.rs`
(~150), `composer.rs` (~130), `bun.rs` (~125), `mariadb.rs` (~190), `mongodb.rs` (server and
Database Tools, ~240), `github.rs` (`parse_github_releases`, Git, Meilisearch, ~350).

**Done (35.3):** `mod.rs` 643 (driver, shared helpers and the driver tests), `php.rs` 159,
`node.rs` 315, `composer.rs` 154, `bun.rs` 212, `mariadb.rs` 333, `mongodb.rs` 405,
`github.rs` 639; sizes include each source's tests and sample lists. `catalog::refresh::*`
paths are unchanged.

**`core/src/api.rs`: 2,330 (code 2,246).** Only types: the Snapshot and every view, and the
`Command` list. Split by area into `api/`: `mod.rs` (`Snapshot`, `CoreHandle`, `LoadGate`,
start progress, ~420), `system.rs` (update, terminal path, DNS, HTTPS, folders views, ~250),
`projects.rs` (`ProjectView`, `ProcessView`, `HttpCheck`, sharing, logs, ~380),
`databases.rs` (`InstanceView`, `ConnectionDetails`, `DatabaseInfo`, `BackupInfo`, ~300),
`components.rs` (`Components`, `InstalledComponent`, `VersionCheck`, missing builds, ~390),
`tasks.rs` (`Task`, `TaskKind`, `Notice`, closing, ~180), `commands.rs` (`Command` and its
request types, ~430).

**Done (35.2):** `mod.rs` 370, `system.rs` 296 (also the Web proxy and Mailpit view),
`projects.rs` 375, `databases.rs` 291, `components.rs` 459, `tasks.rs` 183, `commands.rs` 423;
`crate::api::*` paths are unchanged (`pub use` in `mod.rs`).

**`app/src/ui/pages/settings.rs`: 2,318 (code 2,137).** Form logic and four tabs. Split into
`pages/settings/`: `mod.rs` (`SettingsTab`, `show`, `tab_row`, ~410), `form.rs` (`Form`,
checks, `SettingsState`, ~420 + tests), `layout.rs` (`group`, `setting_row`, `field_row`,
`BuildChoices`, `build_row`, ~280), `general.rs` (general tab, links, updates, release box, ~410),
`new_projects.rs` (~140), `web.rs` (web and domains, local HTTPS, DNS rule, ~230),
`network.rs` (ports, ranges, sharing, ~260).

**`app/src/ui/dialogs/new_project.rs`: 2,118 (code 1,857).** Split into `dialogs/new_project/`:
`mod.rs` (`show`, `Actions`, creation state, footer, `body`, ~380), `form.rs` (`Form` and
`request`, name/domain helpers, ~420 + tests), `fields.rs` (template grid, fields, Start with row,
`domain_field`, `field_row`, ~380), `runtime.rs` (runtime rows, version selects, defaults,
`next_port`, ~425), `notes.rs` (on start line, `summary`, `template_note`, ~255).

### Also worth splitting (not on the roadmap list)

- **`cli/src/lib.rs`: 1,644 (no tests).** Holds the dispatcher plus the db, components, logs,
  update and app-launch code. Proposed: `lib.rs` (`run`, `report`, `execute`, exit codes, ~550),
  `run_db.rs` (~255), `run_components.rs` (~185), `logs.rs` (logs and exec, ~180), `launch.rs`
  (pipe, `ask`, `ensure_app`, failures, ~290), `update.rs` (~185). Fits step 35.4.
  **Done (35.4):** `lib.rs` 319, `run_db.rs` 313, `run_components.rs` 243 (with `ext`),
  `logs.rs` 230, `launch.rs` 280, `update.rs` 229 (with `version`), and `run_projects.rs` 363
  for the bodies of the project commands that `execute` held.
- **`app/src/ui/pages/databases/tables.rs`: 1,626.** Databases, users, backups, Redis and
  connection cards. Proposed: move `backups_card`/`backup_row` and helpers to `backups.rs` (~450)
  and `connection_box` to `connection.rs` (which exists, ~200 added). This also lets the copies in
  `search.rs` share one backups card (section 3). Fits step 35.5.

### Long but kept as they are

- `app/src/snapshots.rs` (1,896): only snapshot tests, one per screen; reads fine.
- `app/src/ui/pages/components.rs` (1,845, code 1,763): one screen; its parts already have clear
  names. Optional later: table rows to `components/rows.rs`.
- `core/src/engine/mod.rs` (1,793, code 1,626): the engine loop and its `Core` state; one job.
- `core/src/engine/components.rs`, `engine/instances.rs`, `catalog/install.rs`,
  `command_pipe/databases.rs`, `templates/mod.rs`, `runtime/project.rs`: 1,500–1,870 lines but
  under 1,450 without their tests, and one job each.
- Real test files (`real_services.rs` 1,905, `real_cli.rs` 1,904, `real_mongodb.rs` 1,848,
  `real_meilisearch.rs` 1,642): one area each; only their repeated parts are merged (step 35.6).

## 2. Functions over 100 lines

Counts are clippy's (lines of code, without blank and comment lines). 93 in the app code, 40 in
tests (left as they are). The longest, with an idea for each:

| Lines | Function | Idea |
|---|---|---|
| 666 | `cli/src/output.rs:1517 command_help` | One constant per topic in `help.rs`; `command_help` becomes a lookup table. **Done (35.4)**: one function per area in `help/`, `command_help` asks each in turn |
| 586 | `core/src/command_pipe/projects.rs:1016 plan_create` | Split along its own comments: folder and name, what the folder holds, repo needs, runtime, builds, domain/port/Start with, on start and web root (cognitive complexity 55, the highest). **Done (35.2)** |
| 333 | `cli/src/args.rs:746 parse_db` | One function per db sub-command, shared option reader. **Done (35.4)**: `read_list` … `read_export`, `DbLine`, `check_options` |
| 294 | `cli/src/args.rs:1597 parse_project_command` | Table of options (name, takes value, field), one loop |
| 286 | `app/src/dev/fixtures.rs:57 snapshot` | Base snapshot builder + table of screen → fixture function |
| 273 | `core/src/command_pipe/server.rs:290 answer_with_progress` | One function per request group (projects, db, components, update) |
| 269 | `app/src/ui/pages/project/runtime.rs:522 js_runtime` | Named rows: engine, version, port, Start with, commands |
| 267 | `cli/src/lib.rs:273 execute` | Dispatcher only; each command body to its own `run_*`. **Done (35.4)** |
| 250 | `app/src/ui/pages/project/runtime.rs:219 php_runtime` | Named rows, as `js_runtime` |
| 243 | `app/src/dev/fixtures.rs:3198 set_up` | Table of screen → UI state set-up, grouped by page |
| 230 | `app/src/ui/pages/projects/row.rs:43 show` | Split into cells: name, status, runtime, domain, actions |
| 225 | `core/src/command_pipe/projects.rs:654 plan_services` | One step per service kind. **Done (35.2)**: `--start-with`, repo instances, new instance, template, Mailpit |
| 225 | `app/src/dev/fixtures.rs:1434 set_up_databases` | Per-screen set-up functions |
| 223 | `core/src/engine/mod.rs:983 handle` | Group the command match: projects, databases, components, settings |
| 212 | `core/src/command_pipe/projects.rs:2408 project_config` | Read wanted changes, check them, apply them |
| 209 | `core/src/setting_changes.rs:426 settings_changes` | Table of (setting, label, getter) |
| 206 | `app/src/ui/dialogs/import_database.rs:505 body` | Source, target, options, warnings as named parts |
| 206 | `app/src/ui/pages/projects/row.rs:580 show_details` | One function per detail block |
| 202 | `cli/src/args.rs:342 parse` | Global options reader + dispatcher |
| 201 | `core/src/setting_changes.rs:149 project_changes` | Table-driven, as `settings_changes` |
| 198 | `app/src/ui/pages/databases/mod.rs:656 instance_detail` | Header, cards, footer parts |
| 191 | `core/src/engine/projects.rs:1024 project_view` | Build processes, status, warnings, links in named steps |
| 186 | `app/src/ui/dialogs/import_database.rs:289 show` | State handling apart from drawing |
| 182 | `core/src/engine/mod.rs:734 load_reporting` | One function per load stage (`StartStage`) |
| 176 | `app/src/ui/dialogs/add_instance.rs:219 body` | Engine, version, port, options parts |
| 171 | `core/src/command_pipe/databases.rs:656 database_task` | One function per task kind |
| 171 | `cli/src/lib.rs:736 run_db` | One function per db sub-command. **Done (35.4)**: `db_request` builds the requests, with `create_target` and `backups_request` for the two longer ones |
| 170 | `app/src/ui/pages/databases/tables.rs:763 backup_row` | Cells and actions as named parts |
| 165 | `app/src/dev/fixtures.rs:2942 terminal_path_page` | Per-screen variants |
| 163 | `app/src/ui/dialogs/share_project.rs:170 body` | Per share state |
| 163 | `app/src/ui/pages/project/behaviour.rs:22 show` | One function per group of switches |
| 158 | `app/src/ui/pages/settings.rs:539 show` | Save bar and tab body apart |
| 158 | `app/src/dev/fixtures.rs:889 databases` / `:3687 projects` | Builders per instance / project |
| 157 | `core/src/tray.rs:94 menu` | One function per menu section |
| 157 | `app/src/ui/pages/projects/filter.rs:483 chip_row` | Chip layout apart from chip drawing |
| 155 | `app/src/ui/pages/project/runtime.rs:895 connection_block` | Per engine |
| 154 | `app/src/ui/pages/databases/tables.rs:188 database_row` | Cells as named parts |

Between 100 and 150 lines (idea for all: split into named steps or parts; UI functions into
header / rows / footer):
- `app/src/dev/fixtures.rs`: components :1775 (140)
- `app/src/ui/closing.rs`: show :83 (142)
- `app/src/ui/dialogs/db_form.rs`: checklist :179 (118)
- `app/src/ui/dialogs/edit_access.rs`: show :39 (116)
- `app/src/ui/dialogs/install_component.rs`: show :306 (137), notes :942 (126)
- `app/src/ui/dialogs/new_project.rs`: template_note :1644 (136), show :444 (126), runtime_rows :1069 (121)
- `app/src/ui/dialogs/on_start.rs`: body :405 (106)
- `app/src/ui/dialogs/remove_instance.rs`: body :105 (104)
- `app/src/ui/pages/components.rs`: used_by_cell :1434 (122)
- `app/src/ui/pages/databases/mod.rs`: instance_list :198 (130)
- `app/src/ui/pages/databases/search.rs`: backups_card :401 (141), dump_row :564 (127), connection_box :204 (110)
- `app/src/ui/pages/databases/tables.rs`: connection_box :1296 (143), backups_card :624 (105)
- `app/src/ui/pages/project/mod.rs`: changes :187 (137), show :425 (124)
- `app/src/ui/pages/project/other.rs`: general :35 (116)
- `app/src/ui/pages/project/php.rs`: extensions_card :262 (128)
- `app/src/ui/pages/projects/first_run.rs`: box_contents :239 (107)
- `app/src/ui/pages/services.rs`: build_line :379 (114)
- `app/src/ui/pages/settings.rs`: sharing :2001 (133), dns_rule :1867 (111), general_tab :1097 (109)
- `app/src/ui/pen.rs`: ui :196 (137), segmented :731 (113)
- `app/src/ui/widgets/log_view.rs`: show :138 (121)
- `app/src/ui/widgets/multi_select.rs`: show :118 (107)
- `cli/src/args.rs`: parse_exec :578 (137), parse_share :1469 (118)
- `cli/src/help_json.rs`: read_help :334 (104)
- `cli/src/lib.rs`: update :1381 (102)
- `cli/src/output.rs`: created :850 (123), components :619 (109), describe :167 (101)
- `core/src/builds/detect.rs`: detect_with :254 (103)
- `core/src/builds/scan.rs`: scan_reporting :219 (143)
- `core/src/catalog/refresh.rs`: parse_github_releases :917 (105)
- `core/src/command_pipe/components.rs`: php_extensions :708 (107)
- `core/src/command_pipe/control.rs`: control_one :443 (110)
- `core/src/command_pipe/databases.rs`: create_database :352 (129)
- `core/src/command_pipe/projects.rs`: finish_create :2055 (134), create_project :1668 (132)
- `core/src/command_pipe/share.rs`: share_project :280 (108)
- `core/src/command_pipe/update.rs`: install_update :198 (109)
- `core/src/diagnostics.rs`: report :33 (101)
- `core/src/engine/instances.rs`: set_instance_config :944 (110)
- `core/src/engine/mod.rs`: on_event :1215 (105)
- `core/src/engine/tools.rs`: open_adminer :134 (110)
- `core/src/platform/windows.rs`: run_in_console :587 (105)
- `core/src/runtime/exec.rs`: prepare_outside :494 (140)
- `core/src/templates/repo.rs`: read_services :686 (129)

## 3. Repeated code

Identical copies (same body). In 35.2 the runtime helpers went to a new
`core/src/runtime/database_helpers.rs`, since `runtime/shared.rs` holds Redis and Mailpit, and
`now_ms` to a new `core/src/clock.rs`:
| What | Copies | One place |
|---|---|---|
| **Done (35.4):** `size_text` (bytes as "12.3 MB") | `cli/src/output.rs:277`, `core/src/databases/safety.rs:399` | core (`databases::safety` or a small `core::format`), CLI calls it |
| **Done (35.2):** `now_ms` (clock in ms) | `core/src/engine/mod.rs:530`, `command_pipe/server.rs:571`, `logs/tail.rs:269` | one `pub fn` in core (for example `core::clock`) |
| **Done (35.2):** `to_hex` | `core/src/databases/secret.rs:72`, `catalog/verify.rs:47` | `catalog/verify.rs`, used by both |
| **Done (35.2):** `refused`, `failed`, `newest_notice` | `core/src/command_pipe/share.rs`, `projects.rs`, `databases.rs` (`failed` also `components.rs`) | `command_pipe/mod.rs` |
| **Done (35.2):** `runtime_word` | `command_pipe/projects.rs:503`, `command_pipe/answers.rs:92` | `answers.rs` |
| **Done (35.2):** `server_component` (now `WebServerKind::component`) | `app/src/ui/format.rs:51`, `app/src/ui/dialogs/duplicate_project.rs:238`, `core/src/command_pipe/projects.rs:95`, `core/src/setting_changes.rs:133` | a method on `WebServerKind` in core |
| **Done (35.2):** `engine_component` (now `JsEngine::component`) | `app/src/ui/pages/project/runtime.rs:493`, `core/src/command_pipe/projects.rs:105` | a method on `JsEngine` in core |
| **Done (35.2):** `check_simple_name` (+ same error texts), `string_literal` | `core/src/databases/admin.rs:65`, `postgres.rs:47`, `mongodb.rs:117` | `databases/admin.rs` (or a new `databases/names.rs`) |
| **Done (35.2):** `program_environment` / `check_environment` | `core/src/builds/detect.rs:478`, `core/src/catalog/install.rs:1229` | keep `builds::detect::program_environment`; install calls it |
| **Done (35.2):** `is_empty_folder` | `core/src/runtime/mysql.rs:912`, `postgres.rs:732`, `mongodb.rs:381`, `meilisearch.rs:460` | `runtime/shared.rs` |
| **Done (35.2)** except `service` (a method of each engine's own server type): `write`, `protect`, `import_log`, `service` | `core/src/runtime/mysql.rs`, `postgres.rs`, `mongodb.rs` | `runtime/shared.rs` |
| **Done (35.2):** `log_tail_since` (MongoDB's own differs and stays), `parse_database_sizes` | `core/src/runtime/mysql.rs:788, 506`, `postgres.rs:686, 464` | `runtime/shared.rs` |
| `running_backup` | `app/src/ui/pages/databases/tables.rs:982`, `app/src/ui/dialogs/import_database.rs:244` | one in `pages/databases`, used by the dialog |

Near-duplicate blocks (same shape, small differences):
- **Database runtimes** `core/src/runtime/mysql.rs`, `postgres.rs`, `mongodb.rs`, `meilisearch.rs`:
  `start`/`start_reporting`, `is_running`, `status`, the `ServiceSpec` fields, the dump
  command (`dump_database` mysql:533 / postgres:490) and the file import loop (mysql:725 /
  postgres:618). One shared helper set in `runtime/shared.rs`; each engine keeps only what differs.
- **Done (35.3):** **Elevated cmd.exe run**: `core/src/engine/terminal_path.rs:477` and `engine/dns_rule.rs:141`
  (same `run_elevated` call and outcome handling) → one helper next to `run_elevated`
  (now `nrpt::run_elevated_cmd`, beside `nrpt::cmd_parameters`, which both callers already used).
- **Done (35.3):** **Process start-up attributes**: `core/src/platform/windows.rs:481` and `:627` (job list and
  handle list) → one `AttributeList` helper (`AttributeList::with_job_and_handles`). Registry string
  read loop `:1960` / `:2037` → one helper (`registry::read_value`).
- **Done (35.3):** **Archive unpack loop**: `core/src/catalog/install.rs:615` / `:786` and `:691` / `:875` (zip and
  tar write the same way) → one `write_entry` helper; the zip loop also uses the tar loop's
  `inside_root` for the folder it unwraps.
- **Service override files**: `core/src/services/mongodb.rs:333` / `meilisearch.rs:134`, and
  `services/mongodb.rs:437` / `postgres.rs:203` → shared helpers in `services/mod.rs`.
- **Projects page**: `app/src/ui/pages/projects/loading.rs:211–240` and `list.rs:273–302` (card and
  column header) → one `list_header` in `list.rs`.
- **Running projects list**: `app/src/ui/dialogs/update.rs:40` and `confirm_quit.rs:66` → one helper
  in `dialogs/mod.rs`.
- **Backups card**: delete confirmation `app/src/ui/pages/databases/tables.rs:878` /
  `search.rs:634`; `backups_card`, `connection_box`, `env_tip` exist in both files with small
  differences → one backups card and one connection box taking the engine's details.
- **Create user / Create database** buttons row: `app/src/ui/dialogs/create_user.rs:116` /
  `create_database.rs:131` → `db_form.rs`.
- **Busy spinner**: `app/src/ui/pen.rs:542` / `pages/databases/tables.rs:559` → use `pen`'s.
- **Engine projects**: `core/src/engine/projects.rs:849` / `:877` (find runner) → one lookup helper.
- **Done (35.4):** **CLI option loop**: `cli/src/args.rs:1480` / `:1617` → shared option reader (section 2)
  (`split_option`, `option_value`, `timeout_seconds` in `args/mod.rs`, used by db, components,
  project, share and update).
- **Days to date**: `app/src/ui/format.rs:253` and `core/src/catalog/refresh.rs:1768`
  (`date_from_unix`) use the same calendar formula → the app calls core's.
- **Same name, different job** (kept, but worth a clearer name): `same_folder` in four files with
  slightly different rules (`command_pipe/projects.rs:457`, `engine/folder_watch.rs:103`,
  `single_instance.rs:145`, `path_variable.rs:47`) → one `paths::same_folder`; `major_minor`
  (`node.rs:11`, `catalog/refresh.rs:1090`); `size_text` in `databases/config.rs:471` (writes
  "512M", a config value) → rename `config_size`.
- **Thin wrappers**: `app/src/ui/dialogs/new_project.rs` `name_from`, `free_name`, `full_domain`,
  `parse_aliases` only call `templates::choices`; call core directly. `app/src/ui/pages/project/other.rs:201
  full_domain` repeats part of `choices::full_domain` → use it.

## 4. Rule checks

- **Screen-id comment**: every file in `app/src/ui` starts with its screen ids or says "no design
  screen" / "every screen". Nothing to fix.
- **Windows API only in `crates/core`**: no `windows_sys`, `std::process::Command` or other
  Windows calls in `crates/app` or `crates/cli` code. The app calls four core helpers directly
  (`platform::windows::disable_crash_dialog`, `start_on_its_own` and
  `time_since_this_process_started` at start, `flash_window` in `ui/notifications.rs:382`); this
  is core code, so the rule holds. `fakesvc` tests use `std::process::Command` for `netsh`
  (tests only).
- **Functions without a docblock** (72, all small helpers; clippy also lists about 2,000 fields and
  enum variants without docs, which the rule does not ask for). **Done (35.2) for every `core`
  file below**; the four `app` files (`filter.rs`, `pen.rs`, `project_menu.rs`,
  `services_strip.rs`) are left for 35.5:
- `app/src/ui/pages/projects/filter.rs`: matches_status :108, matches_search :118, compare :147
- `app/src/ui/pen.rs`: height :53, font_size :63, padding :73, font :86
- `app/src/ui/widgets/project_menu.rs`: item_index :136, separator :269
- `app/src/ui/widgets/services_strip.rs`: shared_chip :138
- `core/src/builds/output.rs`: pattern :25
- `core/src/catalog/install.rs`: check_release :1250, already_installed :1261, tar_error :1269, unpack_error :1276, io_error :1283, create_dir :1291, remove_dir :1326
- `core/src/catalog/mod.rs`: default_archive :195
- `core/src/databases/admin.rs`: check_simple_name :65, account :124, targets_of :228
- `core/src/databases/backup.rs`: compress :286
- `core/src/databases/import.rs`: replacement :171, is_name_byte :192, find_ignoring_case :196
- `core/src/databases/postgres.rs`: check_simple_name :47
- `core/src/databases/secret.rs`: to_hex :72, from_hex :80
- `core/src/logs/clean.rs`: push_char :89, finish_line :113, screen_cleared :131
- `core/src/logs/tail.rs`: count_rate :95, store :249, now_ms :269
- `core/src/process/state.rs`: illegal :283, on_adopt :299, on_start :312, on_stop :322, on_restart :346, on_spawn_failed :361, on_ready :383, on_start_timed_out :399, on_exited :414, on_stop_finished :437, on_auto_restart :455
- `core/src/project.rs`: schema_one :397, default_proxy_timeout :401
- `core/src/runtime/meilisearch.rs`: is_empty_folder :460
- `core/src/runtime/mongodb.rs`: spec :326, is_empty_folder :381, admin_password :1289, protect :1306, write :1312
- `core/src/runtime/mysql.rs`: start_with :217, spec :364, mysql_bin :876, environment :880, admin_password :889, protect :906, is_empty_folder :912, write :919
- `core/src/runtime/oneshot.rs`: spawn_error :100, new_job :107, request :114
- `core/src/runtime/postgres.rs`: spec :278, postgres_bin :699, is_empty_folder :732, write :739
- `core/src/runtime/project.rs`: create_folder :1333
- `core/src/services/php_cgi.rs`: override_lines :302
- `core/src/setting_changes.rs`: new :57
- **Clear over short**: names are written out; single-letter names are only `x`/`y` screen
  coordinates and `z` in the date formula (`app/src/ui/format.rs:253`, goes away with the
  duplicate above). No `TODO`/`FIXME`. Three `#[allow]` (`core/src/databases/config.rs:368`,
  `templates/mod.rs:876`, one test) could become `#[expect]` with a reason, as elsewhere.

## 5. Proposed order of work

One area per commit; fmt, clippy, the full suite and the snapshots pass before and after each.
Risk: **low** = code only moves; **medium** = moved and changed in shape; **high** = a long function
is rewritten in steps.

| Step | Work | Risk |
|---|---|---|
| 35.2 | `api.rs` split by area (types only). **Done** | low |
|  | `engine/databases.rs` split (users, backups, drop, import). **Done** | medium (many `pub(super)` links) |
|  | `command_pipe/projects.rs` split; `plan_create` and `plan_services` into named steps. **Done** | high: covered by `cli/tests/pipe.rs` create dry-run tests |
|  | core duplicates: `now_ms`, `to_hex`, `refused`/`failed`/`newest_notice`, `runtime_word`, `server_component`/`engine_component` as methods, name checks, `program_environment`, runtime helpers to `runtime/shared.rs`. **Done** (helpers in `runtime/database_helpers.rs`) | low–medium |
|  | docblocks for the 72 functions. **Done** for `core`; the 4 `app` files go with 35.5 | low |
| 35.3 | `platform/windows.rs` split (with `pub use`, no path changes), attribute list and registry read helpers, elevated cmd helper. **Done** | medium (`unsafe` code moves) |
|  | `catalog/refresh.rs` split per source; archive unpack helper in `catalog/install.rs`. **Done** | low (pure parsers with tests) |
| 35.4 | `output.rs` → `output.rs` + `help.rs` (text unchanged), `args.rs` split, `lib.rs` split (added), `size_text` from core. **Done** (`help/` folder; `parse_project_command`, `parse`, `parse_exec`, `parse_share` and the 100–125 line `output.rs` functions kept as they are) | low–medium |
| 35.5 | `settings.rs`, `new_project.rs` splits; `fixtures.rs` split; shared backups card / connection box (`tables.rs` + `search.rs`), list header, running-projects helper, long `show`/`body` functions into parts. **Done** | medium: snapshots catch any visual change |
| 35.6 | full suite and real tests; repeated helpers of the real tests into `tests/all/common.rs` (below); summary | low |

Repeated parts of the real tests (23 files, 14,500 lines), step 35.6 only:
- `real_cli.rs` and `real_update.rs`: `app_root`, `json`, `run`, `terminal_environment`,
  `running_app`, `make_test_copy` (six helpers copied) → a shared `cli_support` in `common.rs`.
- `wait_for_snapshot` (`real_terminal_path`, `real_share`, `real_services`, `real_postgres`),
  `fresh_instance` (`real_postgres`, `real_mongodb`, `real_meilisearch`, `real_instance_config`),
  `php_project` (`real_services`, `real_mongodb`, `real_https`), `http_raw`/`cookies_of`
  (`real_services`, `real_postgres`), `wait_for_exit`/`wait_for_engine` (`real_mongodb`,
  `real_meilisearch`), `fetch_public`, `node_project`, `wait_for` (two files each).
- `real_config.rs:46` repeats `common::ensure_installed`; `real_templates.rs:62` repeats
  `common::try_create`.

## Choices for the owner

1. Add `cli/src/lib.rs` to step 35.4 and the backups/connection part of `databases/tables.rs` to
   35.5? (Proposed: yes; both hold several jobs.)
2. `plan_create` is the riskiest item. Proposed: split it in its own commit inside 35.2, after the
   file split, so it can be reverted alone.
3. Keep clippy's `too_many_lines` off after the work (the agreed plan has no hard limit), or turn
   it on as a warning to keep new functions short? Proposed: keep it off; the survey can be rerun.
