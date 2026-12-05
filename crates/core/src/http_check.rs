//! Whether a started project answers HTTP (roadmap 22.11, 22.13): `pendevo start` and
//! `restart` end only once the project's server gives an HTTP answer, and the app shows a
//! started project as Starting until then. Any status counts as an answer (a 404,
//! a 500 or a framework's error page still means the server is up); a refused connection, a
//! closed one or a reply that is not HTTP does not.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// How long one connection attempt may take.
const CONNECT_WAIT: Duration = Duration::from_secs(2);

/// How long to wait between attempts that got no answer.
const RETRY_PAUSE: Duration = Duration::from_millis(250);

/// The most bytes read while looking for the status line.
const STATUS_LINE_LIMIT: usize = 1024;

/// Sends one `GET /` and reads the status of the answer.
///
/// * `address` - where the server listens.
/// * `host` - the Host header, such as `shop.localhost`, as the browser sends it.
/// * `wait` - how long the answer may take; a dev server may build the page first.
///
/// Returns the HTTP status, or `None` when nothing answered with HTTP in time.
pub(crate) fn http_status(address: SocketAddr, host: &str, wait: Duration) -> Option<u16> {
    let wait = wait.max(Duration::from_millis(1));
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_WAIT.min(wait)).ok()?;
    stream.set_read_timeout(Some(wait)).ok()?;
    stream.set_write_timeout(Some(wait)).ok()?;
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: pendevo\r\nAccept: text/html\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut received = Vec::new();
    let mut chunk = [0_u8; 256];
    while !received.windows(2).any(|pair| pair == b"\r\n") && received.len() < STATUS_LINE_LIMIT {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        received.extend_from_slice(&chunk[..read]);
    }
    status_of(&received)
}

/// Reads the status code from the start of an HTTP answer: `HTTP/1.1 200 OK`.
///
/// * `received` - the first bytes of the answer.
///
/// Returns the status, or `None` when the bytes are not an HTTP status line.
fn status_of(received: &[u8]) -> Option<u16> {
    let text = String::from_utf8_lossy(received);
    let line = text.lines().next()?;
    let mut words = line.split(' ');
    if !words.next()?.starts_with("HTTP/") {
        return None;
    }
    let code = words.next()?;
    if code.len() != 3 {
        return None;
    }
    code.parse().ok()
}

/// Asks a server again and again until it gives an HTTP answer or the time is up.
///
/// * `address` - where the server listens.
/// * `host` - the Host header.
/// * `deadline` - when to give up.
/// * `keep_asking` - checked before each attempt; `false` ends the wait (the project
///   crashed or was stopped meanwhile).
///
/// Returns the HTTP status, or `None` when nothing answered before the deadline or
/// `keep_asking` said to stop.
pub(crate) fn wait_for_answer(
    address: SocketAddr,
    host: &str,
    deadline: Instant,
    keep_asking: &dyn Fn() -> bool,
) -> Option<u16> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || !keep_asking() {
            return None;
        }
        if let Some(status) = http_status(address, host, left) {
            return Some(status);
        }
        std::thread::sleep(RETRY_PAUSE.min(deadline.saturating_duration_since(Instant::now())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Serves one connection on a free port with a fixed reply.
    ///
    /// * `reply` - the bytes sent back after the request was read.
    ///
    /// Returns the address and the thread, which hands back the request it read.
    fn serve_once(reply: &'static [u8]) -> (SocketAddr, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let read = stream.read(&mut request).unwrap();
            stream.write_all(reply).unwrap();
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        (address, server)
    }

    #[test]
    fn any_http_status_is_an_answer() {
        let (address, server) = serve_once(b"HTTP/1.1 503 Service Unavailable\r\n\r\n");
        assert_eq!(
            http_status(address, "shop.test", Duration::from_secs(5)),
            Some(503)
        );
        let request = server.join().unwrap();
        assert!(request.starts_with("GET / HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("\r\nHost: shop.test\r\n"), "{request}");
    }

    #[test]
    fn a_reply_that_is_not_http_or_no_server_is_no_answer() {
        let (address, server) = serve_once(b"-ERR unknown command\r\n");
        assert_eq!(
            http_status(address, "shop.test", Duration::from_secs(5)),
            None
        );
        server.join().unwrap();

        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let deadline = Instant::now() + Duration::from_millis(600);
        assert_eq!(wait_for_answer(free, "shop.test", deadline, &|| true), None);
        assert!(Instant::now() >= deadline);
        let far = Instant::now() + Duration::from_secs(60);
        assert_eq!(wait_for_answer(free, "shop.test", far, &|| false), None);
        assert!(Instant::now() < far, "a stop ends the wait at once");
    }

    #[test]
    fn the_status_line_is_read_from_the_first_bytes() {
        assert_eq!(status_of(b"HTTP/1.0 302 Found\r\nLocation: /"), Some(302));
        assert_eq!(status_of(b"HTTP/2 200"), Some(200));
        assert_eq!(status_of(b"HTTP/1.1 20"), None);
        assert_eq!(status_of(b"SSH-2.0-OpenSSH"), None);
        assert_eq!(status_of(b""), None);
    }
}
