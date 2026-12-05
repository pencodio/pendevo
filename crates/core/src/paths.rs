//! Where PenDevo keeps its files (spec: "Settings", "Data folder at run time").
//!
//! `<root>` is the folder that holds `pendevo.exe`, or `PENDEVO_HOME` when that is set.
//! When `<root>` cannot be written (Program Files, a read-only drive), PenDevo uses
//! `%LOCALAPPDATA%\PenDevo` instead.

use std::io;
use std::path::{Path, PathBuf};

/// The folders PenDevo uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
    data: PathBuf,
    www: PathBuf,
    /// `true` when `<root>` was not writable and `%LOCALAPPDATA%\PenDevo` is used instead.
    fallback: bool,
}

impl Paths {
    /// Finds `<root>` for this run: `PENDEVO_HOME`, else the exe's folder if writable, else
    /// `%LOCALAPPDATA%\PenDevo`.
    ///
    /// Returns the paths, or an error when no usable folder was found.
    pub fn resolve() -> io::Result<Paths> {
        if let Some(home) = std::env::var_os("PENDEVO_HOME") {
            return Ok(Paths::at(Path::new(&home)));
        }
        let exe = std::env::current_exe()?;
        Paths::resolve_for(exe.parent())
    }

    /// Finds `<root>` the way the app does, for an app in a given folder: `PENDEVO_HOME`, else
    /// that folder if writable, else `%LOCALAPPDATA%\PenDevo`. The `pendevo` command uses it
    /// to read the data folder of the app next to it without the app running.
    ///
    /// * `app_folder` - the folder that holds `pendevo.exe`, when known.
    ///
    /// Returns the paths, or an error when no usable folder was found.
    pub fn resolve_for(app_folder: Option<&Path>) -> io::Result<Paths> {
        if let Some(home) = std::env::var_os("PENDEVO_HOME") {
            return Ok(Paths::at(Path::new(&home)));
        }
        if let Some(folder) = app_folder
            && is_writable(folder)
        {
            return Ok(Paths::at(folder));
        }
        let local = match std::env::var_os("LOCALAPPDATA") {
            Some(local) => PathBuf::from(local),
            None => {
                return Err(io::Error::other(
                    "The PenDevo folder is not writable and LOCALAPPDATA is not set. Move pendevo.exe to a folder you can write to, such as D:\\PenDevo\\.",
                ));
            }
        };
        let mut paths = Paths::at(&local.join("PenDevo"));
        paths.fallback = true;
        Ok(paths)
    }

    /// Uses the given folder as `<root>`. Used by `resolve` and by tests.
    ///
    /// * `root` - the folder that holds (or would hold) `pendevo.exe`.
    ///
    /// Returns the paths below that folder.
    pub fn at(root: &Path) -> Paths {
        Paths {
            root: root.to_path_buf(),
            data: root.join("data"),
            www: root.join("www"),
            fallback: false,
        }
    }

    /// Returns `<root>`.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns `<data>`, where settings, components, config, logs and databases live.
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// Returns the default folder for new projects.
    pub fn www(&self) -> &Path {
        &self.www
    }

    /// Returns `true` when `%LOCALAPPDATA%\PenDevo` is used because `<root>` is not writable.
    pub fn is_fallback(&self) -> bool {
        self.fallback
    }

    /// Returns `<data>\bin`, where components are installed.
    pub fn bin(&self) -> PathBuf {
        self.data.join("bin")
    }

    /// Returns `<data>\path`, the folders the user's own terminals find on PATH (Terminal PATH).
    pub fn terminal_path(&self) -> PathBuf {
        self.data.join("path")
    }

    /// Returns `<data>\etc`, the generated config. Nothing else is kept there.
    pub fn etc(&self) -> PathBuf {
        self.data.join("etc")
    }

    /// Returns `<data>\logs`, which holds every log PenDevo and its services write.
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }

    /// Returns `<data>\run`, for PID files, temporary files and other runtime bookkeeping.
    pub fn run(&self) -> PathBuf {
        self.data.join("run")
    }

    /// Returns `<data>\downloads`, where unfinished downloads are kept until they are checked.
    pub fn downloads(&self) -> PathBuf {
        self.data.join("downloads")
    }

    /// Returns `<data>\backups`, which holds a folder of `.sql.gz` backups per instance.
    pub fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }

    /// Returns `<data>\backups\<instance>`.
    ///
    /// * `instance` - the instance name.
    pub fn instance_backups(&self, instance: &str) -> PathBuf {
        self.backups().join(instance)
    }

    /// Returns `<data>\logs\pendevo.log`, PenDevo's own log.
    pub fn app_log(&self) -> PathBuf {
        self.logs().join("pendevo.log")
    }

    /// Returns `<data>\etc\projects\<project>`, a project's generated config and override files.
    ///
    /// * `project` - the project name.
    pub fn project_etc(&self, project: &str) -> PathBuf {
        self.etc().join("projects").join(project)
    }

    /// Returns `<data>\logs\projects\<project>`.
    ///
    /// * `project` - the project name.
    pub fn project_logs(&self, project: &str) -> PathBuf {
        self.logs().join("projects").join(project)
    }

    /// Returns `<data>\run\projects\<project>`: PID files, temporary files and PHP sessions.
    ///
    /// * `project` - the project name.
    pub fn project_run(&self, project: &str) -> PathBuf {
        self.run().join("projects").join(project)
    }

    /// Returns `<data>\etc\instances\<instance>`, a database instance's generated config.
    ///
    /// * `instance` - the instance name.
    pub fn instance_etc(&self, instance: &str) -> PathBuf {
        self.etc().join("instances").join(instance)
    }

    /// Returns `<data>\logs\instances\<instance>`.
    ///
    /// * `instance` - the instance name.
    pub fn instance_logs(&self, instance: &str) -> PathBuf {
        self.logs().join("instances").join(instance)
    }

    /// Returns `<data>\certs`, the PenDevo root CA for local HTTPS.
    pub fn certs(&self) -> PathBuf {
        self.data.join("certs")
    }

    /// Returns `<data>\proxy\certs`, the project certificates and keys the Web proxy reads.
    pub fn proxy_certs(&self) -> PathBuf {
        self.proxy().join("certs")
    }

    /// Returns `<data>\proxy`, the Web proxy's config: `nginx.conf`, `sites` and `html`.
    pub fn proxy(&self) -> PathBuf {
        self.data.join("proxy")
    }

    /// Returns `<data>\logs\proxy`.
    pub fn proxy_logs(&self) -> PathBuf {
        self.logs().join("proxy")
    }

    /// Returns `<data>\run\proxy`, the proxy Nginx's prefix: its PID file and temporary files.
    pub fn proxy_run(&self) -> PathBuf {
        self.run().join("proxy")
    }

    /// Returns `<data>\cloudflared`: the Cloudflare login certificate, the named tunnel's
    /// credentials and config, and the home folder cloudflared runs with.
    pub fn cloudflared(&self) -> PathBuf {
        self.data.join("cloudflared")
    }

    /// Returns `<data>\logs\share`, one cloudflared log per shared project.
    pub fn share_logs(&self) -> PathBuf {
        self.logs().join("share")
    }

    /// Returns `<data>\mailpit`, which holds Mailpit's `mailpit.db`.
    pub fn mailpit(&self) -> PathBuf {
        self.data.join("mailpit")
    }

    /// Returns `<data>\logs\mailpit`.
    pub fn mailpit_logs(&self) -> PathBuf {
        self.logs().join("mailpit")
    }

    /// Returns `<data>\etc\adminer`, which holds the `php.ini` of Adminer's PHP server.
    pub fn adminer_etc(&self) -> PathBuf {
        self.etc().join("adminer")
    }

    /// Returns `<data>\run\adminer`: the `www` folder Adminer is served from and its sessions.
    pub fn adminer_run(&self) -> PathBuf {
        self.run().join("adminer")
    }

    /// Returns `<data>\logs\adminer`.
    pub fn adminer_logs(&self) -> PathBuf {
        self.logs().join("adminer")
    }

    /// Creates every folder that is missing. Called on every start.
    ///
    /// Returns an error naming the folder that could not be created.
    pub fn create_folders(&self) -> io::Result<()> {
        let folders = [
            self.data.clone(),
            self.bin(),
            self.etc(),
            self.logs(),
            self.run(),
            self.downloads(),
            self.data.join("projects"),
            self.data.join("databases"),
            self.backups(),
            self.proxy(),
            self.mailpit(),
            self.data.join("lib"),
            self.www.clone(),
        ];
        for folder in folders {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                return Err(io::Error::new(
                    error.kind(),
                    format!("Cannot create {}: {error}", folder.display()),
                ));
            }
        }
        Ok(())
    }
}

/// Returns a folder path in a form that compares like Windows compares paths: lowercase,
/// backslashes, without the `\\?\` prefix and a trailing backslash.
///
/// * `path` - the folder.
pub fn comparable(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let text = text.strip_prefix("\\\\?\\").unwrap_or(&text);
    text.trim_end_matches('\\').to_lowercase()
}

/// Returns whether a folder is another folder or lies below it, compared as Windows compares
/// paths.
///
/// * `folder` - the folder to check, such as the current folder of a terminal.
/// * `root` - the folder that may hold it, such as a project folder.
pub fn is_inside(folder: &Path, root: &Path) -> bool {
    let wanted = comparable(folder);
    let own = comparable(root);
    !own.is_empty() && (wanted == own || wanted.starts_with(&format!("{own}\\")))
}

/// Checks whether files can be created in a folder by writing and deleting a test file.
///
/// * `folder` - the folder to test.
///
/// Returns `true` when the test file could be written.
fn is_writable(folder: &Path) -> bool {
    let test_file = folder.join(".pendevo-write-test");
    if std::fs::write(&test_file, b"test").is_err() {
        return false;
    }
    let _ = std::fs::remove_file(&test_file);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_created_below_the_root() {
        let root = std::env::temp_dir().join(format!("pendevo-paths-{}", std::process::id()));
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        assert!(root.join("data").join("bin").is_dir());
        assert!(root.join("data").join("projects").is_dir());
        assert!(root.join("data").join("databases").is_dir());
        assert!(root.join("data").join("downloads").is_dir());
        assert!(!root.join("data").join("data").exists());
        assert!(root.join("www").is_dir());
        assert!(is_writable(&root));
        assert!(!paths.is_fallback());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn projects_and_instances_never_share_a_folder() {
        let paths = Paths::at(Path::new("D:\\PenDevo"));
        let data = Path::new("D:\\PenDevo\\data");
        assert_eq!(paths.project_etc("shop"), data.join("etc\\projects\\shop"));
        assert_eq!(
            paths.instance_etc("shop"),
            data.join("etc\\instances\\shop")
        );
        assert_eq!(
            paths.project_logs("shop"),
            data.join("logs\\projects\\shop")
        );
        assert_eq!(
            paths.instance_logs("shop"),
            data.join("logs\\instances\\shop")
        );
        assert_eq!(paths.project_run("shop"), data.join("run\\projects\\shop"));
        assert_eq!(paths.proxy_logs(), data.join("logs\\proxy"));
        assert_eq!(paths.mailpit_logs(), data.join("logs\\mailpit"));
        assert_eq!(paths.app_log(), data.join("logs\\pendevo.log"));
    }
}
