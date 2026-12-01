//! Dev servers started from a terminal (spec: "Running in a terminal", "Wrong port
//! warning", "Stop… for a terminal process"): which listening process belongs to a project
//! PenDevo is not running, and which processes to end on Stop…. PenDevo only reads the
//! socket table and the process list; it never attaches to these processes.

use std::path::{Path, PathBuf};

use crate::platform::windows::{Listener, ProcessEntry};

/// How many parents are followed before giving up (a PID loop after reuse).
const MAX_PARENT_STEPS: usize = 64;

/// A listening process that belongs to a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub pid: u32,
    /// The program's file name, such as `node.exe`.
    pub image: String,
    pub port: u16,
}

/// What a project needs for the check.
#[derive(Debug, Clone)]
pub struct Owner<'a> {
    /// The project's app port.
    pub port: u16,
    /// The code folder.
    pub folder: &'a Path,
    /// The runtime folder (`bin\node\<version>` or `bin\bun\<version>`).
    pub runtime: &'a Path,
    /// Shells PenDevo opened for this project.
    pub terminals: &'a [u32],
}

/// Returns whether a path is inside a folder, ignoring case as Windows does.
///
/// * `path` - the path.
/// * `folder` - the folder.
pub fn is_inside(path: &Path, folder: &Path) -> bool {
    if folder.as_os_str().is_empty() {
        return false;
    }
    let path = path.to_string_lossy().to_lowercase().replace('/', "\\");
    let mut folder = folder.to_string_lossy().to_lowercase().replace('/', "\\");
    if !folder.ends_with('\\') {
        folder.push('\\');
    }
    path.starts_with(&folder)
}

/// Returns whether a process or one of its parents is one of the given processes.
///
/// * `pid` - the process.
/// * `targets` - the processes looked for.
/// * `processes` - the process list.
pub fn reaches(pid: u32, targets: &[u32], processes: &[ProcessEntry]) -> bool {
    let mut current = pid;
    for _ in 0..MAX_PARENT_STEPS {
        if targets.contains(&current) {
            return true;
        }
        let Some(entry) = processes.iter().find(|entry| entry.pid == current) else {
            return false;
        };
        if entry.parent == 0 || entry.parent == current {
            return false;
        }
        current = entry.parent;
    }
    false
}

/// Returns a process's file name from the list, or "process".
fn image_of(pid: u32, processes: &[ProcessEntry]) -> String {
    match processes.iter().find(|entry| entry.pid == pid) {
        Some(entry) => entry.image.clone(),
        None => "process".to_owned(),
    }
}

/// Finds the process that serves a project's app port from outside PenDevo: its program is
/// in the project's runtime or code folder, or it was started from a terminal PenDevo opened
/// for the project.
///
/// * `owner` - the project.
/// * `listeners` - the listening sockets.
/// * `processes` - the process list.
/// * `image_path` - reads a process's program path.
///
/// Returns the process, or `None` when nothing that belongs listens there.
pub fn find_on_port(
    owner: &Owner,
    listeners: &[Listener],
    processes: &[ProcessEntry],
    image_path: &dyn Fn(u32) -> Option<PathBuf>,
) -> Option<Found> {
    for listener in listeners {
        if listener.port != owner.port || listener.pid == 0 {
            continue;
        }
        let from_terminal = reaches(listener.pid, owner.terminals, processes);
        let from_folders = match image_path(listener.pid) {
            Some(path) => is_inside(&path, owner.runtime) || is_inside(&path, owner.folder),
            None => false,
        };
        if from_terminal || from_folders {
            return Some(Found {
                pid: listener.pid,
                image: image_of(listener.pid, processes),
                port: listener.port,
            });
        }
    }
    None
}

/// Finds a process started from one of the project's terminals that listens on another port
/// than the project's (Vite on 5173, for example).
///
/// * `owner` - the project.
/// * `listeners` - the listening sockets.
/// * `processes` - the process list.
/// * `taken` - ports of other projects and services, which are not reported.
///
/// Returns the process and its port, or `None`.
pub fn find_wrong_port(
    owner: &Owner,
    listeners: &[Listener],
    processes: &[ProcessEntry],
    taken: &[u16],
) -> Option<Found> {
    if owner.terminals.is_empty() {
        return None;
    }
    for listener in listeners {
        if listener.port == owner.port || taken.contains(&listener.port) || listener.pid == 0 {
            continue;
        }
        if owner.terminals.contains(&listener.pid) {
            continue;
        }
        if reaches(listener.pid, owner.terminals, processes) {
            return Some(Found {
                pid: listener.pid,
                image: image_of(listener.pid, processes),
                port: listener.port,
            });
        }
    }
    None
}

/// Lists what Stop… ends: the process and every process below it, children first. The
/// shell above it is never included.
///
/// * `pid` - the listening process.
/// * `processes` - the process list.
pub fn tree_to_stop(pid: u32, processes: &[ProcessEntry]) -> Vec<u32> {
    let mut order = Vec::new();
    let mut pending = vec![pid];
    while let Some(current) = pending.pop() {
        if order.contains(&current) {
            continue;
        }
        order.push(current);
        for entry in processes {
            if entry.parent == current && entry.pid != current && entry.pid != 0 {
                pending.push(entry.pid);
            }
        }
    }
    order.reverse();
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, parent: u32, image: &str) -> ProcessEntry {
        ProcessEntry {
            pid,
            parent,
            image: image.to_owned(),
        }
    }

    fn processes() -> Vec<ProcessEntry> {
        vec![
            process(100, 4, "explorer.exe"),
            // A terminal PenDevo opened, running npm, which runs node.
            process(200, 100, "pwsh.exe"),
            process(210, 200, "cmd.exe"),
            process(220, 210, "node.exe"),
            process(230, 220, "esbuild.exe"),
            // Another program on its own.
            process(300, 100, "httpd.exe"),
        ]
    }

    #[test]
    fn a_listener_from_the_projects_terminal_belongs_to_it() {
        let list = processes();
        let owner = Owner {
            port: 3004,
            folder: Path::new("D:\\www\\bun-api"),
            runtime: Path::new("D:\\PenDevo\\data\\bin\\bun\\1.3.2"),
            terminals: &[200],
        };
        let listeners = [
            Listener {
                port: 3004,
                pid: 220,
            },
            Listener {
                port: 8080,
                pid: 300,
            },
        ];
        let found = find_on_port(&owner, &listeners, &list, &|_| None).unwrap();
        assert_eq!(found.pid, 220);
        assert_eq!(found.image, "node.exe");

        // Someone else on the port is not the project's.
        let other = [Listener {
            port: 3004,
            pid: 300,
        }];
        let path = |_: u32| Some(PathBuf::from("C:\\Apache\\bin\\httpd.exe"));
        assert!(find_on_port(&owner, &other, &list, &path).is_none());

        // A program from the project's runtime folder belongs, even without a terminal.
        let no_terminal = Owner {
            terminals: &[],
            ..owner.clone()
        };
        let bun = |_: u32| Some(PathBuf::from("d:/pendevo/data/bin/bun/1.3.2/bun.exe"));
        assert!(find_on_port(&no_terminal, &other, &list, &bun).is_some());
    }

    #[test]
    fn a_dev_server_on_another_port_is_reported() {
        let list = processes();
        let owner = Owner {
            port: 3005,
            folder: Path::new("D:\\www\\vite-lab"),
            runtime: Path::new("D:\\bin\\node\\24.11.0"),
            terminals: &[200],
        };
        let listeners = [
            Listener {
                port: 5173,
                pid: 220,
            },
            Listener {
                port: 8080,
                pid: 300,
            },
        ];
        let found = find_wrong_port(&owner, &listeners, &list, &[]).unwrap();
        assert_eq!(found.port, 5173);
        assert!(find_wrong_port(&owner, &listeners, &list, &[5173]).is_none());
    }

    #[test]
    fn stop_ends_the_tree_below_the_listener_but_not_the_shell() {
        let order = tree_to_stop(220, &processes());
        assert_eq!(order, vec![230, 220]);
    }

    #[test]
    fn paths_compare_without_case() {
        assert!(is_inside(
            Path::new("D:\\PenDevo\\Data\\bin\\node.exe"),
            Path::new("d:\\pendevo\\data")
        ));
        assert!(!is_inside(
            Path::new("D:\\PenDevo2\\node.exe"),
            Path::new("D:\\PenDevo")
        ));
    }
}
