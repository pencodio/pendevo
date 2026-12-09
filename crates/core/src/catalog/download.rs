//! HTTPS downloads (spec: "Downloads look like what they are").
//!
//! Only called after the user pressed Install or Check for new versions, and only from worker
//! threads: every call blocks. A file download runs its network part on a helper thread, so a
//! Cancel stops it within a fraction of a second at any stage: connecting, waiting for the
//! first byte or reading. A server that sends nothing for [`STALL_TIMEOUT`] fails the download.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

/// The largest text response accepted (version lists).
const TEXT_LIMIT: u64 = 16 * 1024 * 1024;

/// How long resolving the server's name may take.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long connecting may take, the proxy and the TLS handshake included.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the server may take to answer with its headers.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

/// A download fails when the server sends nothing for this long.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(30);

/// How often a download looks at its cancel flag.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// The size of one piece read from the network.
const PIECE_SIZE: usize = 256 * 1024;

/// The largest file a download may write when its size is not known in advance (security
/// review L19). The largest build PenDevo installs is about 1 GB.
pub const DEFAULT_DOWNLOAD_LIMIT: u64 = 4 * 1024 * 1024 * 1024;

/// What a download may be larger than the size the catalog gives, since some sources give
/// it only roughly ("33.74MB" for PHP): a twentieth of it, plus this.
const SIZE_SLACK: u64 = 1024 * 1024;

/// A download that failed.
#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("{url} is not an HTTPS address; PenDevo only downloads over HTTPS.")]
    NotHttps { url: String },
    #[error("{url} answered with HTTP {status}. Try again later, or check for new versions.")]
    Status { url: String, status: u16 },
    #[error("Cannot download {url}: {message}. Check the internet connection and try again.")]
    Network { url: String, message: String },
    #[error(
        "Cannot download {url}: the server sent nothing for {seconds} seconds. Check the internet connection and try again."
    )]
    Stalled { url: String, seconds: u64 },
    #[error(
        "The HTTP proxy for downloads ({proxy}) is not a valid address. Fix it in Settings › Ports and network."
    )]
    BadProxy { proxy: String },
    #[error(
        "{url} sent more than the expected {limit_text}, so the download was stopped and deleted. Try again later, or check for new versions."
    )]
    TooLarge {
        url: String,
        limit: u64,
        /// The limit for people, such as "35.4 MB".
        limit_text: String,
    },
    #[error("Cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("The download was cancelled.")]
    Cancelled,
}

/// Looks up a server's addresses as Windows does, then tries the IPv4 ones first.
///
/// On a network without a working IPv6 route, Windows still lists a server's IPv6 address
/// first, and connecting to it hangs until the connect timeout runs out before IPv4 is tried
/// (roadmap 22.9: windows.php.net and downloads.php.net cost about 13 s each that way). An
/// IPv4 address that cannot be reached fails at once, so IPv6-only networks lose nothing.
#[derive(Debug, Default)]
struct Ipv4FirstResolver {
    system: ureq::unversioned::resolver::DefaultResolver,
}

impl ureq::unversioned::resolver::Resolver for Ipv4FirstResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.system.resolve(uri, config, timeout)?;
        // A stable sort keeps Windows' order within each family.
        addresses.sort_by_key(|address| address.is_ipv6());
        Ok(addresses)
    }
}

/// Downloads files and version lists over HTTPS.
#[derive(Debug, Clone)]
pub struct Downloader {
    agent: ureq::Agent,
    /// The proxy text when it could not be read; every download then fails with it.
    bad_proxy: Option<String>,
    /// The proxy text, kept to build the agent again with another stall timeout.
    proxy: String,
    /// A download fails when the server sends nothing for this long.
    stall: Duration,
    /// Unit tests talk plain HTTP to a local server.
    #[cfg(test)]
    allow_http: bool,
}

impl Default for Downloader {
    fn default() -> Downloader {
        Downloader::new()
    }
}

impl Downloader {
    /// Creates a downloader that connects directly and refuses plain HTTP, also on redirects.
    pub fn new() -> Downloader {
        Downloader::with_proxy("")
    }

    /// Creates a downloader that goes through an HTTP proxy (Settings › Ports and network).
    ///
    /// * `proxy` - the proxy, such as `http://127.0.0.1:8080`; empty to connect directly.
    ///   A proxy that cannot be read makes every download fail with a message saying so.
    ///
    /// Returns the downloader.
    pub fn with_proxy(proxy: &str) -> Downloader {
        Downloader::build(proxy.trim(), STALL_TIMEOUT, false)
    }

    /// Returns the same downloader with another stall timeout, for tests.
    ///
    /// * `stall` - a download fails when the server sends nothing for this long.
    pub fn with_stall_timeout(&self, stall: Duration) -> Downloader {
        #[cfg(test)]
        let allow_http = self.allow_http;
        #[cfg(not(test))]
        let allow_http = false;
        Downloader::build(&self.proxy, stall, allow_http)
    }

    /// Builds the HTTP agent.
    ///
    /// * `proxy` - the proxy, empty to connect directly.
    /// * `stall` - the longest wait for any byte.
    /// * `allow_http` - only unit tests pass true.
    fn build(proxy: &str, stall: Duration, allow_http: bool) -> Downloader {
        let mut bad_proxy = None;
        let proxy_config = if proxy.is_empty() {
            None
        } else {
            match ureq::Proxy::new(proxy) {
                Ok(parsed) => Some(parsed),
                Err(_) => {
                    bad_proxy = Some(proxy.to_owned());
                    None
                }
            }
        };
        let config = ureq::Agent::config_builder()
            // The self-update test's release server is plain HTTP on 127.0.0.1
            // (`release-test` builds only; `check_address` still refuses everything else).
            .https_only(!allow_http && !cfg!(feature = "release-test"))
            .http_status_as_error(false)
            .proxy(proxy_config)
            .timeout_resolve(Some(RESOLVE_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .timeout_per_read(Some(stall))
            .timeout_per_write(Some(stall))
            .user_agent(format!("PenDevo/{}", crate::VERSION))
            .build();
        #[cfg(not(test))]
        let _ = allow_http;
        Downloader {
            agent: ureq::Agent::with_parts(
                config,
                ureq::unversioned::transport::DefaultConnector::new(),
                Ipv4FirstResolver::default(),
            ),
            bad_proxy,
            proxy: proxy.to_owned(),
            stall,
            #[cfg(test)]
            allow_http,
        }
    }

    /// Creates a downloader that also accepts plain HTTP, for unit tests with a local server.
    #[cfg(test)]
    pub(crate) fn allowing_http() -> Downloader {
        Downloader::build("", STALL_TIMEOUT, true)
    }

    /// Rejects anything that is not an HTTPS address (unit tests also allow HTTP).
    ///
    /// * `url` - the address.
    fn check_address(&self, url: &str) -> Result<(), DownloadError> {
        #[cfg(feature = "release-test")]
        if url.starts_with("http://127.0.0.1:") {
            return Ok(());
        }
        #[cfg(test)]
        if self.allow_http && url.starts_with("http://") {
            return Ok(());
        }
        check_https(url)
    }

    /// Downloads a small text document, such as a version list.
    ///
    /// * `url` - the HTTPS address.
    ///
    /// Returns the text.
    pub fn get_text(&self, url: &str) -> Result<String, DownloadError> {
        self.check_address(url)?;
        // Pages are read once, so their connection is not kept: xdebug.org's historical page
        // leaves extra bytes behind, which broke the next request on a reused connection.
        let mut response = self.call(url, true)?;
        let result = response
            .body_mut()
            .with_config()
            .limit(TEXT_LIMIT)
            .read_to_string();
        match result {
            Ok(text) => Ok(text),
            Err(error) => Err(self.network_error(url, &error)),
        }
    }

    /// Downloads a small text document like [`Downloader::get_text`], but gives up as soon
    /// as `cancel` is set, even while the server is silent. The request runs on a helper
    /// thread that is left to end on its own after a Cancel.
    ///
    /// * `url` - the HTTPS address.
    /// * `cancel` - set to `true` to stop.
    ///
    /// Returns the text, or Cancelled.
    pub fn get_text_unless_cancelled(
        &self,
        url: &str,
        cancel: &AtomicBool,
    ) -> Result<String, DownloadError> {
        self.get_text_with_limit(url, cancel, None)
    }

    /// Downloads a small text document like [`Downloader::get_text_unless_cancelled`], and
    /// gives up when the whole request takes longer than `limit`.
    ///
    /// * `url` - the HTTPS address.
    /// * `cancel` - set to `true` to stop.
    /// * `limit` - the longest the request may take in all.
    ///
    /// Returns the text, Cancelled, or a Network error when the limit passed.
    pub fn get_text_unless_cancelled_within(
        &self,
        url: &str,
        cancel: &AtomicBool,
        limit: Duration,
    ) -> Result<String, DownloadError> {
        self.get_text_with_limit(url, cancel, Some(limit))
    }

    /// The body of the cancellable text downloads.
    ///
    /// * `url` - the HTTPS address.
    /// * `cancel` - set to `true` to stop.
    /// * `limit` - the longest the request may take in all, if there is a limit.
    fn get_text_with_limit(
        &self,
        url: &str,
        cancel: &AtomicBool,
        limit: Option<Duration>,
    ) -> Result<String, DownloadError> {
        self.check_address(url)?;
        if cancel.load(Ordering::SeqCst) {
            return Err(DownloadError::Cancelled);
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let fetcher = self.clone();
        let address = url.to_owned();
        std::thread::Builder::new()
            .name("get-text".to_owned())
            .spawn(move || {
                let _ = sender.send(fetcher.get_text(&address));
            })
            .map_err(|error| DownloadError::Network {
                url: url.to_owned(),
                message: error.to_string(),
            })?;
        let started = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(limit) = limit
                        && started.elapsed() >= limit
                    {
                        return Err(DownloadError::Network {
                            url: url.to_owned(),
                            message: format!("no answer within {} seconds", limit.as_secs()),
                        });
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(DownloadError::Network {
                        url: url.to_owned(),
                        message: "the request stopped unexpectedly".to_owned(),
                    });
                }
            }
        }
    }

    /// Downloads a file of unknown size, trying each address in turn until one answers. It
    /// stops at [`DEFAULT_DOWNLOAD_LIMIT`]; use [`Downloader::download_at_most`] when the size
    /// is known.
    ///
    /// * `urls` - the addresses, all HTTPS.
    /// * `destination` - the file to write. It is replaced if it exists.
    /// * `progress` - called with the bytes done and the total, when the server sends it.
    /// * `cancel` - set to `true` to stop; the partial file is deleted.
    ///
    /// Returns nothing on success.
    pub fn download(
        &self,
        urls: &[String],
        destination: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        self.download_at_most(urls, destination, DEFAULT_DOWNLOAD_LIMIT, progress, cancel)
    }

    /// Downloads a file like [`Downloader::download`], but fails with TooLarge as soon as the
    /// server announces or sends more than `limit` bytes (security review L19); the partial
    /// file is deleted.
    ///
    /// * `urls` - the addresses, all HTTPS.
    /// * `destination` - the file to write. It is replaced if it exists.
    /// * `limit` - the most bytes the file may have; see [`size_limit`].
    /// * `progress` - called with the bytes done and the total, when the server sends it.
    /// * `cancel` - set to `true` to stop; the partial file is deleted.
    ///
    /// Returns nothing on success.
    pub fn download_at_most(
        &self,
        urls: &[String],
        destination: &Path,
        limit: u64,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        for url in urls {
            self.check_address(url)?;
        }
        let mut last_error = DownloadError::Network {
            url: String::new(),
            message: "no download address".to_owned(),
        };
        for url in urls {
            match self.download_one(url, destination, limit, progress, cancel) {
                Ok(()) => return Ok(()),
                Err(DownloadError::Cancelled) => {
                    let _ = std::fs::remove_file(destination);
                    return Err(DownloadError::Cancelled);
                }
                Err(error) => {
                    let _ = std::fs::remove_file(destination);
                    last_error = error;
                }
            }
        }
        Err(last_error)
    }

    /// Downloads one address into the destination file.
    ///
    /// The request and the reads run on a helper thread that hands over the pieces, so this
    /// thread can look at `cancel` while the network is silent. After a Cancel the helper is
    /// left to end on its own: its next piece finds nobody listening, and a silent server
    /// ends it after the stall timeout.
    ///
    /// * `url` - the address.
    /// * `destination` - the file to write.
    /// * `limit` - the most bytes the file may have.
    /// * `progress` - called with the bytes done and the total.
    /// * `cancel` - set to `true` to stop.
    fn download_one(
        &self,
        url: &str,
        destination: &Path,
        limit: u64,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        let (sender, receiver) = std::sync::mpsc::sync_channel(4);
        let fetcher = self.clone();
        let address = url.to_owned();
        std::thread::Builder::new()
            .name("download".to_owned())
            .spawn(move || fetcher.fetch(&address, &sender))
            .map_err(|error| DownloadError::Network {
                url: url.to_owned(),
                message: error.to_string(),
            })?;
        let total = match self.next_piece(url, &receiver, cancel)? {
            Piece::Started(total) => total,
            Piece::Failed(error) => return Err(error),
            Piece::Bytes(_) | Piece::End => None,
        };
        if total.is_some_and(|total| total > limit) {
            return Err(too_large(url, limit));
        }
        let mut file = match std::fs::File::create(destination) {
            Ok(file) => file,
            Err(source) => {
                return Err(DownloadError::Write {
                    path: destination.to_path_buf(),
                    source,
                });
            }
        };
        let mut done: u64 = 0;
        progress(0, total);
        loop {
            let bytes = match self.next_piece(url, &receiver, cancel)? {
                Piece::Bytes(bytes) => bytes,
                Piece::End => break,
                Piece::Failed(error) => return Err(error),
                Piece::Started(_) => continue,
            };
            if done + bytes.len() as u64 > limit {
                return Err(too_large(url, limit));
            }
            if let Err(source) = file.write_all(&bytes) {
                return Err(DownloadError::Write {
                    path: destination.to_path_buf(),
                    source,
                });
            }
            done += bytes.len() as u64;
            progress(done, total);
        }
        if let Some(expected) = total
            && done != expected
        {
            return Err(DownloadError::Network {
                url: url.to_owned(),
                message: format!("the connection ended after {done} of {expected} bytes"),
            });
        }
        if let Err(source) = file.sync_all() {
            return Err(DownloadError::Write {
                path: destination.to_path_buf(),
                source,
            });
        }
        Ok(())
    }

    /// Waits for the helper thread's next piece, looking at `cancel` meanwhile.
    ///
    /// * `url` - the address, for the errors.
    /// * `receiver` - the helper thread's pieces.
    /// * `cancel` - set to `true` to stop.
    ///
    /// Returns the piece, or Cancelled, or an error when the helper went silent for longer
    /// than any of its own timeouts allow.
    fn next_piece(
        &self,
        url: &str,
        receiver: &Receiver<Piece>,
        cancel: &AtomicBool,
    ) -> Result<Piece, DownloadError> {
        // The helper's own timeouts end every wait sooner; this only guards against a wait
        // that none of them covers.
        let limit = RESOLVE_TIMEOUT + CONNECT_TIMEOUT + RESPONSE_TIMEOUT + self.stall;
        let waiting = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok(piece) => return Ok(piece),
                Err(RecvTimeoutError::Timeout) => {
                    if waiting.elapsed() > limit {
                        return Err(DownloadError::Stalled {
                            url: url.to_owned(),
                            seconds: limit.as_secs(),
                        });
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(DownloadError::Network {
                        url: url.to_owned(),
                        message: "the download stopped unexpectedly".to_owned(),
                    });
                }
            }
        }
    }

    /// Sends the request and hands over the answer in pieces; runs on the helper thread.
    ///
    /// * `url` - the address.
    /// * `sender` - where the pieces go; once nobody listens, the helper stops.
    fn fetch(&self, url: &str, sender: &SyncSender<Piece>) {
        let response = match self.call(url, false) {
            Ok(response) => response,
            Err(error) => {
                let _ = sender.send(Piece::Failed(error));
                return;
            }
        };
        let total = response.body().content_length();
        if sender.send(Piece::Started(total)).is_err() {
            return;
        }
        let mut reader = response.into_body().into_reader();
        let mut buffer = vec![0u8; PIECE_SIZE];
        loop {
            let piece = match reader.read(&mut buffer) {
                Ok(0) => Piece::End,
                Ok(read) => Piece::Bytes(buffer[..read].to_vec()),
                Err(error) => Piece::Failed(self.read_error(url, &error)),
            };
            let last = !matches!(piece, Piece::Bytes(_));
            if sender.send(piece).is_err() || last {
                return;
            }
        }
    }

    /// Turns a failed read of the answer into a download error.
    ///
    /// * `url` - the address.
    /// * `error` - the read error.
    fn read_error(&self, url: &str, error: &std::io::Error) -> DownloadError {
        let inner = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<ureq::Error>());
        if let Some(inner) = inner {
            return self.network_error(url, inner);
        }
        if error.kind() == std::io::ErrorKind::TimedOut {
            return self.stalled(url);
        }
        DownloadError::Network {
            url: url.to_owned(),
            message: error.to_string(),
        }
    }

    /// Turns a ureq error into a download error with a clear message for the timeouts.
    ///
    /// * `url` - the address.
    /// * `error` - the error.
    fn network_error(&self, url: &str, error: &ureq::Error) -> DownloadError {
        let message = match error {
            ureq::Error::Timeout(ureq::Timeout::PerRead | ureq::Timeout::PerWrite) => {
                return self.stalled(url);
            }
            ureq::Error::Timeout(ureq::Timeout::Resolve) => format!(
                "the server's name was not found within {} seconds",
                RESOLVE_TIMEOUT.as_secs()
            ),
            ureq::Error::Timeout(ureq::Timeout::Connect) => {
                format!("no connection within {} seconds", CONNECT_TIMEOUT.as_secs())
            }
            ureq::Error::Timeout(ureq::Timeout::RecvResponse) => format!(
                "the server did not answer within {} seconds",
                RESPONSE_TIMEOUT.as_secs()
            ),
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => {
                return self.stalled(url);
            }
            other => other.to_string(),
        };
        DownloadError::Network {
            url: url.to_owned(),
            message,
        }
    }

    /// Returns the error of a server that went silent.
    ///
    /// * `url` - the address.
    fn stalled(&self, url: &str) -> DownloadError {
        DownloadError::Stalled {
            url: url.to_owned(),
            seconds: self.stall.as_secs().max(1),
        }
    }

    /// Sends a GET request and turns anything but HTTP 200 into an error.
    fn call(
        &self,
        url: &str,
        close: bool,
    ) -> Result<ureq::http::Response<ureq::Body>, DownloadError> {
        if let Some(proxy) = &self.bad_proxy {
            return Err(DownloadError::BadProxy {
                proxy: proxy.clone(),
            });
        }
        let mut request = self.agent.get(url);
        if close {
            request = request.header("Connection", "close");
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(error) => return Err(self.network_error(url, &error)),
        };
        let status = response.status().as_u16();
        if status != 200 {
            return Err(DownloadError::Status {
                url: url.to_owned(),
                status,
            });
        }
        Ok(response)
    }
}

/// What the helper thread of a file download hands over.
enum Piece {
    /// The server answered 200; the total size when it sent one.
    Started(Option<u64>),
    /// The next bytes of the file.
    Bytes(Vec<u8>),
    /// The whole file was read.
    End,
    /// The request or a read failed.
    Failed(DownloadError),
}

/// Returns the most bytes a download may have: its known size with a little room, since some
/// sources give the size only roughly, or [`DEFAULT_DOWNLOAD_LIMIT`] when it is not known.
///
/// * `known` - the size the catalog or the release gives, if any.
pub fn size_limit(known: Option<u64>) -> u64 {
    match known {
        Some(size) => size.saturating_add(size / 20).saturating_add(SIZE_SLACK),
        None => DEFAULT_DOWNLOAD_LIMIT,
    }
}

/// Returns a size in bytes for people: "35.4 MB", "4.0 GB" (1 MB is 1024 * 1024 bytes).
///
/// * `bytes` - the size.
pub fn size_text(bytes: u64) -> String {
    const MEGABYTE: u64 = 1024 * 1024;
    const GIGABYTE: u64 = 1024 * MEGABYTE;
    let (whole, unit, name) = if bytes >= GIGABYTE {
        (bytes / GIGABYTE, GIGABYTE, "GB")
    } else if bytes >= MEGABYTE {
        (bytes / MEGABYTE, MEGABYTE, "MB")
    } else {
        return format!("{bytes} bytes");
    };
    let tenths = (bytes % unit) * 10 / unit;
    format!("{whole}.{tenths} {name}")
}

/// Returns the error of a download larger than it may be.
///
/// * `url` - the address.
/// * `limit` - the most bytes it may have.
fn too_large(url: &str, limit: u64) -> DownloadError {
    DownloadError::TooLarge {
        url: url.to_owned(),
        limit,
        limit_text: size_text(limit),
    }
}

/// Rejects anything that is not an HTTPS address.
fn check_https(url: &str) -> Result<(), DownloadError> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(DownloadError::NotHttps {
            url: url.to_owned(),
        })
    }
}

/// Returns where a task keeps a downloaded file until it is checked.
///
/// * `downloads` - `<data>\downloads`.
/// * `file_name` - the name of the file on the server.
/// * `task_id` - the task's id.
pub fn partial_path(downloads: &Path, file_name: &str, task_id: u64) -> PathBuf {
    downloads.join(format!("{file_name}.{task_id}.part"))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn each_task_has_its_own_partial_file() {
        let downloads = Path::new("downloads");
        let first = partial_path(downloads, "php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll", 3);
        let second = partial_path(downloads, "php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll", 4);
        assert_ne!(first, second);
        assert!(first.to_string_lossy().ends_with(".dll.3.part"));
    }

    use super::*;

    /// Starts a server that accepts connections and never sends a byte.
    ///
    /// Returns its port.
    fn silent_server() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming().flatten() {
                held.push(stream);
            }
        });
        port
    }

    /// Reads one request's head from a connection.
    ///
    /// * `stream` - the connection.
    ///
    /// Returns the request line.
    fn read_request(stream: &TcpStream) -> String {
        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        first.trim_end().to_owned()
    }

    /// Starts a plain HTTP server that announces 1000 bytes, sends 100 and then goes silent.
    ///
    /// Returns its port.
    fn stalling_server() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for mut stream in listener.incoming().flatten() {
                read_request(&stream);
                let head = "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n";
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&[7u8; 100]).unwrap();
                stream.flush().unwrap();
                held.push(stream);
            }
        });
        port
    }

    /// A destination file for one test, not there yet.
    ///
    /// * `name` - part of the file name.
    fn destination(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "pendevo-download-{name}-{}.download",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Sets the flag after a delay, and returns when it was set.
    ///
    /// * `cancel` - the flag.
    /// * `after` - the delay.
    fn cancel_later(cancel: &Arc<AtomicBool>, after: Duration) -> std::thread::JoinHandle<Instant> {
        let cancel = Arc::clone(cancel);
        std::thread::spawn(move || {
            std::thread::sleep(after);
            cancel.store(true, Ordering::SeqCst);
            Instant::now()
        })
    }

    #[test]
    fn a_cancel_stops_a_download_while_the_server_never_answers() {
        let port = silent_server();
        let target = destination("silent-cancel");
        let cancel = Arc::new(AtomicBool::new(false));
        let pressed = cancel_later(&cancel, Duration::from_millis(500));
        let urls = vec![format!("https://127.0.0.1:{port}/nginx.zip")];
        let error = Downloader::new()
            .download(&urls, &target, &mut |_, _| {}, &cancel)
            .unwrap_err();
        let waited = pressed.join().unwrap().elapsed();
        assert!(matches!(error, DownloadError::Cancelled), "{error}");
        assert!(waited < Duration::from_secs(1), "Cancel took {waited:?}");
        assert!(!target.exists());
    }

    #[test]
    fn a_cancel_stops_a_text_request_while_the_server_never_answers() {
        let port = silent_server();
        let cancel = Arc::new(AtomicBool::new(false));
        let pressed = cancel_later(&cancel, Duration::from_millis(500));
        let url = format!("https://127.0.0.1:{port}/releases.json");
        let error = Downloader::new()
            .get_text_unless_cancelled(&url, &cancel)
            .unwrap_err();
        let waited = pressed.join().unwrap().elapsed();
        assert!(matches!(error, DownloadError::Cancelled), "{error}");
        assert!(waited < Duration::from_secs(1), "Cancel took {waited:?}");
    }

    #[test]
    fn a_text_request_gives_up_after_its_overall_limit() {
        let port = silent_server();
        let cancel = AtomicBool::new(false);
        let url = format!("https://127.0.0.1:{port}/releases/latest");
        let started = Instant::now();
        let error = Downloader::new()
            .get_text_unless_cancelled_within(&url, &cancel, Duration::from_millis(500))
            .unwrap_err();
        let waited = started.elapsed();
        assert!(matches!(error, DownloadError::Network { .. }), "{error}");
        assert!(waited < Duration::from_secs(2), "the limit took {waited:?}");
    }

    #[test]
    fn a_server_that_never_answers_fails_after_the_stall_timeout() {
        let port = silent_server();
        let target = destination("silent-stall");
        let cancel = AtomicBool::new(false);
        let downloader = Downloader::new().with_stall_timeout(Duration::from_secs(1));
        let urls = vec![format!("https://127.0.0.1:{port}/nginx.zip")];
        let started = Instant::now();
        let error = downloader
            .download(&urls, &target, &mut |_, _| {}, &cancel)
            .unwrap_err();
        let waited = started.elapsed();
        assert!(matches!(error, DownloadError::Stalled { .. }), "{error}");
        assert!(
            error.to_string().contains("sent nothing for 1 seconds"),
            "{error}"
        );
        assert!(waited < Duration::from_secs(5), "the stall took {waited:?}");
        assert!(!target.exists());
    }

    #[test]
    fn a_download_that_stalls_mid_body_fails_and_leaves_no_file() {
        let port = stalling_server();
        let target = destination("body-stall");
        let cancel = AtomicBool::new(false);
        let downloader = Downloader::allowing_http().with_stall_timeout(Duration::from_secs(1));
        let urls = vec![format!("http://127.0.0.1:{port}/nginx.zip")];
        let mut last = (0, None);
        let started = Instant::now();
        let error = downloader
            .download(
                &urls,
                &target,
                &mut |done, total| last = (done, total),
                &cancel,
            )
            .unwrap_err();
        let waited = started.elapsed();
        assert!(matches!(error, DownloadError::Stalled { .. }), "{error}");
        assert_eq!(last, (100, Some(1000)));
        assert!(waited < Duration::from_secs(5), "the stall took {waited:?}");
        assert!(!target.exists());
    }

    #[test]
    fn a_cancel_stops_a_download_that_stalls_mid_body() {
        let port = stalling_server();
        let target = destination("body-cancel");
        let cancel = Arc::new(AtomicBool::new(false));
        let downloader = Downloader::allowing_http();
        let urls = vec![format!("http://127.0.0.1:{port}/nginx.zip")];
        let received = Arc::new(AtomicU64::new(0));
        let seen = Arc::clone(&received);
        let flag = Arc::clone(&cancel);
        let pressed = std::thread::spawn(move || {
            while seen.load(Ordering::SeqCst) < 100 {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
            Instant::now()
        });
        let error = downloader
            .download(
                &urls,
                &target,
                &mut |done, _| received.store(done, Ordering::SeqCst),
                &cancel,
            )
            .unwrap_err();
        let waited = pressed.join().unwrap().elapsed();
        assert!(matches!(error, DownloadError::Cancelled), "{error}");
        assert!(waited < Duration::from_secs(1), "Cancel took {waited:?}");
        assert!(!target.exists());
    }

    #[test]
    fn downloads_go_through_the_proxy_from_the_settings() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            read_request(&stream)
        });
        let downloader = Downloader::with_proxy(&format!("http://127.0.0.1:{port}"));
        let result = downloader.get_text("https://pendevo.invalid/versions.json");
        assert!(result.is_err());
        assert_eq!(
            proxy.join().unwrap(),
            "CONNECT pendevo.invalid:443 HTTP/1.1"
        );
    }

    #[test]
    fn a_proxy_that_cannot_be_read_is_named_in_the_error() {
        let downloader = Downloader::with_proxy("http://bad proxy:80");
        let error = downloader
            .get_text("https://pendevo.invalid/versions.json")
            .unwrap_err();
        assert!(matches!(error, DownloadError::BadProxy { .. }), "{error}");
        assert!(error.to_string().contains("http://bad proxy:80"));
    }

    #[test]
    fn plain_http_is_refused_before_any_connection() {
        let downloader = Downloader::new();
        let error = downloader.get_text("http://example.org/").unwrap_err();
        assert!(matches!(error, DownloadError::NotHttps { .. }));
        let cancel = AtomicBool::new(false);
        let urls = vec![
            "https://example.org/a.zip".to_owned(),
            "http://example.org/b.zip".to_owned(),
        ];
        let target = std::env::temp_dir().join("pendevo-never-written.zip");
        let error = downloader
            .download(&urls, &target, &mut |_, _| {}, &cancel)
            .unwrap_err();
        assert!(matches!(error, DownloadError::NotHttps { .. }));
        assert!(!target.exists());
    }

    /// Starts a plain HTTP server that answers every request with `body`; with
    /// `announce` it sends Content-Length, otherwise it ends the body by closing.
    ///
    /// * `body` - the bytes to send.
    /// * `announce` - send the length in Content-Length.
    ///
    /// Returns its port.
    fn file_server(body: Vec<u8>, announce: bool) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                read_request(&stream);
                let head = if announce {
                    format!(
                        "HTTP/1.1 200 OK
Content-Length: {}

",
                        body.len()
                    )
                } else {
                    "HTTP/1.1 200 OK
Connection: close

"
                    .to_owned()
                };
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        port
    }

    #[test]
    fn a_download_larger_than_its_limit_is_stopped_and_deleted() {
        let cancel = AtomicBool::new(false);
        for announce in [true, false] {
            let port = file_server(vec![1u8; 300_000], announce);
            let urls = vec![format!("http://127.0.0.1:{port}/big.zip")];
            let target = destination(&format!("too-large-{announce}"));
            let error = Downloader::allowing_http()
                .download_at_most(&urls, &target, 100_000, &mut |_, _| {}, &cancel)
                .unwrap_err();
            assert!(
                matches!(error, DownloadError::TooLarge { limit: 100_000, .. }),
                "{error:?}"
            );
            assert!(
                error
                    .to_string()
                    .contains("sent more than the expected 100000 bytes"),
                "{error}"
            );
            assert!(!target.exists(), "announce: {announce}");
        }
        // Within its limit the same file downloads whole.
        let port = file_server(vec![1u8; 300_000], true);
        let urls = vec![format!("http://127.0.0.1:{port}/big.zip")];
        let target = destination("within-limit");
        Downloader::allowing_http()
            .download_at_most(&urls, &target, 300_000, &mut |_, _| {}, &cancel)
            .unwrap();
        assert_eq!(std::fs::metadata(&target).unwrap().len(), 300_000);
        let _ = std::fs::remove_file(&target);
    }

    #[test]
    fn the_limit_of_a_known_size_leaves_room_for_rough_sizes() {
        assert_eq!(size_limit(None), DEFAULT_DOWNLOAD_LIMIT);
        assert_eq!(size_limit(Some(20_000_000)), 21_000_000 + 1024 * 1024);
        assert_eq!(size_text(35_378_954), "33.7 MB");
        assert_eq!(size_text(DEFAULT_DOWNLOAD_LIMIT), "4.0 GB");
        assert_eq!(size_text(512), "512 bytes");
    }
}
