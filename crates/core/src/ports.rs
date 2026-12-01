//! TCP ports: checked at the moment they are needed (spec: "Ports").

use std::fmt;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::platform::windows::listening_tcp_ports;

/// A TCP port on 127.0.0.1. A newtype, so a port can never be passed where a PID is expected.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct Port(pub u16);

impl fmt::Display for Port {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// Returns the loopback address for a port. Every service listens on 127.0.0.1 only.
fn loopback(port: Port) -> SocketAddr {
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port.0))
}

/// How long the fallback probe waits for one connection. A listener on loopback answers at
/// once; this only bounds the wait for a refused connection, which Windows retries.
const PROBE_TIMEOUT: Duration = Duration::from_millis(50);

/// Checks whether a port can be used right now.
///
/// The port is bound on 127.0.0.1 and [::1], which also catches ranges reserved by Hyper-V,
/// WSL or Docker. Windows lets a program bind 127.0.0.1 while another one listens on the same
/// port on all addresses (0.0.0.0 or [::], as most dev servers do), and connections to
/// 127.0.0.1 then reach the other program; those listeners are found in Windows' table of
/// listening sockets. Nothing is ever bound on all addresses, because that makes Windows
/// Firewall ask the user about PenDevo.
///
/// * `port` - the port to check.
///
/// Returns `true` when both binds succeeded (the listeners are closed again at once) and
/// nothing listens on the port on any address.
pub fn is_free(port: Port) -> bool {
    if !binds_on_loopback(port) {
        return false;
    }
    match listening_tcp_ports() {
        Ok(listening) => !listening.contains(&port.0),
        // The table could not be read: ask whether anyone answers instead.
        Err(_) => !answers_on_loopback(port),
    }
}

/// Returns whether the port can be bound on 127.0.0.1, and on [::1] when the machine has IPv6.
fn binds_on_loopback(port: Port) -> bool {
    if TcpListener::bind(loopback(port)).is_err() {
        return false;
    }
    // Without an IPv6 stack this bind fails for another reason; only "in use" and "access
    // denied" (a reserved range) mean busy.
    if let Err(error) = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port.0)))
        && matches!(
            error.kind(),
            ErrorKind::AddrInUse | ErrorKind::PermissionDenied
        )
    {
        return false;
    }
    true
}

/// Returns whether something accepts connections on the port on 127.0.0.1 or [::1].
fn answers_on_loopback(port: Port) -> bool {
    let answers_v4 = TcpStream::connect_timeout(&loopback(port), PROBE_TIMEOUT).is_ok();
    let answers_v6 = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv6Addr::LOCALHOST, port.0)),
        PROBE_TIMEOUT,
    )
    .is_ok();
    answers_v4 || answers_v6
}

/// Checks whether something accepts TCP connections on a port.
///
/// * `port` - the port to connect to on 127.0.0.1.
/// * `timeout` - how long one connection attempt may take.
///
/// Returns `true` when a connection was accepted.
pub fn accepts_connections(port: Port, timeout: Duration) -> bool {
    TcpStream::connect_timeout(&loopback(port), timeout).is_ok()
}

/// Waits until every port is free.
///
/// * `ports` - the ports to wait for.
/// * `timeout` - how long to wait in total.
///
/// Returns `Ok(())` when all ports are free, or `Err(port)` with the first port that was
/// still busy when the timeout passed.
pub fn wait_until_free(ports: &[Port], timeout: Duration) -> Result<(), Port> {
    let started = Instant::now();
    for port in ports {
        loop {
            if is_free(*port) {
                break;
            }
            if started.elapsed() >= timeout {
                return Err(*port);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

/// No free port was found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("No free port from {start} upwards. Free some ports or pick another range in Settings.")]
pub struct NoFreePort {
    pub start: Port,
}

/// Picks the first block of `count` consecutive ports at or after `start` where no port is
/// reserved and every port passes `is_free` (spec: "Never reuse across projects").
///
/// * `start` - the first port of the range (from Settings).
/// * `count` - how many consecutive ports are needed (1, or the PHP worker count).
/// * `reserved` - every port saved anywhere, running or not.
/// * `is_free` - the bind check; tests pass their own.
///
/// Returns the first port of the block.
pub fn allocate(
    start: Port,
    count: u16,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<Port, NoFreePort> {
    let count = u32::from(count.max(1));
    let mut candidate = u32::from(start.0);
    while candidate + count - 1 <= u32::from(u16::MAX) {
        let mut usable = true;
        for offset in 0..count {
            // The loop condition keeps candidate + offset within u16.
            let port = Port((candidate + offset) as u16);
            if reserved.contains(&port) || !is_free(port) {
                usable = false;
                // Skip past the port that failed; no block containing it can work.
                candidate += offset;
                break;
            }
        }
        if usable {
            return Ok(Port(candidate as u16));
        }
        candidate += 1;
    }
    Err(NoFreePort { start })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_skips_reserved_and_busy_ports() {
        let reserved = [Port(8080), Port(8081)];
        let busy = |port: Port| port != Port(8082);
        assert_eq!(allocate(Port(8080), 1, &reserved, &busy), Ok(Port(8083)));
    }

    #[test]
    fn allocate_finds_a_consecutive_block() {
        let reserved = [Port(9102)];
        let free = |_: Port| true;
        // 9100-9103 contains 9102, so the first block of four starts at 9103.
        assert_eq!(allocate(Port(9100), 4, &reserved, &free), Ok(Port(9103)));
    }

    #[test]
    fn allocate_fails_at_the_end_of_the_range() {
        let free = |_: Port| true;
        assert_eq!(
            allocate(Port(65534), 4, &[], &free),
            Err(NoFreePort { start: Port(65534) })
        );
        assert_eq!(allocate(Port(65535), 1, &[], &free), Ok(Port(65535)));
    }

    #[test]
    #[ignore = "listens on all addresses, which makes Windows Firewall ask about the test program; run with --ignored"]
    fn a_port_another_program_holds_on_all_addresses_is_busy() {
        // A dev server listening on 0.0.0.0 still lets 127.0.0.1 be bound on Windows.
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = Port(listener.local_addr().unwrap().port());
        assert!(TcpListener::bind(loopback(port)).is_ok());
        assert!(!is_free(port));
        drop(listener);
        let listener = TcpListener::bind("[::]:0").unwrap();
        let port = Port(listener.local_addr().unwrap().port());
        assert!(!is_free(port));
    }

    #[test]
    fn a_port_held_on_ipv6_loopback_only_is_busy() {
        let Ok(listener) = TcpListener::bind("[::1]:0") else {
            return; // no IPv6 on this machine
        };
        let port = Port(listener.local_addr().unwrap().port());
        assert!(!is_free(port));
        assert!(answers_on_loopback(port));
    }

    #[test]
    fn a_bound_port_is_busy_and_free_again_after_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = Port(listener.local_addr().unwrap().port());
        assert!(!is_free(port));
        assert!(accepts_connections(port, Duration::from_secs(1)));
        drop(listener);
        assert!(wait_until_free(&[port], Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn waiting_for_a_busy_port_times_out_with_that_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = Port(listener.local_addr().unwrap().port());
        assert_eq!(
            wait_until_free(&[port], Duration::from_millis(100)),
            Err(port)
        );
    }
}
