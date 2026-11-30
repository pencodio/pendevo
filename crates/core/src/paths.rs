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
        if let Some(folder) = exe.parent()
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

    /// Returns `<data>\etc`, the generated config.
    pub fn etc(&self) -> PathBuf {
        self.data.join("etc")
    }

    /// Returns `<data>\logs`.
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }

    /// Returns `<data>\run`, for PID files and other runtime bookkeeping.
    pub fn run(&self) -> PathBuf {
        self.data.join("run")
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
            self.data.join("projects"),
            self.data.join("data"),
            self.data.join("backups"),
            self.data.join("proxy"),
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
        assert!(root.join("www").is_dir());
        assert!(is_writable(&root));
        assert!(!paths.is_fallback());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
