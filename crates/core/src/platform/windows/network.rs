//! The table of listening TCP sockets: which ports are taken, by which process, and on
//! which address.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::net::Ipv6Addr;

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

/// Lists the TCP ports something listens on, on any local address (127.0.0.1, 0.0.0.0, [::],
/// a network card), for IPv4 and IPv6. Reading the table opens no socket, so unlike a test
/// bind on all addresses it never makes Windows Firewall ask about PenDevo.
///
/// Returns the ports, or the error of the IP Helper call.
pub fn listening_tcp_ports() -> io::Result<std::collections::BTreeSet<u16>> {
    let mut ports = std::collections::BTreeSet::new();
    for listener in tcp_listeners()? {
        ports.insert(listener.port);
    }
    Ok(ports)
}

/// A listening TCP socket and the process that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub pid: u32,
}

/// Lists the listening TCP sockets with their owning process, for IPv4 and IPv6
/// (`GetExtendedTcpTable` with `TCP_TABLE_OWNER_PID_LISTENER`). Only reads.
///
/// Returns the sockets, or the error of the IP Helper call.
pub fn tcp_listeners() -> io::Result<Vec<Listener>> {
    let mut listeners = Vec::new();
    for found in addressed_tcp_listeners()? {
        listeners.push(found.listener);
    }
    Ok(listeners)
}

/// Which addresses a listening socket accepts connections on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenAddress {
    /// Any IPv4 address (127.0.0.1, 0.0.0.0 or a network card).
    Ipv4,
    /// [::1] only.
    Ipv6Loopback,
    /// Another IPv6 address, such as [::], which may also take IPv4 connections.
    Ipv6Other,
}

/// A listening TCP socket with the kind of address it listens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddressedListener {
    pub listener: Listener,
    pub address: ListenAddress,
}

/// Lists the listening TCP sockets like [`tcp_listeners`], with the kind of address of each.
///
/// Returns the sockets, or the error of the IP Helper call.
pub fn addressed_tcp_listeners() -> io::Result<Vec<AddressedListener>> {
    let mut listeners = Vec::new();

    let ipv4 = listener_table(AF_INET)?;
    let header = size_of::<u32>();
    let row_size = size_of::<MIB_TCPROW_OWNER_PID>();
    let count = table_entries(&ipv4, header, row_size)?;
    let table = ipv4.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
    // SAFETY: `table` points at the start of the buffer Windows filled, so the field is in
    // bounds; only its address is taken.
    let first_row = unsafe { &raw const (*table).table }.cast::<MIB_TCPROW_OWNER_PID>();
    // SAFETY: the buffer is u32-aligned, holds the table Windows wrote, and `table_entries`
    // checked that `count` rows fit inside it.
    let rows = unsafe { std::slice::from_raw_parts(first_row, count) };
    for row in rows {
        listeners.push(AddressedListener {
            listener: Listener {
                port: port_from_network_order(row.dwLocalPort),
                pid: row.dwOwningPid,
            },
            address: ListenAddress::Ipv4,
        });
    }

    // A machine without IPv6 has no IPv6 table; that is not an error.
    if let Ok(ipv6) = listener_table(AF_INET6) {
        let row_size = size_of::<MIB_TCP6ROW_OWNER_PID>();
        let count = table_entries(&ipv6, header, row_size)?;
        let table = ipv6.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>();
        // SAFETY: as above, for the IPv6 table.
        let first_row = unsafe { &raw const (*table).table }.cast::<MIB_TCP6ROW_OWNER_PID>();
        // SAFETY: as above, for the IPv6 table.
        let rows = unsafe { std::slice::from_raw_parts(first_row, count) };
        for row in rows {
            let address = if row.ucLocalAddr == Ipv6Addr::LOCALHOST.octets() {
                ListenAddress::Ipv6Loopback
            } else {
                ListenAddress::Ipv6Other
            };
            listeners.push(AddressedListener {
                listener: Listener {
                    port: port_from_network_order(row.dwLocalPort),
                    pid: row.dwOwningPid,
                },
                address,
            });
        }
    }
    Ok(listeners)
}

/// Reads the table of listening TCP sockets of one address family.
///
/// * `family` - `AF_INET` or `AF_INET6`.
///
/// Returns the raw table in a u32-aligned buffer.
fn listener_table(family: u16) -> io::Result<Vec<u32>> {
    let mut size: u32 = 0;
    let mut buffer: Vec<u32> = Vec::new();
    // The table can grow between the size query and the read, so retry a few times.
    for _ in 0..5 {
        // SAFETY: `buffer` holds at least `size` bytes (none on the first call, when only the
        // size is asked for); Windows writes at most `size` bytes and updates `size`.
        let result = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast::<c_void>(),
                &raw mut size,
                0,
                u32::from(family),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if result == NO_ERROR {
            return Ok(buffer);
        }
        if result != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::from_raw_os_error(result.cast_signed()));
        }
        let words = (size as usize).div_ceil(size_of::<u32>());
        buffer = vec![0; words];
    }
    Err(io::Error::other(
        "the TCP table kept growing while it was read",
    ))
}

/// Reads the row count of a table and checks that the rows fit in the buffer.
///
/// * `buffer` - the table.
/// * `header` - bytes before the first row.
/// * `row_size` - bytes per row.
///
/// Returns the row count.
fn table_entries(buffer: &[u32], header: usize, row_size: usize) -> io::Result<usize> {
    let Some(count) = buffer.first() else {
        return Ok(0);
    };
    let count = *count as usize;
    let needed = header + count * row_size;
    if needed > std::mem::size_of_val(buffer) {
        return Err(io::Error::other(
            "the TCP table is shorter than its row count",
        ));
    }
    Ok(count)
}

/// Turns the port field of a TCP table row (network byte order in the low 16 bits) into a
/// port number.
fn port_from_network_order(field: u32) -> u16 {
    let low = (field & 0xFFFF) as u16;
    u16::from_be(low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_listeners_are_in_the_listening_table() {
        let ipv4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ipv4_port = ipv4.local_addr().unwrap().port();
        let ports = listening_tcp_ports().unwrap();
        assert!(ports.contains(&ipv4_port), "{ipv4_port} is missing");
        // Machines without IPv6 cannot bind [::1]; the IPv4 check above still ran.
        if let Ok(ipv6) = std::net::TcpListener::bind("[::1]:0") {
            let ipv6_port = ipv6.local_addr().unwrap().port();
            assert!(listening_tcp_ports().unwrap().contains(&ipv6_port));
        }
        drop(ipv4);
        assert!(!listening_tcp_ports().unwrap().contains(&ipv4_port));
    }

    #[test]
    fn an_ipv6_loopback_listener_is_told_apart() {
        // Machines without IPv6 cannot bind [::1]; nothing to check there.
        let Ok(ipv6) = std::net::TcpListener::bind("[::1]:0") else {
            return;
        };
        let port = ipv6.local_addr().unwrap().port();
        let found = addressed_tcp_listeners().unwrap();
        assert!(
            found
                .iter()
                .any(|item| item.listener.port == port
                    && item.address == ListenAddress::Ipv6Loopback)
        );
    }

    #[test]
    fn table_ports_are_read_in_network_byte_order() {
        // Port 8080 is 0x1F90; the table stores it as the bytes 1F 90, read as 0x901F.
        assert_eq!(port_from_network_order(0x0000_901F), 8080);
    }
}
