# Databases

This page explains the Databases page: how to add an [instance](README.md#instance) of a database engine, change its config, make databases and users, back up, restore and import, and connect from a project or a tool. Words in a [glossary](README.md#glossary) link are explained there, each with an example. For the first project step by step, see [Getting started](getting-started.md#first-project). Creating, dropping, backing up, restoring, importing and exporting a database can also be done in a terminal with [`pendevo db`](command.md#db).

An [instance](README.md#instance) is one running copy of a database engine with its own port and data folder. For example, `mysql-8.4` is a MySQL 8.4 server on `127.0.0.1:3307`, and `redis-8` is a Redis server on `127.0.0.1:6380`. You can have several instances of one engine side by side.

![The Databases page with a MySQL instance: the instance list, its connection strip, and the Databases, Users and Backups cards.](images/databases-mysql.png)

<a id="engines"></a>
## Engines

PenDevo runs six engines. You install their builds in [Components](components-services-settings.md); this page covers what you do with an instance after that.

| Engine | What it is for | Port range starts at | Data stays with |
|---|---|---|---|
| MySQL | SQL databases for PHP projects | 3307 | its version line, such as 8.4 |
| MariaDB | SQL databases, MySQL-compatible | 3307 | its version line, such as 11.4 |
| PostgreSQL | SQL databases | 5433 | its major version, such as 17 |
| MongoDB | document databases | 27018 | its version line, such as 8.0 |
| Redis | cache, sessions and queues (keys, no databases or users) | 6380 | no line: you can switch freely |
| Meilisearch | search indexes, for example for Laravel Scout | 7701 | its version line, such as 1.59 |

The port ranges start away from each engine's usual port on purpose. A MySQL or MongoDB that you installed yourself on 3306 or 27017, or a Meilisearch on 7700, is left alone.

Facts that differ by engine:

- **MySQL and MariaDB** share the MySQL protocol. Each has a `root` user that PenDevo sets up, and a hidden user `pendevo_admin` that PenDevo uses itself.
- **PostgreSQL** creates its data with UTF8 and the `C` locale. The superuser `postgres` signs in from this PC without a password, and PenDevo uses it too. PostgreSQL refuses to run with administrator rights. PenDevo is never opened that way, but if you did open it with **Run as administrator**, a PostgreSQL instance does not start and the message tells you to open PenDevo again normally.
- **MongoDB** has **Authentication** off by default. See [MongoDB](#mongodb).
- **Redis** has no databases and no users: one password, or none. Stopping an instance runs `redis-cli shutdown`, so Redis saves its data first.
- **Meilisearch** has a master key, on by default. See [Meilisearch](#meilisearch).

Every instance keeps its data in `<data>\databases\<name>` (in the [data folder](README.md#data-folder)), its config in `etc\instances\<name>`, its logs in `logs\instances\<name>` and its backups in `backups\<name>`.

<a id="instances"></a>
## The instance list and its actions

The left side of the page lists your instances, grouped by engine: MYSQL, MARIADB, POSTGRESQL, MONGODB, CACHE (Redis) and SEARCH (Meilisearch). Each line shows the instance's name and port, with its engine and version (such as "MySQL 8.4") underneath; point at it for the address and the number of databases. A group header shows the number of instances and, when it applies, "n running" and "n crashed". Click a header to fold the group; PenDevo remembers the fold. From six instances on, filter chips appear: All, MySQL, MariaDB, Postgres, Mongo, Redis and Meili.

![Ten instances in six groups, with the engine filter chips and one group folded.](images/databases-many.png)

With no instance, the page says "No database instances yet" and "Add a MySQL, MariaDB, PostgreSQL, MongoDB, Redis or Meilisearch instance. Each one has its own port and data folder.", with a **+ Add instance** button.

![The Databases page with no instance yet.](images/databases-empty.png)

Pick an instance to see its page. The header has these buttons:

| Button | What it does |
|---|---|
| **Start** | Starts the instance. While it runs, **Stop** and **Restart** take its place. |
| **Log** | Opens the server log. |
| **Config** | Opens the [config dialog](#config). |
| **Root password** | MySQL and MariaDB only, and only while the instance runs. See [Users and passwords](#users). |

The checkbox **Start when PenDevo opens** starts the instance each time PenDevo starts, in the [start order](#start-order-on-a-slow-disk). The title of the page is the instance's name, and the info line under it reads like "MySQL 8.4.13 · 120 MB · 3 databases · data\databases\mysql-8.4".

The status words are:

| Status | Meaning |
|---|---|
| Initializing | The first start is making the data folder. |
| Starting | The server is coming up. A waiting instance also shows Starting. |
| Restarting | **Restart** or a saved config is stopping and starting it. |
| Restoring | A Meilisearch restore is replacing the data. |
| Running | It answers. |
| Stopping | It is shutting down. |
| Stopped | It is off. |
| Crashed | It stopped by itself. The last lines of its log say why. |

The dot shows the same: green for running, grey for stopped, red for crashed, blue while it comes up and amber while it stops.

<a id="start-order-on-a-slow-disk"></a>
### Start order and a slow disk

A server on an HDD, or one with a large data folder, can take minutes to start. PenDevo handles this in four ways:

- **It waits as long as the process lives**, up to 20 minutes. The tag shows "Starting · 2:31", and after 10 seconds the last line of the server log shows under it, so you can see that it works.
- **Stop works at any time**, also during a start.
- **After 20 minutes** PenDevo stops the instance and says "{name} did not start. MySQL {name} took longer than 20 minutes to start, so PenDevo stopped it." It then shows Stopped, not Crashed, because nothing went wrong that a restart would fix. Read the log, then start it again.
- **Starts happen one after another** when PenDevo opens, so a slow disk does not read many servers at once. The Web proxy and Mailpit start first. Then the instances start one at a time, light ones (Redis and Meilisearch) before heavy ones. Then all projects start together. One that fails never holds up the rest. A project that starts with an instance queues it too.

![Starting · 2:31 with the server's last log line under the status.](images/databases-slow-start.png)

The queue is explained in [Start order](projects.md#start-order), and how a project asks for an instance in [Start with](projects.md#start-with). The queue is emptied when PenDevo closes. Pressing **Start** or **Stop** yourself takes the instance out of the queue.

<a id="add-instance"></a>
## Add an instance

Press **+ Add instance**.

![The Add database instance dialog.](images/add-instance.png)

| Field | What to enter |
|---|---|
| Engine | MySQL, MariaDB, PostgreSQL, MongoDB, Redis or Meilisearch. |
| **Name** | The name of the instance, such as `mysql-8.4`. PenDevo suggests one from the engine and version, and adds `-2`, `-3` if the name is taken. |
| **Version** | The installed build to use. Builds are listed by their folder name. A build of an old line is marked "end of life". |
| **Port** | **Auto** takes the first free port from the engine's range (for example "Auto (3307)"), skipping ports that any instance has saved. Or type a number. |

The checkbox **Start when PenDevo opens** sets the same option as on the instance page. Press **Add instance** to make it, or **Cancel**.

The dialog notes that the data goes in `data\databases\<name>`, the same for every engine.

<a id="rules-add-instance"></a>
### Rules when you add an instance

The name follows the project [name rules](projects.md#rules-name): one to 40 characters, lowercase letters, digits and `-`, not starting or ending with `-`. One difference: **dots are allowed** between other characters, so `mysql-8.4` is a valid name.

| Message | When | How to get past it |
|---|---|---|
| Dots must sit between other characters. | The name starts or ends with `.`, or has `..`. | Move the dot inside the name. |
| An instance named "{name}" already exists. | The name is taken. | Pick another name. |
| The port must be a number from 1 to 65535. | The port is not a number in that range. | Type a valid port, or leave **Auto**. |
| No {engine} version is installed. Install one in Components. | No build of that engine is installed. | Install one in [Components](components-services-settings.md). |
| {path} is not empty and holds no {engine} data. Empty it or pick another instance name. | The data folder `data\databases\<name>` has files but no database. | Empty the folder, or pick another name. (This message comes at the first start, for MongoDB, PostgreSQL and Meilisearch.) |

<a id="config"></a>
## The instance config

**Config** on the instance page opens the config dialog.

![The Config dialog of a running MySQL instance.](images/instance-config.png)

Each field shows a "changed" chip when it differs from the default, a **Reset** link, and a "default …" label. The build list at the top changes only **within the same version line**, and only while the instance is stopped: a running instance shows "Stop {name} to change its build." A MySQL 8.4 data folder opens only with an 8.4 build ("Only MySQL 8.4 builds can open this instance's data."). To move to a newer line, add an instance with it, then use **Backup** on the old one and [import](#import-and-restore) the file into the new one.

When the build cannot be changed or started, the dialog, the command or a toast gives one of these messages:

| Message | When | How to get past it |
|---|---|---|
| Stop {name} before changing its build. | The instance runs. | Stop it, then change the build. |
| That build is not in the bin folder any more. Rescan in Components and choose again. | The build you chose was removed from `bin`. | Press **Rescan** on [Components](components-services-settings.md), then choose again. |
| {name} holds {engine} {line} data, which {engine} {new_line} cannot open. Choose a {line} build, or add a new instance for {new_line}. | The new build is of another version line than the data. | Choose a build of the same line, or add a new instance. |
| A data folder opens only with the version line that made it ({line} here). To move to a newer line, add an instance with it, then Backup on this one and Restore from file… on the new one. | Meilisearch, in the **Add instance** dialog. | Add a new instance for the newer line. |
| {name} cannot start: its {engine} {version} build ({folder}) is not in the bin folder. Install {engine} {version} in Components, or choose another {engine} {line} build in Config. | The build that the instance is pinned to is gone. | Install it, or choose another build in **Config**. |
| {name} cannot start: its {engine} build is not in the bin folder. Install {engine} in Components, then choose the build in Config. | The instance has no known build. | Install one, then choose it in **Config**. |
| {name} cannot start: MongoDB Shell (mongosh) is not installed, and PenDevo needs it to start and stop MongoDB. Click Start on {name} to download it (about 63 MB). | The first MongoDB instance, before `mongosh` is there. | Press **Start** to download it. |
| {name} cannot start: MongoDB Shell (mongosh) is not installed and not in the catalog. Check for new versions in Components, then start {name} again. | MongoDB, offline. | Press **Check for new versions**, then start again. |

The fields, with their defaults:

| Engine | Field | Default |
|---|---|---|
| MySQL, MariaDB | innodb_buffer_pool_size | 128M |
| | max_allowed_packet | 64M |
| | max_connections | 151 |
| | sql_mode | empty (the server's default) |
| PostgreSQL | shared_buffers | 128MB |
| | work_mem | 4MB |
| | max_connections | 100 |
| | log_min_duration_statement | -1 (off) |
| MongoDB | **Authentication** | off |
| | cacheSizeGB | 1 |
| | maxIncomingConnections | 65536 |
| | slowOpThresholdMs | 100 |
| Redis | maxmemory | 0 (no limit) |
| | maxmemory-policy | noeviction |
| | **Persistence** | RDB snapshots (or Append-only file (AOF), or Off) |
| | **Password** | none |
| Meilisearch | **Master key** | on |
| | max_indexing_memory, max_indexing_threads | empty (the engine decides) |

At the bottom, **Save and restart** (when the instance runs) or **Save** stores the fields. The note says "Saving restarts this instance." or "Used on the next start." After a save you see "Saved the config of {name}. It restarts now." or "...It is used on the next start." If you save while the instance is starting or stopping, the message is "{name} is busy. Save the config again once it has started or stopped." The red button **Remove instance** is explained in [Remove an instance](#remove-instance).

If the config changes somewhere else while the dialog is open, a band offers **Keep my edits** or **Load the new values**.

<a id="override-file"></a>
### Your own options: the override file

Every other option of the engine goes in an [override file](README.md#override-file) in `etc\instances\<name>`. The box in the dialog has a button **Open <file>** that opens it.

| Engine | Override file |
|---|---|
| MySQL, MariaDB | `my.override.ini` |
| PostgreSQL | `postgresql.override.conf` |
| MongoDB | `mongod.override.yaml` (merged into `mongod.cfg`) |
| Redis | `redis.override.conf` |
| Meilisearch | `meilisearch.override.toml` (merged into `config.toml`) |

PenDevo reads the file after the fields on every start and **never changes it**. The port, the data folder and the logs stay PenDevo's.

<a id="rules-config"></a>
### Rules for config values

| Message | When | How to get past it |
|---|---|---|
| max_connections is a whole number, such as 151. (PostgreSQL: ... such as 100.) | The field is not a whole number. | Type a whole number. |
| max_connections must be between {min} and {max}. | The number is out of range. | Use a number in the range the message gives. |
| log_min_duration_statement is -1 (off) or a number of milliseconds. | Something else is typed. | Type `-1` or a number. |
| log_min_duration_statement must be -1 (off) or a number of milliseconds. | The command (`pendevo config`) or the dialog gets a value out of range. | Use a value the message allows. |
| maxIncomingConnections is a whole number, such as 65536. | The field is not a whole number. | Type a whole number. |
| maxIncomingConnections must be between {} and {}. · slowOpThresholdMs must be at most {} milliseconds. | A number out of range. | Use a number in the range. |
| slowOpThresholdMs is a number of milliseconds, such as 100. | Not a number. | Type a number. |
| maxmemory-policy {policy} is not a Redis policy. Use one of: {list}. | A policy that Redis does not know. | Pick one from the list. |
| cacheSizeGB = {text} is not a number of GB. Use a number such as 1 or 0.5, or leave it empty. | A word or unit in the field. | Type a number of GB. |
| max_indexing_memory = {text} is not a size. Use a number with a unit, such as 2 GiB or 512 MiB, or leave it empty. | No unit, or a wrong one. | Add `GiB` or `MiB`. |
| cacheSizeGB must be between 0.25 and 10000 GB. | A number out of range. | Use a number in the range. |
| max_indexing_memory must be at least 1 MiB. · max_indexing_threads must be a number from {} to {}, or empty. | A Meilisearch value out of range. | Use a value the message allows. |
| {setting} = {value} is not a valid size. Use a number with K, M or G, such as 128M. (PostgreSQL: Use a number with kB, MB or GB, such as 128MB.) · {setting} must be at least {}. · {setting} must be at most {}. | A memory setting has no unit, or is too small or too large. | Write the size with its unit, in the range the message gives. |
| The password cannot contain spaces or line breaks. · The password can have at most 128 characters. | A Redis password with a space or over 128 characters. | Use a shorter one without spaces. |

<a id="remove-instance"></a>
## Remove an instance

Press the red **Remove instance** button in the config dialog.

![The Remove instance dialog: what is deleted and what is kept.](images/remove-instance.png)

The dialog says "This removes {name} ({engine} on 127.0.0.1:{port}) from PenDevo and deletes its data." A red box lists what goes: the instance and its config, its logs, and the data folder with its databases. **No backup is made.** "Backups in {path} are kept." If the instance runs, the dialog adds "It is running, so it is stopped first." Projects that start with it are listed in a warning box: removing the instance unlinks it from them; they keep their other settings and start without it.

Type the instance name to confirm. The button is **Delete**, or **Stop and delete** when the instance runs. To keep a copy of the data, cancel and [back up](#backups) the databases first.

| Message | When | How to get past it |
|---|---|---|
| {name} cannot be removed while a change of its users or databases runs. Try again when it is done. | A create, drop or user change is running. | Wait, then try again. |
| {name} is {doing}. Remove it once that has ended. | The instance is starting or stopping. | Wait for it to end. |
| {name} cannot be removed while {task} runs. Wait for it to end or cancel it, then try again. | A backup or an import runs. | Wait, or cancel the task. |

When it is done, the message reads "{name} deleted with its data folder. Its backups are kept." and, if a project was linked, "Unlinked from {projects}."

<a id="create-and-drop"></a>
## Databases: create, copy the connection and drop

The **Databases** card lists the databases of a running instance, with their size and the date of their last backup. Redis and Meilisearch have no such card (see [Redis](#redis) and [Meilisearch](#meilisearch)). A stopped instance says "Start the instance to see its databases." With none, the card says "No databases yet. + Create database makes one."

On each row:

| Control | What it does |
|---|---|
| Backup icon (tooltip "Back up this database") | Makes a [backup](#backups). |
| **Copy ▾** | A menu to copy how a project connects to this database (below). |
| Drop icon (tooltip "Drop database") | Opens the [drop dialog](#drop-database). |

The **Copy ▾** menu has these items. The user is the first one that can open the database.

| Item | What it copies |
|---|---|
| **.env lines** | The connection lines for a project's `.env` file. |
| **URL** | The connection URL, such as `mysql://shop:secret@127.0.0.1:3307/shop`. |
| **Database name** | The name of the database. |
| **User** | The user name. Not shown on MongoDB with authentication off. |
| **Password** | The password. Not shown when the user has none. |

**.env lines** copies `DB_HOST`, `DB_PORT`, `DB_USER`, `DB_PASSWORD`, `DB_NAME` and `DATABASE_URL`. PostgreSQL adds `DB_CONNECTION=pgsql` first, as Laravel needs it. MongoDB gives the lines for the `mongodb/laravel-mongodb` package instead: `DB_CONNECTION=mongodb`, `DB_URI` and `DB_DATABASE`. The password is decrypted only when you copy; the screen shows `••••••`.

A new row shows "Creating…" and a dropping one "Dropping…". The last-backup date is a link that filters the [Backups card](#backups) to that database; it reads "never" when there is none.

<a id="create-database"></a>
### Create a database

Press **+ Create database**.

![The Create database dialog: name, character set, collation and an optional user.](images/create-database.png)

| Field | What to enter |
|---|---|
| Instance | One of your running instances that has databases. |
| **Database name** | Lowercase letters, digits and underscores, such as `shop`. PenDevo lowercases what you type. |
| **Character set** | MySQL and MariaDB. `utf8mb4` (default) or `latin1`. |
| **Collation** | The sort order of text. `utf8mb4_unicode_ci` is the default. The list also has `utf8mb4_general_ci` and `utf8mb4_bin`, and `utf8mb4_0900_ai_ci` on MySQL 8 and later. `latin1` has `latin1_swedish_ci`, `latin1_general_ci` and `latin1_bin`. |
| **Create a user for this database** | Ticked by default. Makes a user with the same name and a generated password. |

A **character set** is how text is stored as bytes: with `utf8mb4` every letter and emoji fits. A **collation** is how the database compares and sorts text: with `utf8mb4_unicode_ci`, `a` and `A` are equal; with `utf8mb4_bin` they are not.

PostgreSQL has no such fields. The dialog says "Encoding UTF8, locale C, like every database on this instance." MongoDB says "PenDevo adds an empty _pendevo collection so MongoDB keeps the database; collections come as your project writes them."

With **Create a user for this database** ticked, the **User** follows the database name, and the **Password** is made for you. **New** makes another one and **Copy** copies it. The note says "Gets all privileges on {db} only, from 127.0.0.1 and localhost. The password is stored encrypted for your Windows account." On PostgreSQL the user "owns what it creates there"; on MongoDB it "gets read and write on {db} only". MongoDB with authentication off has no users, so the box is not offered.

<a id="rules-database-names"></a>
#### Rules for database names

The name is 1 to 64 characters on MySQL and MariaDB, and 1 to 63 on PostgreSQL and MongoDB. It may hold lowercase letters, digits and `_`.

| Message | When | How to get past it |
|---|---|---|
| A database name needs 1 to {max} characters. | Empty, or too long. | Use 1 to {max} characters. |
| Use only lowercase letters, digits and underscores in the database name. | A space, `-`, `.`, a capital letter or another character. | Use `my_shop`, not `my-shop`. |
| {name} is a system database of MySQL. | The name is one the engine keeps for itself: `mysql`, `sys`, `information_schema`, `performance_schema`; on PostgreSQL `postgres`, `template0`, `template1`; on MongoDB `admin`, `config`, `local`. | Pick another name. |
| The character set {charset} is not offered; pick utf8mb4 or latin1. | `pendevo db create --charset` with another set (MySQL, MariaDB). | Use `utf8mb4` or `latin1`. |
| The collation {collation} is not offered; pick one of {list}. | `--collation` with a collation that PenDevo does not list. | Pick one of the list in the message. |
| {collation} is a collation of MySQL 8 and later; this instance runs {engine} {version}. Pick one of {list}. | A MySQL 8 collation, such as `utf8mb4_0900_ai_ci`, on an older instance. | Pick one of the list in the message. |
| {name} already exists on this instance. | The database exists. | Pick another name. |
| {name} already has a database named {database}. | The same, found by the engine. | Pick another name. |
| {database} is being created on {name} already. | You pressed **Create database** twice. | Wait. |
| The user {user} already exists. | The new user's name is taken. | Pick another **User** name, or untick the box. |
| The user needs a password. Click New to make one. | **Password** is empty. | Click **New**, or type one. |

<a id="drop-database"></a>
### Drop a database

Press the drop icon on a row.

The dialog says "This deletes {db} and all its tables (MongoDB: collections). This cannot be undone: PenDevo makes no backup first. To keep a copy, cancel and use the **Back up** button on its row." Type the database name to confirm. **Drop** turns red and active only when the name matches. A yellow box lists running projects that start with the instance. Users who had access to the database lose it (on MongoDB their roles are revoked). PostgreSQL drops the database even with open connections and waits at most 30 seconds for a lock.

| Message | When | How to get past it |
|---|---|---|
| A project is using {database}; stop it and try again. | MySQL and MariaDB: a project holds a connection. | Stop the project. |
| {database} cannot be dropped while {task} runs. Wait for it to end or cancel it, then try again. | A backup or import of it runs. | Wait, or cancel it. |
| {database} is being dropped on {name} already, so it was not dropped again. | Second click. | Wait. |
| {database} is not on {name} any more, so nothing was dropped. | It is already gone. | Nothing to do. |
| A running project holds a lock this change needs, and PostgreSQL gave up after {seconds} seconds. Stop the project and try again. | PostgreSQL. | Stop the project. |

<a id="users"></a>
## Users and passwords

The **Users** card lists who can sign in to a SQL or MongoDB instance and what they can use. Redis and Meilisearch have no users.

| Row | Shown on | Meaning |
|---|---|---|
| `root` | MySQL, MariaDB | The server's owner: "all databases · password set" or "all databases · no password", with a **Set password** button. |
| `postgres` | PostgreSQL | "superuser · no password from this PC". Note: "Used by PenDevo too". |
| `pendevo_admin` | MySQL, MariaDB, MongoDB | "all · used by PenDevo itself", note "Can't be changed". PenDevo uses it to make databases and users. |
| your users | all three | Access reads "shop only", "shop, crm", "all databases" or "no databases". |

A user row has **Edit access**, **Reset password** and a trash button (**Delete user**). These roots and administrators are explained in the glossary: [root, pendevo_admin, postgres](README.md#root-pendevo-admin-postgres-user).

MongoDB with **Authentication** off shows "Users · authentication off": "Anyone on this computer can connect without a user or password; nothing else can (it listens on 127.0.0.1 only). To give projects their own users and passwords, turn on Authentication in Config."

### How passwords are kept

PenDevo makes its own passwords with 20 letters and digits. It stores every password **encrypted with Windows [DPAPI](README.md#dpapi)**, so only your Windows account can read it, and shows it only as `••••••` until you copy it.

<a id="create-user"></a>
### Create a user

Press **+ Create user**.

![The Create user dialog: name, password, the databases the user can use and the privileges.](images/create-user.png)

| Field | What to enter |
|---|---|
| Instance | The running instance. |
| **User name** | Lowercase letters, digits and `_`. |
| **Password** | Made for you. **New** makes another, **Copy** copies it. Or type your own. |
| **Databases this user can use** | Tick databases, or tick "All databases, including new ones". Each row shows its size. With none, it says "This instance has no databases yet." |
| **Privileges** | One choice: "All privileges on the ticked databases", or on MongoDB "Read and write on the ticked databases". |

The grey line under it says "The one set PenDevo gives. Edit access changes the databases later." There is no read-only choice.

What PenDevo runs depends on the engine: MySQL and MariaDB run `CREATE USER` for `127.0.0.1` and `localhost`, then `GRANT ALL ON db.*`; unticking a database later runs `REVOKE`. PostgreSQL runs `CREATE ROLE x LOGIN` and `GRANT ALL ON DATABASE`. "All databases" on PostgreSQL gives `CREATEDB` plus `pg_read_all_data` and `pg_write_all_data`, but not superuser. MongoDB runs `createUser` in `admin` with `readWrite` on the database, or `readWriteAnyDatabase`. Projects sign in with `?authSource=admin`, which **Copy ▾ › URL** adds.

<a id="rules-user-names"></a>
#### Rules for user names and passwords

A user name is 1 to 32 characters (PostgreSQL 63): lowercase letters, digits and `_`.

| Message | When | How to get past it |
|---|---|---|
| A user name needs 1 to {max} characters. | Empty, or too long. | Use 1 to {max} characters. |
| Use only lowercase letters, digits and underscores in the user name. | Another character. | Replace it with `_`. |
| {name} is reserved; pick another user name. | MySQL and MariaDB: `root`, `pendevo_admin` and names that start with `mysql`. PostgreSQL: `postgres`, `public`, names that start with `pg_` or `pendevo_import_`. MongoDB: `pendevo_admin`. | Pick another name. |
| The user {user} already exists. · {name} already has a user named {user}. | The name is taken. | Pick another name. |
| {user} was not created in PenDevo, so PenDevo cannot change it. | You try to change a user that PenDevo did not make. | Make a new user in PenDevo instead. |
| The password cannot contain a backslash (\\). | A `\` in the password. | Remove it. Under some `sql_mode` settings a backslash means different things, so PenDevo refuses it. |
| The password cannot contain control characters. | A control character, such as a tab. | Remove it. |
| The password is longer than 128 characters. | Over 128 bytes. | Use a shorter one. |
| The user needs a password. Click New to make one. | Empty password. | Click **New**. |

<a id="edit-access"></a>
### Edit access

**Edit access** on a user row changes the databases the user can use.

![The Edit access dialog: tags show what each database has, will get and will lose.](images/edit-access.png)

Tick or untick databases. Each row gets a tag: "has access", "will grant" or "will revoke". Under the list, the "On save" line says what will happen, or "Nothing changes yet." The note says "Connections already open keep their old rights until they reconnect." Press **Save changes**. The sign-in line under the name reads "Hosts 127.0.0.1 and localhost · password stored encrypted" (MySQL), "Role that can sign in · password stored encrypted" (PostgreSQL) or "Signs in to admin · password stored encrypted" (MongoDB). The dialog also has a **Reset password** button.

| Message | When | How to get past it |
|---|---|---|
| What {user} can use on {name} changed elsewhere while Edit access was open, so nothing was changed. Open Edit access again to see it. | Someone changed the user while the dialog was open. | Open **Edit access** again. |

<a id="reset-password"></a>
### Reset a user's password, and the root password

**Reset password** on a user row, and **Root password** in the header of a MySQL or MariaDB instance, open the same kind of dialog.

![The Reset password dialog.](images/reset-password.png)

The field **New password** holds a strong password that PenDevo made. Type over it to use your own. For `root` the text adds "or leave it empty for no password". A warning says "Projects that connect as {user} stop connecting until you put the new password in their config (.env, wp-config.php, configuration.php)." Press **Reset password** (for root: **Set password**).

If you empty the field for a user, you see "Type a password or click New."

| Message | When | How to get past it |
|---|---|---|
| Start {name} once first; it has no root password yet. | The instance never ran. | Start it, then set the password. |
| PostgreSQL has no root password to reset. | **Root password** for PostgreSQL, MongoDB or Meilisearch. | Use **Reset password** on a user instead. |
| {name} has no root password: postgres signs in from this computer without one. | PostgreSQL. | Nothing to do. |
| {name} has no root password: PenDevo signs in as pendevo_admin. | MongoDB. | Nothing to do. |
| Root on {id} has no password now. Set a new one with Root password. | After **Recover root**. | Set a password. |

If you forgot the root password, the dialog shows a box: "Root password forgotten? PenDevo can reset it to empty: it restarts this instance once with a one-time init file, then deletes the file." Click **Recover root**.

![The Root password dialog with Recover root.](images/root-password.png)

### Delete a user

The trash button asks "This deletes the user {u} from 127.0.0.1 and localhost. Its databases are kept; projects that connect as {u} stop connecting." Press **Delete user** or **Cancel**.

![The Delete user dialog.](images/delete-user.png) If the user is already gone, you see "{user} is not a user of {name} any more, so nothing was deleted." If the engine refuses, you see "Could not delete user {user}: {error}". On PostgreSQL a delete that stops half way says "Could not delete user {user}: it stopped in {database}. {error} What {user} owned in {databases} went to postgres and its rights there are gone; {user} itself is still there." Run **Delete user** again after you fix the cause.

<a id="backups"></a>
## Backups

A [backup](README.md#backup) is a compressed copy of one database, made while the instance runs. Press the backup icon on a database row. The **Backups** card lists them.

The files are in `<data>\backups\<instance>\`:

| Engine | File name |
|---|---|
| MySQL, MariaDB, PostgreSQL | `<db>-<yyyy-mm-dd-hhmm>-<reason>.sql.gz` |
| MongoDB | `<db>-<yyyy-mm-dd-hhmm>-<reason>.archive.gz` |
| Meilisearch | `dump-<yyyy-mm-dd-hhmm>-<reason>.dump` |

A second backup in the same minute gets `-2`, `-3`. The reason is shown on the card as "manual" (you pressed backup), "before import" or "before restore" (PenDevo made it first, see [Restore and import](#import-and-restore)). Old files can also say "before drop" (older PenDevo versions made one before a drop; it no longer does).

The card's title shows the count and size, such as "12 backups · 640 MB". The columns are Database, Made, Reason and Size. A filter chip "db ×" shows when you came from a row's date link; click it to see all. **Open folder** opens the backups folder. The card shows the newest 10; "Show all (n)" and "Show the newest 10" switch. A row says "dropped" when its database is gone.

| Row control | What it does |
|---|---|
| **Restore** | [Restores](#import-and-restore) the backup into its database. |
| Folder icon ("Show in folder") | Selects the file in Explorer. |
| Trash icon ("Delete this backup") | Asks "Delete this backup file?" then **Delete** or **Cancel**. |

A running backup shows "Backing up…" and a ring with a cross; pressing it asks "Cancel this backup?" with **Keep going** and **Cancel backup**. The first MongoDB backup downloads the Database Tools and shows "Getting Database Tools… 12 of 46 MB".

Backups never leave your PC. PenDevo never deletes the ones you make; it deletes only some of its own safety backups (see [Safety layers](#safety-layers)).

| Message | When | How to get past it |
|---|---|---|
| Backed up {database} to {file}. | It worked. | Nothing to do. |
| {database} is being backed up already. | A second backup of it. | Wait. |
| {database} cannot be backed up while the import into {database} runs. Wait for it to end or cancel it, then try again. | An import is running. | Wait, or cancel it. |
| {database} cannot be backed up while it is being dropped. | A drop is running. | Wait. |
| {file} is not a backup of {name}. | Delete a file that is not in this instance's backups folder, or not named like a backup. | Delete backups from the **Backups** card. |
| {name} is not a MySQL, MariaDB, PostgreSQL or MongoDB instance. | A database action (create, drop, back up) on a Redis or Meilisearch instance, which have no databases. | See [Redis](#redis) and [Meilisearch](#meilisearch) for what they offer. |
| {file} cannot be deleted while {task} runs. Wait for it to end, then try again. | The backup is in use. | Wait. |
| Cannot delete the backup {file}: {error} | Windows refused. | Close the program that holds the file. |
| MongoDB Database Tools are not installed and not in the catalog. Check for new versions in Components, then try again. | MongoDB, offline. | Check for new versions in [Components](components-services-settings.md). |

<a id="import-and-restore"></a>
## Restore and import

[Restore](README.md#restore) loads one of PenDevo's backups. [Import](README.md#import) loads a file you have, such as a dump from phpMyAdmin or a hosting panel. Both use the same dialog, **Import into a database**. Press **Import…** on the Databases card, or **Restore** on a backup row.

![The Import into a database dialog: the database, the user it runs as, the source and the options.](images/import-database.png)

| Field | What to enter |
|---|---|
| **Into database** | The database that receives the data. |
| **Import as** | A user of that database. Not for MongoDB. See below. |
| **Source** | "A file", or "A PenDevo backup". |
| **Back up first** | Makes a backup of the database before anything changes. Ticked and greyed for a restore ("always for a restore"). |
| **Drop all tables first** | Deletes the tables before loading. On MongoDB: **Drop all collections first**. Ticked by default. |

Files that PenDevo takes: `.sql`, `.sql.gz`, and a `.zip` with exactly one `.sql` (dumps from phpMyAdmin, Adminer, `mysqldump` and hosting panels work). For MongoDB: `.archive.gz`, `.archive`, and a `.zip` of a `mongodump` folder. Type the full path, or press **Browse**.

### The user the import runs as

The dump runs as a user of the database, never as an administrator. So it reaches only what that user can open, and it cannot change other databases or this computer. The user owns the tables, views and triggers it makes. The list never offers `root`, `postgres`, `pendevo_admin` or a user with access to all databases. If no user can open the database, the dialog says "No user can open {db}" and shows a **+ Create user** button.

![Import when no user can open the database.](images/import-no-user.png)

### What happens before the data goes in

With **Drop all tables first**, or for any restore, a red box asks you to confirm.

| Text | Meaning |
|---|---|
| Every table in {db} will be deleted before the import. | The tables go first. |
| The backup is loaded on top of what is in {db} now; nothing is dropped first. | A restore without the drop option. |
| A backup is made first, so you can restore it. | **Back up first** is on. |
| No backup will be made. This cannot be undone. | **Back up first** is off. |

The buttons are **Drop tables and import** (**Drop collections and import** on MongoDB), **Back up and restore** and **Go back**. After that the dialog shows "Importing {file} · 12 of 46 MB", a bar and the step: Checking the file, Checking the backup, Trial load, Backing up first, Compressing the backup, Unpacking. When it ends, press **Close**. **Cancel** works until PenDevo drops the tables; before that the database stays as it was. After the drop, Cancel is hidden.

When a running project starts with the instance, a warning box says so: the import can change what the project reads.

<a id="safety-layers"></a>
### Safety layers

A restore, and an import with **Drop all tables first**, are the actions that can lose data. So PenDevo checks before and after:

1. **Free disk space.** It needs the size of the database for the backup, plus the size of the file.
2. **The file.** It checks that a zip or gzip is whole and that the dump matches the engine.
3. **The backup made first** is read back. If it is not whole, it is removed and nothing changes.
4. **A trial load** goes into a scratch database named `<name>__restore_check` first. If it fails, the real database is untouched.
5. **A put-back.** If the real load fails after the drop, PenDevo puts the backup made first back.
6. **Only the last 5 safety backups are kept** per instance. Backups you made yourself are never removed.

The glossary explains [safety backup](README.md#safety-backup) and [trial load](README.md#trial-load).

<a id="rules-import"></a>
### Rules for files and imports

| Message | When | How to get past it |
|---|---|---|
| Give the full path of the file, such as C:\dumps\shop.sql, or pick it with Browse. | The path box is empty or not a full path. | Type the full path, or press **Browse**. |
| Pick a .sql, .sql.gz or .zip file. | Another file type. | Pick one of these. |
| Pick a .archive.gz, .archive or .zip file (a zipped mongodump folder). | MongoDB, another type. | Pick one of these. |
| {file} is gone, so it cannot be restored. Pick a backup on the Backups card. | The backup file was deleted. | Pick another backup. |
| {file} holds {n} .sql files; it must hold exactly one. | A zip with more than one `.sql`. | Unzip it and pick the one file. |
| {file} is not a whole zip file ({error}). · {file} is not a whole gzip file ({error}): it may be cut short or damaged. | A cut or damaged download. | Get the file again. |
| {file} holds no .bson files, so it is not a zipped mongodump folder. | MongoDB zip. | Zip the `mongodump` folder itself. |
| {file} is a {other} dump, and a {name} database cannot load it. Pick a {engine} dump. | A MySQL dump for PostgreSQL, or the other way. | Export the right kind. |
| {file} is not an SQL dump: it holds bytes that are not text. | A binary file. | Pick the real dump. |
| {file} is not a pg_dump file: its first lines have no "-- PostgreSQL database dump" line. | PostgreSQL, another format. | Export with `pg_dump` in plain format. |
| {file} is not a mysqldump or mariadb-dump file: its first lines have no "-- MySQL dump" or "-- MariaDB dump" line. | MySQL, another format. | Export a plain SQL dump. |
| {file} is not a mongodump archive: it does not start as one. | MongoDB. | Pick an archive made by `mongodump --archive`. |
| Say which one the import runs as. · No user of {db} was chosen for the import, so nothing was loaded. | **Import as** is empty. | Pick a user. |
| Create a user with access to {db} first. Users with access to all databases cannot import. | No user can open the database. | Press **+ Create user**. |
| {database} cannot be imported into while {task} runs. Wait for it to end or cancel it, then try again. | A backup or another import runs. | Wait. |
| {db} is being backed up. Import once the backup has ended. | The same, for a backup. | Wait. |
| Start {name} first, then try again. | The instance is stopped. | Start it. |
| {name} has no database named {database}. | The database is gone. | Create it, then restore. |
| {db} no longer exists. Create it with + Create database, then Restore. | Restore is greyed on a "dropped" row. | Create a database with the same name. |

Restore is also greyed with the tooltips "Start the instance first" and "Wait for {task} to end".

<a id="rules-safety"></a>
### Rules for the safety layers

| Message | When | How to get past it |
|---|---|---|
| There is not enough free disk space on {drive}: about {need} is needed (the database for the backup made first, plus the file) and {free} is free. Free some space, then try again. | Layer 1. | Free some space on the drive. |
| The backup made first did not read back whole, so it was removed and nothing was changed: {message} | Layer 3. | Try again. |
| The trial load failed, so nothing was changed. {message} | Layer 4. | Fix what the message says, in the dump. |
| {check} exists already, perhaps left from an earlier check. Drop it on the Databases page (or with `pendevo db drop {check} --yes`), then try again. | A scratch database from a stopped check. | Drop it as the message says. |
| {message} PenDevo put the backup made first back, so the database is as it was before. | Layer 5, success. | Read the message and fix the dump. |
| {message} Putting the backup made first back failed too: {error} Restore it by hand. | Layer 5, failure. | Restore the backup made first, from the Backups card. |
| The backup before the import failed, so nothing was imported. {message} | The backup that an import with **Drop tables** makes first failed. | Read the message, then try again. |

### PostgreSQL dumps

A plain `pg_dump` file can carry lines that switch database or set owners and grants. PenDevo skips them and says "Skipped {n} line(s) that switch databases or set owners and grants." The loaded tables belong to the user you picked. PenDevo refuses an older `psql` than 13.22, 14.19, 15.14, 16.10 or 17.6. A dump that needs an extension that only a superuser may create fails; the message says to create the extension first as `postgres`. When `psql` refuses something in the file, the failure message starts with one of these reasons, then shows the last lines that `psql` wrote:

- "the file holds a psql command (a line that starts with \, such as \! or \copy), which PenDevo does not run in an import."
- "the file tried to run a program or write a file on this computer, which an import may not do."
- "the file turns triggers off (a data-only dump made with pg_dump --disable-triggers), which only postgres may do. Make the dump again without --disable-triggers."
- "the file creates an extension that is not trusted, which only postgres may create. Create it first as postgres (in Adminer or psql), then import again."
- "the file tried to change something its user may not change (another database, a role or a setting of the server), which an import may not do."

<a id="adminer-and-tools"></a>
## The connection strip: Adminer, HeidiSQL, Compass

Under the instance header, the connection strip shows the address, such as `127.0.0.1:3307`. PenDevo always uses `127.0.0.1` ([loopback](README.md#loopback): only this PC reaches it). Use `127.0.0.1` in projects too, not `localhost`: on Windows `localhost` can try IPv6 first, where the server does not listen. The user, password and URL of a database are in the [Copy ▾ menu of its row](#create-and-drop).

![The connection strip of a MySQL instance, with the address and the Copy Address, Adminer and HeidiSQL buttons.](images/databases-connection-strip.png)

| Button | Engines | What it does |
|---|---|---|
| **Copy Address** | all but Meilisearch | Copies `127.0.0.1:<port>`. |
| **Copy password** | Redis with a password | Copies the password. |
| **HeidiSQL** | MySQL, MariaDB, PostgreSQL | Opens [HeidiSQL](README.md#heidisql) with this connection. **Install HeidiSQL** opens its download page when it is not installed. Needs a running instance ("Start the instance first"). |
| **Adminer** | MySQL, MariaDB, PostgreSQL | Opens [Adminer](README.md#adminer) in your browser, signed in as the instance's first user (`root`, or `postgres` on PostgreSQL, when it has none); the tooltip names it. **Adminer ↓** downloads it first (about 0.5 MB; you see "Downloading Adminer · 60%" with Cancel). |
| **Open in Compass** | MongoDB 7.0 and later | Opens [MongoDB Compass](README.md#compass). **Get Compass** opens the download page when it is not installed. Older MongoDB shows "Compass needs MongoDB 7.0 or newer." |

Adminer is a web page that PenDevo starts for you on first click, on your newest PHP, at `adminer.<suffix>` (for example `adminer.localhost`, see the [domain suffix](README.md#domain-suffix)). It opens only from PenDevo's button: another browser tab gets "Open Adminer from PenDevo (Databases › Adminer)." It signs in only to PenDevo's own instances. Manage its build in [Components](components-services-settings.md).

| Message | When | How to get past it |
|---|---|---|
| Adminer is not in the catalog. Check for new versions in Components. | The catalog has no Adminer. | Check for new versions. |
| Adminer needs PHP. Install a PHP version in Components. | No PHP is installed. | Install PHP. |
| Adminer did not start. {message} | The start failed. | Read the message, for example a port in use. |

<a id="redis"></a>
## Redis

Redis keeps keys, not databases and users. The page has a **Keys** card instead of the Databases and Users cards. It says "Projects connect with the address and password above." or, without a password, "...with the address above; there is no password. Set one in Config." A project reads the password from `REDIS_PASSWORD`; **Copy password** on the strip copies it. Persistence is RDB by default; **Append-only file (AOF)** writes every change, and **Off** keeps nothing after a stop.

<a id="mongodb"></a>
## MongoDB

Databases › **+ Add instance** › MongoDB adds an instance of an installed MongoDB build (install builds in [Components](components-services-settings.md); 9.0, 8.3, 8.0 and 7.0 are supported, older series are listed as [end of life](README.md#end-of-life)).

![A MongoDB instance with authentication on, Open in Compass, and the first backup getting the Database Tools.](images/databases-mongodb.png)

- **Authentication is off by default.** The instance listens on 127.0.0.1 only, so any program on this computer connects without a user and nothing else can. Turn on **Authentication** in the instance's Config to give projects their own users and passwords; PenDevo then adds its own admin user, `pendevo_admin`. The dialog warns "Projects that connect without a user stop working; create users in Databases after saving."
- The first MongoDB instance downloads **MongoDB Shell** (`mongosh`, about 63 MB), which PenDevo uses to make databases and users and to stop MongoDB safely. Until it is there, the instance does not start and says "Click Start on {name} to download it (about 63 MB)." The first **Backup** or **Import** downloads **MongoDB Database Tools** (`mongodump` and `mongorestore`, about 46 MB).
- Backups are `<db>-<date>-<reason>.archive.gz` files. Import takes those, a plain `.archive` and a zipped `mongodump` folder, into any database name.
- **MongoDB Compass** is not part of PenDevo. Install it from [MongoDB's download page](https://www.mongodb.com/try/download/compass) (the **Get Compass** button), then **Open in Compass** opens it with the connection string.
- A database exists only while it holds a collection, so PenDevo adds an empty `_pendevo` collection to a new one.
- Laravel: **Copy ▾ › .env lines** on a database row gives the lines for `mongodb/laravel-mongodb`.

<a id="meilisearch"></a>
## Meilisearch

Databases › **+ Add instance** › Meilisearch adds a search instance of an installed Meilisearch build (install builds in [Components](components-services-settings.md); the newest release of the three newest lines is offered, the two older lines marked end of life).

![A Meilisearch instance with the master key on, and Restore asking before it replaces all data.](images/databases-meilisearch.png)

- **The master key is on by default.** PenDevo makes a random key, and every request needs it. Turn **Master key** off in Config only if you want any program on this PC to read and change every index; the strip then shows a "Master key off" chip. Turning it off keeps the key, so turning it on again brings the same key back. Projects without the key stop working: "Copy .env again after saving."
- **Laravel Scout.** Install `laravel/scout` and `meilisearch/meilisearch-php` with Composer, then press **Copy .env** on the strip (tooltip "Copies the lines for Laravel Scout with meilisearch/meilisearch-php:"). It gives `SCOUT_DRIVER=meilisearch`, `MEILISEARCH_HOST` and `MEILISEARCH_KEY`. `php artisan scout:import` fills the indexes. The [Scout](README.md#scout) entry in the glossary explains it.
- **Copy key** has two choices. "Master key" is for server code and the dashboard (`MEILISEARCH_KEY`); keep it out of front-end code. "Search key" can only search; it is for front-end code such as InstantSearch or `meilisearch-js`, and it may be public.
- **Open dashboard** opens Meilisearch's own search preview in the browser. It asks for the key once when the key is on.
- The **Indexes** card lists the indexes and their documents. It is read only: "Laravel Scout makes and fills the indexes (php artisan scout:import); browse and search them in the dashboard." With none: "No indexes yet. Laravel Scout makes them when you import or save a searchable model."
- **Backups are dumps.** **Backup** ("Makes a dump of every index") writes `dump-<date>-<reason>.dump`. **Restore from file…** picks a dump file. Restore on a row opens a red box: "All data in this instance will be replaced." and "Meilisearch restarts and imports {what}; indexes and documents added since then are lost." With **Back up first** ticked ("a dump of the data as it is now, so you can go back") PenDevo makes a dump first. Buttons: **Cancel** and **Replace all data**. Restore works on a stopped instance too and leaves it running. If the import fails, the old data is put back: you see "{name} was not restored. {message}". When it works: "Restored {name} from {dump}."
- A data folder opens only with its own version line (1.59 data needs a 1.59 build). A newer build of the same line, picked in Config, upgrades the data as it starts, and the older build can no longer open it. To move to a new line, add an instance with it, then **Backup** on the old one and **Restore from file…** on the new one.

| Message | When | How to get past it |
|---|---|---|
| {file} is not a Meilisearch dump. Nothing was restored; pick a .dump file made by Backup or by Meilisearch. | Another kind of file. | Pick a `.dump` file. |
| {name} holds {engine} {line} data, which {engine} {new_line} cannot open. Choose a {line} build, or add a new instance for {new_line}. | A build of another line. | Pick a build of the same line. |

<a id="mailpit"></a>
## Mailpit

[Mailpit](README.md#mailpit) is not a database. It catches mail that your projects send, so you can read it without sending anything to the internet. It lives on the Services page, with its own **Start**, **Open inbox** and **Start when PenDevo opens**. Its ports default to 1025 (SMTP) and 8025 (the inbox). Every PHP project's `php.ini` points `mail()` at it, so mail is caught only while Mailpit runs. See [Services](components-services-settings.md#mailpit) for the card and its settings.

| Message | When | How to get past it |
|---|---|---|
| Mailpit is not installed. Install it in Components. | Mailpit has no build. | Install it in [Components](components-services-settings.md). |
| Mailpit did not start. {error} | The start failed. | Read the error; a port in use is the usual cause. Change the ports in Settings. |

Mailpit is started with the Web proxy, before any instance: see the [start order](#start-order-on-a-slow-disk).
