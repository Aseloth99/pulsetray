//! Which app is connected where: every TCP connection, every listening TCP port and every bound UDP port with the
//! process that owns it (the Apps page's "Connections" tab). Read from Windows' own tables, no administrator rights
//! needed, and only while that page is open.

use crate::{dnsnames, procs};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A TCP connection with the other side known.
    Open,
    /// Waits for others to connect (TCP), or is ready to receive (UDP).
    Listening,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub kind: Kind,
    /// "tcp" or "udp".
    pub proto: &'static str,
    pub pid: u32,
    /// The process that owns it ("" when it has ended since).
    pub name: String,
    pub local: String,
    pub local_port: u16,
    /// Empty for a listening port.
    pub remote: String,
    pub remote_port: u16,
    /// What the other side is called, the likeliest name first (dnsnames.rs); empty when Windows does not know one.
    pub sites: Vec<String>,
    /// "established", "closing", "opening"; empty for a listening port.
    pub state: &'static str,
    /// Stays inside this PC (127.x.x.x or ::1; for a listening port: others on the network cannot reach it).
    pub this_pc: bool,
}

/// One table row as Windows gives it.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    udp: bool,
    pid: u32,
    local: (IpAddr, u16),
    remote: Option<(IpAddr, u16)>,
    /// MIB_TCP_STATE (0 for UDP).
    state: u32,
}

const LISTEN: u32 = 2;
/// Windows keeps a finished connection's place for a few minutes; it belongs to nobody any more.
const TIME_WAIT: u32 = 11;
const CLOSED: u32 = 1;
const DELETE_TCB: u32 = 12;

/// "::ffff:1.2.3.4" is the IPv4 address 1.2.3.4 seen by an IPv6 socket.
fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

fn describe(rows: Vec<Row>, names: &HashMap<u32, String>) -> Vec<Connection> {
    let mut out: Vec<Connection> = rows
        .into_iter()
        .filter(|r| r.udp || ![TIME_WAIT, CLOSED, DELETE_TCB].contains(&r.state))
        .map(|r| {
            let listening = r.udp || r.state == LISTEN;
            let (local, remote) = (plain(r.local.0), r.remote.filter(|_| !listening).map(|(ip, p)| (plain(ip), p)));
            Connection {
                kind: if listening { Kind::Listening } else { Kind::Open },
                proto: if r.udp { "udp" } else { "tcp" },
                pid: r.pid,
                name: names.get(&r.pid).cloned().unwrap_or_default(),
                local: local.to_string(),
                local_port: r.local.1,
                remote: remote.map(|x| x.0.to_string()).unwrap_or_default(),
                remote_port: remote.map_or(0, |x| x.1),
                sites: Vec::new(),
                state: match r.state {
                    _ if listening => "",
                    3 | 4 => "opening",
                    5 => "established",
                    _ => "closing",
                },
                this_pc: remote.map_or(local, |x| x.0).is_loopback(),
            }
        })
        .collect();
    let key = |c: &Connection| (c.kind, c.name.to_lowercase(), c.proto, c.local_port, c.remote.clone(), c.remote_port, c.pid);
    out.sort_by_cached_key(key);
    // A program that listens on IPv4 and IPv6 alike has the same port twice with the same meaning: one row.
    let any = |s: &str| if s == "::" { "0.0.0.0".to_string() } else if s == "::1" { "127.0.0.1".to_string() } else { s.to_string() };
    out.dedup_by(|b, a| {
        a.kind == Kind::Listening
            && b.kind == Kind::Listening
            && (a.pid, a.proto, a.local_port) == (b.pid, b.proto, b.local_port)
            && any(&a.local) == any(&b.local)
            && {
                a.local = any(&a.local);
                true
            }
    });
    out
}

/// Every connection and listening port right now.
pub fn list() -> Vec<Connection> {
    let rows = tables();
    let names: HashMap<u32, String> =
        procs::list_now().unwrap_or_default().into_iter().map(|(pid, _, _, name)| (pid, name)).collect();
    let mut out = describe(rows, &names);
    let sites = dnsnames::of(out.iter().filter(|c| c.kind == Kind::Open && !c.this_pc).filter_map(|c| c.remote.parse().ok()));
    for c in &mut out {
        c.sites = c.remote.parse().ok().and_then(|ip| sites.get(&ip).cloned()).unwrap_or_default();
    }
    out
}

/// Ports are kept in network byte order in the low 16 bits.
fn port(raw: u32) -> u16 {
    u16::from_be(raw as u16)
}

#[cfg(windows)]
fn tables() -> Vec<Row> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
        MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
    };
    const INET: u32 = 2;
    const INET6: u32 = 23;

    /// Calls until the buffer is big enough (connections come and go in between), then copies the rows out.
    fn read<T: Copy>(ask: impl Fn(Option<*mut core::ffi::c_void>, &mut u32) -> u32) -> Vec<T> {
        const TOO_SMALL: u32 = 122;
        let mut size = 0u32;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..8 {
            let ptr = (!buf.is_empty()).then(|| buf.as_mut_ptr().cast());
            match ask(ptr, &mut size) {
                0 if !buf.is_empty() => {
                    let bytes = (buf.len() * 8).min(size as usize);
                    // DWORD count, then the rows (aligned like the row itself).
                    let first = std::mem::align_of::<T>().max(4);
                    let base = buf.as_ptr().cast::<u8>();
                    let count = unsafe { base.cast::<u32>().read() } as usize;
                    let fits = bytes.saturating_sub(first) / std::mem::size_of::<T>();
                    return (0..count.min(fits))
                        .map(|i| unsafe { base.add(first + i * std::mem::size_of::<T>()).cast::<T>().read_unaligned() })
                        .collect();
                }
                0 | TOO_SMALL => {
                    size = size.max(1024) + 4096;
                    buf = vec![0; size as usize / 8 + 1];
                    size = (buf.len() * 8) as u32;
                }
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    let v4 = |a: u32| IpAddr::V4(Ipv4Addr::from(a.to_ne_bytes()));
    let v6 = |a: [u8; 16]| IpAddr::V6(Ipv6Addr::from(a));
    let mut out = Vec::new();
    let tcp4: Vec<MIB_TCPROW_OWNER_PID> =
        read(|b, s| unsafe { GetExtendedTcpTable(b, s, false, INET, TCP_TABLE_OWNER_PID_ALL, 0) });
    out.extend(tcp4.iter().map(|r| Row {
        udp: false,
        pid: r.dwOwningPid,
        local: (v4(r.dwLocalAddr), port(r.dwLocalPort)),
        remote: Some((v4(r.dwRemoteAddr), port(r.dwRemotePort))),
        state: r.dwState,
    }));
    let tcp6: Vec<MIB_TCP6ROW_OWNER_PID> =
        read(|b, s| unsafe { GetExtendedTcpTable(b, s, false, INET6, TCP_TABLE_OWNER_PID_ALL, 0) });
    out.extend(tcp6.iter().map(|r| Row {
        udp: false,
        pid: r.dwOwningPid,
        local: (v6(r.ucLocalAddr), port(r.dwLocalPort)),
        remote: Some((v6(r.ucRemoteAddr), port(r.dwRemotePort))),
        state: r.dwState,
    }));
    let udp4: Vec<MIB_UDPROW_OWNER_PID> =
        read(|b, s| unsafe { GetExtendedUdpTable(b, s, false, INET, UDP_TABLE_OWNER_PID, 0) });
    out.extend(udp4.iter().map(|r| Row {
        udp: true,
        pid: r.dwOwningPid,
        local: (v4(r.dwLocalAddr), port(r.dwLocalPort)),
        remote: None,
        state: 0,
    }));
    let udp6: Vec<MIB_UDP6ROW_OWNER_PID> =
        read(|b, s| unsafe { GetExtendedUdpTable(b, s, false, INET6, UDP_TABLE_OWNER_PID, 0) });
    out.extend(udp6.iter().map(|r| Row {
        udp: true,
        pid: r.dwOwningPid,
        local: (v6(r.ucLocalAddr), port(r.dwLocalPort)),
        remote: None,
        state: 0,
    }));
    out
}

#[cfg(not(windows))]
fn tables() -> Vec<Row> {
    let _ = port(0);
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(udp: bool, pid: u32, local: &str, lp: u16, remote: &str, rp: u16, state: u32) -> Row {
        Row {
            udp,
            pid,
            local: (local.parse().unwrap(), lp),
            remote: (!remote.is_empty()).then(|| (remote.parse().unwrap(), rp)),
            state,
        }
    }

    #[test]
    fn rows_become_connections_and_listening_ports() {
        let names = HashMap::from([(7, "chrome.exe".to_string()), (8, "node.exe".to_string())]);
        let out = describe(
            vec![
                row(false, 8, "0.0.0.0", 3000, "0.0.0.0", 0, 2),
                row(false, 8, "::", 3000, "::", 0, 2),
                row(false, 7, "192.168.1.5", 50000, "142.250.1.1", 443, 5),
                row(false, 7, "::ffff:127.0.0.1", 50001, "::ffff:127.0.0.1", 3000, 5),
                row(false, 0, "192.168.1.5", 50002, "1.1.1.1", 443, 11),
                row(true, 9, "::1", 5353, "", 0, 0),
            ],
            &names,
        );
        assert_eq!(out.len(), 4, "a finished connection is nobody's, one port on IPv4 and IPv6 is one row: {out:#?}");
        let (web, local) = (&out[0], &out[1]);
        assert_eq!((local.remote.as_str(), local.this_pc), ("127.0.0.1", true));
        assert_eq!((web.name.as_str(), web.remote.as_str(), web.remote_port, web.state, web.this_pc), ("chrome.exe", "142.250.1.1", 443, "established", false));
        let udp = out.iter().find(|c| c.proto == "udp").unwrap();
        assert_eq!((udp.kind, udp.name.as_str(), udp.this_pc), (Kind::Listening, "", true));
        let node = out.iter().find(|c| c.name == "node.exe").unwrap();
        assert_eq!((node.kind, node.local.as_str(), node.local_port, node.remote.as_str(), node.this_pc), (Kind::Listening, "0.0.0.0", 3000, "", false));
    }

    #[test]
    fn ports_are_in_network_byte_order() {
        assert_eq!(port(u32::from(8080u16.to_be())), 8080);
        assert_eq!(port(0xFFFF_0000 | u32::from(443u16.to_be())), 443, "the upper half is undefined");
    }

    #[test]
    #[cfg(windows)]
    fn a_live_listener_and_its_connection_are_listed_with_their_owner() {
        let me = std::process::id();
        for bind in ["127.0.0.1:0", "[::1]:0"] {
            let Ok(server) = std::net::TcpListener::bind(bind) else { continue };
            let addr = server.local_addr().unwrap();
            let client = std::net::TcpStream::connect(addr).unwrap();
            let _held = server.accept().unwrap();
            let all = list();
            let l = all.iter().find(|c| c.kind == Kind::Listening && c.local_port == addr.port() && c.pid == me).expect("the listener");
            assert!(l.this_pc && !l.name.is_empty());
            let c = all.iter().find(|c| c.pid == me && c.local_port == client.local_addr().unwrap().port() && c.kind == Kind::Open).expect("the connection");
            assert_eq!((c.remote_port, c.state), (addr.port(), "established"));
            assert_eq!(c.remote, addr.ip().to_string());
        }
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let p = udp.local_addr().unwrap().port();
        assert!(list().iter().any(|c| c.proto == "udp" && c.local_port == p && c.pid == me));
    }
}
