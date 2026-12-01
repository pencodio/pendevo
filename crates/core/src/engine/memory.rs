//! Memory of each running process tree, for the Services table (spec: Services → RAM). The
//! process list and the sizes are read at most every two seconds.

use std::collections::HashMap;
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::platform::windows::{ProcessEntry, process_list, process_memory};

/// How long one reading of the process list is used.
const REFRESH: Duration = Duration::from_secs(2);

/// One process as the tree search sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Node {
    pub pid: u32,
    pub parent: u32,
}

/// The process list and the tree sizes found in it.
#[derive(Debug, Default)]
pub(super) struct MemoryCache {
    taken: Option<Instant>,
    nodes: Vec<Node>,
    totals: HashMap<u32, Option<u64>>,
}

impl MemoryCache {
    /// Returns the memory of a process and everything it started, in bytes.
    ///
    /// * `pid` - the main process.
    ///
    /// Returns `None` when the process cannot be read.
    pub fn tree_bytes(&mut self, pid: u32) -> Option<u64> {
        let stale = match self.taken {
            Some(taken) => taken.elapsed() >= REFRESH,
            None => true,
        };
        if stale {
            self.nodes = read_nodes();
            self.totals.clear();
            self.taken = Some(Instant::now());
        }
        if let Some(found) = self.totals.get(&pid) {
            return *found;
        }
        let mut total: Option<u64> = None;
        for member in tree(pid, &self.nodes) {
            if let Some(bytes) = memory_of(member) {
                total = Some(total.unwrap_or(0) + bytes);
            }
        }
        self.totals.insert(pid, total);
        total
    }
}

/// Returns a process and all its descendants.
///
/// * `root` - the main process.
/// * `nodes` - every process with its parent.
///
/// Returns the PIDs, the root first.
pub(super) fn tree(root: u32, nodes: &[Node]) -> Vec<u32> {
    let mut found = vec![root];
    let mut index = 0;
    while index < found.len() {
        let parent = found[index];
        for node in nodes {
            // A PID that names itself as parent (System Idle) would loop.
            if node.parent == parent && node.pid != parent && !found.contains(&node.pid) {
                found.push(node.pid);
            }
        }
        index += 1;
    }
    found
}

/// Reads every process with its parent.
fn read_nodes() -> Vec<Node> {
    #[cfg(windows)]
    {
        let list: Vec<ProcessEntry> = process_list().unwrap_or_default();
        list.iter()
            .map(|entry| Node {
                pid: entry.pid,
                parent: entry.parent,
            })
            .collect()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Reads one process's memory.
fn memory_of(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    {
        process_memory(pid).ok()
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_holds_children_and_grandchildren_only() {
        let nodes = [
            Node { pid: 10, parent: 1 },
            Node {
                pid: 11,
                parent: 10,
            },
            Node {
                pid: 12,
                parent: 11,
            },
            Node { pid: 20, parent: 1 },
            Node { pid: 0, parent: 0 },
        ];
        assert_eq!(tree(10, &nodes), vec![10, 11, 12]);
        assert_eq!(tree(0, &nodes), vec![0]);
    }

    #[test]
    fn this_process_tree_has_memory() {
        let mut cache = MemoryCache::default();
        assert!(cache.tree_bytes(std::process::id()).unwrap() > 0);
    }
}
