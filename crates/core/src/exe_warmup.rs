//! Warms the Windows file cache with the running exe (roadmap 42.6b).
//!
//! From an HDD after a cold start, each page's code is paged in from the disk the first time
//! it is drawn, one small random read at a time, and the tab freezes for a moment. Reading the
//! whole exe once in large sequential reads, in the background after the first frame, puts it
//! in the file cache, so later page-ins come from memory.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The size of one read: large and sequential, which an HDD serves fastest.
const READ_SIZE: usize = 2 * 1024 * 1024;

/// Starts one background thread that reads the running exe once, so Windows holds it in its
/// file cache and a page's first visit after a cold start from an HDD does not freeze.
/// Nothing waits for it, and an error only goes to the log at debug level. Call it once,
/// after the window's first frame.
pub fn start() {
    let started = std::thread::Builder::new()
        .name("exe warm-up".to_string())
        .spawn(warm_up_running_exe);
    if let Err(error) = started {
        tracing::debug!("exe warm-up: no thread: {error}");
    }
}

/// The thread's work: lower its own priority, then read the running exe.
fn warm_up_running_exe() {
    #[cfg(windows)]
    if let Err(error) = crate::platform::windows::run_this_thread_in_background() {
        tracing::debug!("exe warm-up: priority unchanged: {error}");
    }
    let result = std::env::current_exe().and_then(|exe: PathBuf| read_whole_file(&exe));
    match result {
        Ok(bytes) => tracing::debug!("exe warm-up: read {bytes} bytes"),
        Err(error) => tracing::debug!("exe warm-up: {error}"),
    }
}

/// Reads a file from start to end in large sequential reads and drops the bytes.
///
/// * `path` - the file.
///
/// Returns how many bytes were read.
pub fn read_whole_file(path: &Path) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; READ_SIZE];
    let mut total: u64 = 0;
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        total += read as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_byte_of_a_file_larger_than_one_read() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-exe-warmup-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("file.bin");
        let size = READ_SIZE * 2 + 123;
        std::fs::write(&path, vec![7u8; size]).unwrap();

        assert_eq!(read_whole_file(&path).unwrap(), size as u64);

        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let path = std::env::temp_dir().join("pendevo-exe-warmup-missing-file.bin");
        assert!(read_whole_file(&path).is_err());
    }
}
