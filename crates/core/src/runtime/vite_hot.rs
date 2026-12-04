//! Vite's `public/hot` file (design updates AG.5): Laravel's Vite plugin writes the dev
//! server's address there, and the page then loads its CSS and JS from that address. A file
//! left from a dev server that stopped makes the page look broken.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long the check waits for the dev server's address to answer.
pub const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);

/// Returns the `public/hot` file of a project.
///
/// * `folder` - the project folder.
pub fn hot_file(folder: &Path) -> PathBuf {
    folder.join("public").join("hot")
}

/// Reads the host and port of the address in a `public/hot` file, such as
/// `http://[::1]:5173`. A missing port is the scheme's default.
///
/// * `text` - the file's text.
///
/// Returns the host (without brackets) and the port, or `None` when the text is no address.
pub fn hot_address(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let (rest, default_port) = match text.strip_prefix("http://") {
        Some(rest) => (rest, 80),
        None => (text.strip_prefix("https://")?, 443),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port_text) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let port = match port_text {
        Some(port) => port.parse::<u16>().ok()?,
        None => default_port,
    };
    Some((host.to_owned(), port))
}

/// Returns whether something accepts a TCP connection on a host and port.
///
/// * `host` - the host name or IP address.
/// * `port` - the port.
/// * `timeout` - how long each address may take.
pub fn address_answers(host: &str, port: u16, timeout: Duration) -> bool {
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    for address in addresses {
        if TcpStream::connect_timeout(&address, timeout).is_ok() {
            return true;
        }
    }
    false
}

/// Returns whether a project has a `public/hot` file whose address does not answer: a dev
/// server that stopped left it. A file with no address counts as stale too, as the page
/// cannot load from it either. Connects over the network, so it runs on a worker thread.
///
/// * `folder` - the project folder.
/// * `timeout` - how long the connection may take.
pub fn is_stale(folder: &Path, timeout: Duration) -> bool {
    let Ok(text) = std::fs::read_to_string(hot_file(folder)) else {
        return false;
    };
    match hot_address(&text) {
        Some((host, port)) => !address_answers(&host, port, timeout),
        None => true,
    }
}

/// Deletes a project's `public/hot` file (Remove public/hot). Only a plain file inside the
/// project folder is deleted: a folder, a link, or a `public` folder that leads outside the
/// project is refused. A file that is already gone counts as done.
///
/// * `folder` - the project folder.
///
/// Returns nothing when the file is gone, or why it was not deleted.
pub fn remove_hot_file(folder: &Path) -> Result<(), String> {
    let path = hot_file(folder);
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
    };
    if !metadata.is_file() {
        return Err(format!(
            "{} is not a plain file, so PenDevo leaves it.",
            path.display()
        ));
    }
    let inside = match (std::fs::canonicalize(folder), std::fs::canonicalize(&path)) {
        (Ok(real_folder), Ok(real_path)) => real_path.starts_with(&real_folder),
        _ => false,
    };
    if !inside {
        return Err(format!(
            "{} is not inside the project folder, so PenDevo leaves it.",
            path.display()
        ));
    }
    std::fs::remove_file(&path)
        .map_err(|error| format!("Cannot remove {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-vite-hot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("public")).unwrap();
        folder
    }

    #[test]
    fn reads_the_address_vite_writes() {
        assert_eq!(
            hot_address("http://127.0.0.1:5173"),
            Some(("127.0.0.1".to_owned(), 5173))
        );
        assert_eq!(
            hot_address("http://[::1]:5173\n"),
            Some(("::1".to_owned(), 5173))
        );
        assert_eq!(
            hot_address("https://shop.test:5174/"),
            Some(("shop.test".to_owned(), 5174))
        );
        assert_eq!(
            hot_address("http://localhost"),
            Some(("localhost".to_owned(), 80))
        );
        assert_eq!(hot_address("garbage"), None);
        assert_eq!(hot_address("http://:5173"), None);
        assert_eq!(hot_address("http://localhost:port"), None);
    }

    #[test]
    fn a_hot_file_is_stale_only_when_its_address_does_not_answer() {
        let folder = temp_folder("stale");
        // No file: nothing to warn about.
        assert!(!is_stale(&folder, CONNECT_TIMEOUT));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::fs::write(hot_file(&folder), format!("http://127.0.0.1:{port}")).unwrap();
        assert!(!is_stale(&folder, CONNECT_TIMEOUT));

        drop(listener);
        assert!(is_stale(&folder, CONNECT_TIMEOUT));

        std::fs::write(hot_file(&folder), "not an address").unwrap();
        assert!(is_stale(&folder, CONNECT_TIMEOUT));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn remove_deletes_only_the_hot_file() {
        let folder = temp_folder("remove");
        std::fs::write(folder.join("public").join("index.php"), "<?php").unwrap();
        // Nothing to remove is fine.
        assert_eq!(remove_hot_file(&folder), Ok(()));

        std::fs::write(hot_file(&folder), "http://127.0.0.1:5173").unwrap();
        assert_eq!(remove_hot_file(&folder), Ok(()));
        assert!(!hot_file(&folder).exists());
        assert!(folder.join("public").join("index.php").is_file());

        // A folder named hot is not a file and stays.
        std::fs::create_dir_all(hot_file(&folder).join("inside")).unwrap();
        assert!(remove_hot_file(&folder).is_err());
        assert!(hot_file(&folder).join("inside").is_dir());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
