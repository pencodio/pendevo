//! PenDevo's small DNS server for a custom domain suffix (milestone 10). Windows sends it only
//! the queries for that suffix, through an NRPT rule, and it answers every `<name>.<suffix>` with
//! 127.0.0.1. Everything else is refused, so it can never take over other names.
//!
//! It listens on 127.0.0.1:53 over UDP and TCP and runs inside the core (no extra process).

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// Where the server listens. NRPT rules name a server by IP address only, on port 53.
pub const LISTEN: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 53);

/// How long clients may keep an answer, in seconds. Short, so a suffix change applies soon.
const TTL_SECS: u32 = 60;

/// How often the server threads look at the stop flag.
const POLL: Duration = Duration::from_millis(200);

/// How long a TCP client may take to send its query.
const TCP_TIMEOUT: Duration = Duration::from_secs(5);

/// Record type A (an IPv4 address).
const TYPE_A: u16 = 1;

/// Class IN (internet).
const CLASS_IN: u16 = 1;

/// Response codes used here.
const RCODE_OK: u8 = 0;
const RCODE_FORMAT_ERROR: u8 = 1;
const RCODE_NOT_IMPLEMENTED: u8 = 4;
const RCODE_REFUSED: u8 = 5;

/// The question of a DNS query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The name in lowercase, without the final dot, such as `shop.test`.
    pub name: String,
    pub record_type: u16,
    pub class: u16,
}

/// Reads the question of a query.
///
/// * `packet` - the query bytes (without the TCP length prefix).
///
/// Returns the question and where the question section ends, or `None` when the packet is
/// not a query this server can read.
fn read_question(packet: &[u8]) -> Option<(Question, usize)> {
    if packet.len() < 12 {
        return None;
    }
    let question_count = u16::from_be_bytes([packet[4], packet[5]]);
    if question_count != 1 {
        return None;
    }
    let mut position = 12;
    let mut labels: Vec<String> = Vec::new();
    loop {
        let length = usize::from(*packet.get(position)?);
        position += 1;
        if length == 0 {
            break;
        }
        // Compression pointers and extended labels never appear in a question.
        if length > 63 {
            return None;
        }
        let label = packet.get(position..position + length)?;
        position += length;
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
    }
    let fixed = packet.get(position..position + 4)?;
    let record_type = u16::from_be_bytes([fixed[0], fixed[1]]);
    let class = u16::from_be_bytes([fixed[2], fixed[3]]);
    let question = Question {
        name: labels.join("."),
        record_type,
        class,
    };
    Some((question, position + 4))
}

/// Builds the answer to one query.
///
/// * `packet` - the query bytes (without the TCP length prefix).
/// * `suffix` - the domain suffix without its dot, such as `test`.
///
/// Returns the response bytes, or `None` for a packet too short to answer at all.
pub fn answer(packet: &[u8], suffix: &str) -> Option<Vec<u8>> {
    if packet.len() < 12 {
        return None;
    }
    let is_response = packet[2] & 0x80 != 0;
    if is_response {
        return None;
    }
    let opcode = (packet[2] >> 3) & 0x0F;
    let Some((question, question_end)) = read_question(packet) else {
        return Some(header_only(packet, RCODE_FORMAT_ERROR));
    };
    if opcode != 0 {
        return Some(header_only(packet, RCODE_NOT_IMPLEMENTED));
    }
    let ending = format!(".{suffix}");
    let ours = question.name.len() > ending.len() && question.name.ends_with(&ending);
    if !ours || question.class != CLASS_IN {
        return Some(with_question(packet, question_end, RCODE_REFUSED, false));
    }
    // AAAA and other types get an empty answer, so clients fall back to the A record.
    let with_address = question.record_type == TYPE_A;
    Some(with_question(packet, question_end, RCODE_OK, with_address))
}

/// Builds the response header: the query's id, "response", "authoritative", the client's
/// "recursion desired" bit and a response code.
fn response_header(packet: &[u8], rcode: u8, questions: u16, answers: u16) -> Vec<u8> {
    let recursion_desired = packet[2] & 0x01;
    let opcode = packet[2] & 0x78;
    let mut header = Vec::with_capacity(512);
    header.extend_from_slice(&packet[0..2]);
    header.push(0x80 | opcode | 0x04 | recursion_desired);
    header.push(rcode);
    header.extend_from_slice(&questions.to_be_bytes());
    header.extend_from_slice(&answers.to_be_bytes());
    header.extend_from_slice(&0u16.to_be_bytes());
    header.extend_from_slice(&0u16.to_be_bytes());
    header
}

/// A response with no question section, for a query that could not be read.
fn header_only(packet: &[u8], rcode: u8) -> Vec<u8> {
    response_header(packet, rcode, 0, 0)
}

/// A response that repeats the question and, when asked, adds `127.0.0.1`.
fn with_question(packet: &[u8], question_end: usize, rcode: u8, with_address: bool) -> Vec<u8> {
    let answers = if with_address { 1 } else { 0 };
    let mut response = response_header(packet, rcode, 1, answers);
    response.extend_from_slice(&packet[12..question_end]);
    if with_address {
        // The name points back at the question (offset 12).
        response.extend_from_slice(&[0xC0, 0x0C]);
        response.extend_from_slice(&TYPE_A.to_be_bytes());
        response.extend_from_slice(&CLASS_IN.to_be_bytes());
        response.extend_from_slice(&TTL_SECS.to_be_bytes());
        response.extend_from_slice(&4u16.to_be_bytes());
        response.extend_from_slice(&Ipv4Addr::LOCALHOST.octets());
    }
    response
}

/// The running DNS server. Dropping it stops it.
pub struct DnsServer {
    suffix: Arc<RwLock<String>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    address: SocketAddr,
}

impl DnsServer {
    /// Starts the server on UDP and TCP.
    ///
    /// * `address` - where to listen: [`LISTEN`], or `127.0.0.1:0` in tests.
    /// * `suffix` - the domain suffix without its dot.
    ///
    /// Returns the server, or the error of a port that is taken.
    pub fn start(address: SocketAddr, suffix: &str) -> io::Result<DnsServer> {
        let udp = UdpSocket::bind(address)?;
        let bound = udp.local_addr()?;
        // In tests the UDP port is picked by Windows; TCP takes the same number.
        let tcp = TcpListener::bind(bound)?;
        udp.set_read_timeout(Some(POLL))?;
        tcp.set_nonblocking(true)?;
        let suffix = Arc::new(RwLock::new(suffix.to_owned()));
        let stop = Arc::new(AtomicBool::new(false));
        let udp_thread = {
            let suffix = Arc::clone(&suffix);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("dns-udp".to_owned())
                .spawn(move || serve_udp(&udp, &suffix, &stop))?
        };
        let tcp_thread = {
            let suffix = Arc::clone(&suffix);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("dns-tcp".to_owned())
                .spawn(move || serve_tcp(&tcp, &suffix, &stop))?
        };
        Ok(DnsServer {
            suffix,
            stop,
            threads: vec![udp_thread, tcp_thread],
            address: bound,
        })
    }

    /// Changes the suffix the server answers for, without restarting it.
    ///
    /// * `suffix` - the new suffix without its dot.
    pub fn set_suffix(&self, suffix: &str) {
        if let Ok(mut current) = self.suffix.write() {
            *current = suffix.to_owned();
        }
    }

    /// Returns where the server listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for DnsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Returns a copy of the current suffix.
fn current_suffix(suffix: &RwLock<String>) -> String {
    match suffix.read() {
        Ok(value) => value.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// Answers UDP queries until the stop flag is set.
fn serve_udp(socket: &UdpSocket, suffix: &RwLock<String>, stop: &AtomicBool) {
    let mut buffer = [0u8; 1500];
    while !stop.load(Ordering::SeqCst) {
        let (length, client) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            // A timeout, or Windows reporting that an earlier reply could not be delivered.
            Err(_) => continue,
        };
        let suffix_now = current_suffix(suffix);
        if let Some(response) = answer(&buffer[..length], &suffix_now) {
            let _ = socket.send_to(&response, client);
        }
    }
}

/// Accepts TCP clients until the stop flag is set.
fn serve_tcp(listener: &TcpListener, suffix: &RwLock<String>, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let suffix_now = current_suffix(suffix);
                // Queries are tiny; one client at a time is enough for a local resolver.
                let _ = serve_tcp_client(stream, &suffix_now);
            }
            Err(_) => std::thread::sleep(POLL / 4),
        }
    }
}

/// Answers the queries of one TCP client: each message has a two-byte length in front.
fn serve_tcp_client(mut stream: TcpStream, suffix: &str) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(TCP_TIMEOUT))?;
    stream.set_write_timeout(Some(TCP_TIMEOUT))?;
    loop {
        let mut length_bytes = [0u8; 2];
        if stream.read_exact(&mut length_bytes).is_err() {
            return Ok(());
        }
        let length = usize::from(u16::from_be_bytes(length_bytes));
        let mut query = vec![0u8; length];
        stream.read_exact(&mut query)?;
        let Some(response) = answer(&query, suffix) else {
            return Ok(());
        };
        let Ok(response_length) = u16::try_from(response.len()) else {
            return Ok(());
        };
        stream.write_all(&response_length.to_be_bytes())?;
        stream.write_all(&response)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a query for a name and record type.
    fn query(id: u16, name: &str, record_type: u16) -> Vec<u8> {
        let mut packet = Vec::new();
        packet.extend_from_slice(&id.to_be_bytes());
        packet.extend_from_slice(&[0x01, 0x00]); // recursion desired
        packet.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
        for label in name.split('.') {
            packet.push(u8::try_from(label.len()).unwrap());
            packet.extend_from_slice(label.as_bytes());
        }
        packet.push(0);
        packet.extend_from_slice(&record_type.to_be_bytes());
        packet.extend_from_slice(&CLASS_IN.to_be_bytes());
        packet
    }

    fn rcode(response: &[u8]) -> u8 {
        response[3] & 0x0F
    }

    fn answer_count(response: &[u8]) -> u16 {
        u16::from_be_bytes([response[6], response[7]])
    }

    #[test]
    fn names_under_the_suffix_get_127_0_0_1() {
        let request = query(0x1234, "Shop.TEST", TYPE_A);
        let response = answer(&request, "test").unwrap();
        assert_eq!(&response[0..2], &[0x12, 0x34]);
        assert_eq!(response[2] & 0x80, 0x80, "it is a response");
        assert_eq!(response[2] & 0x04, 0x04, "it is authoritative");
        assert_eq!(rcode(&response), RCODE_OK);
        assert_eq!(answer_count(&response), 1);
        // The question is repeated as sent (mixed case kept).
        assert_eq!(&response[12..request.len()], &request[12..]);
        let address = &response[response.len() - 4..];
        assert_eq!(address, &[127, 0, 0, 1]);
        let deep = answer(&query(1, "api.shop.test", TYPE_A), "test").unwrap();
        assert_eq!(answer_count(&deep), 1);
    }

    #[test]
    fn other_types_get_an_empty_answer() {
        let response = answer(&query(7, "shop.test", 28), "test").unwrap();
        assert_eq!(rcode(&response), RCODE_OK);
        assert_eq!(answer_count(&response), 0);
    }

    #[test]
    fn other_names_are_refused() {
        for name in [
            "example.com",
            "test",
            "shoptest",
            "shop.test.com",
            "shop.localhost",
        ] {
            let response = answer(&query(9, name, TYPE_A), "test").unwrap();
            assert_eq!(rcode(&response), RCODE_REFUSED, "{name}");
            assert_eq!(answer_count(&response), 0, "{name}");
        }
    }

    #[test]
    fn broken_packets_do_not_panic() {
        assert!(answer(&[1, 2, 3], "test").is_none());
        let mut truncated = query(3, "shop.test", TYPE_A);
        truncated.truncate(truncated.len() - 3);
        assert_eq!(
            rcode(&answer(&truncated, "test").unwrap()),
            RCODE_FORMAT_ERROR
        );
        let mut pointer = query(4, "shop.test", TYPE_A);
        pointer[12] = 0xC0;
        assert_eq!(
            rcode(&answer(&pointer, "test").unwrap()),
            RCODE_FORMAT_ERROR
        );
        let mut response = query(5, "shop.test", TYPE_A);
        response[2] |= 0x80;
        assert!(answer(&response, "test").is_none(), "responses are ignored");
        let mut update = query(6, "shop.test", TYPE_A);
        update[2] |= 5 << 3;
        assert_eq!(
            rcode(&answer(&update, "test").unwrap()),
            RCODE_NOT_IMPLEMENTED
        );
    }

    /// Windows' own nslookup against the server on 127.0.0.1:53 (the port the NRPT rule uses).
    #[test]
    #[ignore = "binds 127.0.0.1:53; run with --ignored"]
    fn nslookup_gets_127_0_0_1_on_port_53() {
        let _server = DnsServer::start(LISTEN, "test").unwrap();
        let output = std::process::Command::new("nslookup")
            .args(["-type=A", "shop.test", "127.0.0.1"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let after_name = text.split("shop.test").nth(1).unwrap_or("");
        assert!(after_name.contains("127.0.0.1"), "{text}");
        let refused = std::process::Command::new("nslookup")
            .args(["-type=A", "example.com", "127.0.0.1"])
            .output()
            .unwrap();
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&refused.stdout),
            String::from_utf8_lossy(&refused.stderr)
        );
        assert!(all.to_ascii_lowercase().contains("refused"), "{all}");
    }

    #[test]
    fn the_server_answers_over_udp_and_tcp_and_follows_the_suffix() {
        let local = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let server = DnsServer::start(local, "test").unwrap();
        let address = server.address();

        let client = UdpSocket::bind(local).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        client
            .send_to(&query(11, "blog.test", TYPE_A), address)
            .unwrap();
        let mut buffer = [0u8; 512];
        let (length, _) = client.recv_from(&mut buffer).unwrap();
        assert_eq!(answer_count(&buffer[..length]), 1);

        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let request = query(12, "blog.test", TYPE_A);
        let length = u16::try_from(request.len()).unwrap();
        stream.write_all(&length.to_be_bytes()).unwrap();
        stream.write_all(&request).unwrap();
        let mut length_bytes = [0u8; 2];
        stream.read_exact(&mut length_bytes).unwrap();
        let mut response = vec![0u8; usize::from(u16::from_be_bytes(length_bytes))];
        stream.read_exact(&mut response).unwrap();
        assert_eq!(&response[0..2], &[0, 12]);
        assert_eq!(answer_count(&response), 1);
        drop(stream);

        server.set_suffix("lab");
        client
            .send_to(&query(13, "blog.test", TYPE_A), address)
            .unwrap();
        let (length, _) = client.recv_from(&mut buffer).unwrap();
        assert_eq!(rcode(&buffer[..length]), RCODE_REFUSED);
        drop(server);
        assert!(
            UdpSocket::bind(address).is_ok(),
            "the port is free after the server stops"
        );
    }
}
