//! The environment block of a service (spec: "Explicit environment block").
//!
//! Each service gets its own complete block, built from PenDevo's environment with the
//! service's own folders first on `PATH` and its own variables. PenDevo's environment is
//! never changed.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// Variables taken out of PenDevo's own environment, because a value left over from the
/// user's system would point a service at the wrong config or runtime.
const NOT_INHERITED: [&str; 6] = [
    "PHPRC",
    "PHP_INI_SCAN_DIR",
    "NODE_OPTIONS",
    "NPM_CONFIG_PREFIX",
    "PORT",
    "PHP_FCGI_CHILDREN",
];

/// A set of environment variables. Names are compared without case, as on Windows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    /// Upper-case name to (name as written, value).
    variables: BTreeMap<String, (OsString, OsString)>,
}

impl Environment {
    /// Starts from PenDevo's own environment, without the variables in [`NOT_INHERITED`].
    pub fn from_system() -> Environment {
        let mut environment = Environment::default();
        for (name, value) in std::env::vars_os() {
            let key = name.to_string_lossy().to_uppercase();
            if NOT_INHERITED.contains(&key.as_str()) {
                continue;
            }
            environment.variables.insert(key, (name, value));
        }
        environment
    }

    /// Sets a variable, replacing any value it had.
    ///
    /// * `name` - the variable.
    /// * `value` - its value.
    pub fn set(&mut self, name: &str, value: impl Into<OsString>) {
        self.variables
            .insert(name.to_uppercase(), (OsString::from(name), value.into()));
    }

    /// Returns a variable's value.
    ///
    /// * `name` - the variable, in any case.
    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.variables
            .get(&name.to_uppercase())
            .map(|(_, value)| value.as_os_str())
    }

    /// Removes a variable.
    ///
    /// * `name` - the variable, in any case.
    pub fn remove(&mut self, name: &str) {
        self.variables.remove(&name.to_uppercase());
    }

    /// Removes every variable whose name starts with `prefix`, in any case.
    ///
    /// * `prefix` - the start of the names, such as `MEILI_`.
    pub fn remove_starting_with(&mut self, prefix: &str) {
        let prefix = prefix.to_uppercase();
        self.variables.retain(|name, _| !name.starts_with(&prefix));
    }

    /// Puts folders at the front of `PATH`, in the given order.
    ///
    /// * `folders` - the folders, the first one searched first.
    pub fn prepend_path(&mut self, folders: &[PathBuf]) {
        let mut path = OsString::new();
        for folder in folders {
            path.push(folder.as_os_str());
            path.push(";");
        }
        if let Some(existing) = self.get("PATH") {
            path.push(existing);
        }
        let name = match self.variables.get("PATH") {
            Some((name, _)) => name.clone(),
            None => OsString::from("Path"),
        };
        self.variables.insert("PATH".to_owned(), (name, path));
    }

    /// Sets every variable of a project (its Environment tab).
    ///
    /// * `variables` - name to value.
    pub fn extend(&mut self, variables: &BTreeMap<String, String>) {
        for (name, value) in variables {
            self.set(name, value);
        }
    }

    /// Returns the block as name and value pairs, ready for `SpawnRequest`.
    pub fn to_list(&self) -> Vec<(OsString, OsString)> {
        let mut list = Vec::new();
        for (name, value) in self.variables.values() {
            list.push((name.clone(), value.clone()));
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_ignore_case_and_path_gets_folders_in_front() {
        let mut environment = Environment::default();
        environment.set("Path", "C:\\Windows");
        environment.set("PORT", "1");
        environment.set("port", "3000");
        environment.prepend_path(&[PathBuf::from("D:\\php"), PathBuf::from("D:\\tools")]);
        assert_eq!(environment.get("port"), Some(OsStr::new("3000")));
        assert_eq!(
            environment.get("PATH"),
            Some(OsStr::new("D:\\php;D:\\tools;C:\\Windows"))
        );
        let list = environment.to_list();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|(name, _)| name == "Path"));
    }

    #[test]
    fn variables_go_by_the_start_of_their_name() {
        let mut environment = Environment::default();
        environment.set("MEILI_MASTER_KEY", "x");
        environment.set("meili_env", "production");
        environment.set("MEILISEARCH_HOST", "kept");
        environment.remove_starting_with("Meili_");
        assert_eq!(environment.to_list().len(), 1);
        assert_eq!(
            environment.get("MEILISEARCH_HOST"),
            Some(OsStr::new("kept"))
        );
    }

    #[test]
    fn leftover_runtime_variables_are_not_inherited() {
        let environment = Environment::from_system();
        assert!(environment.get("PHPRC").is_none());
        assert!(environment.get("NODE_OPTIONS").is_none());
        assert!(environment.get("PATH").is_some());
    }
}
