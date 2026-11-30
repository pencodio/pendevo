//! TCP ports: checked by binding at the moment they are needed (spec: "Ports").

use std::fmt;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// A TCP port on 127.0.0.1. A newtype, so a port can never be passed where a PID is expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

/// Checks whether a port can be used right now by binding it on 127.0.0.1.
///
/// Binding also catches ranges reserved by Hyper-V, WSL or Docker, which a plain
/// "is anyone listening" check would miss.
///
/// * `port` - the port to check.
///
/// Returns `true` when the bind succeeded (the listener is closed again at once).
pub fn is_free(port: Port) -> bool {
    TcpListener::bind(loopback(port)).is_ok()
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

#[cfg(test)]
mod tests {
    use super::*;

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
