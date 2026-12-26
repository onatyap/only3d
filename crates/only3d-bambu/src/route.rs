//! How a connection gets to the printer: straight to its address, or through the printer's
//! remote route ([`PrinterConfig::via`], a SOCKS5 proxy on a machine that can reach it).
//!
//! A network that routes to the printer (a VPN subnet route: Tailscale, WireGuard, ZeroTier)
//! needs nothing here: the printer keeps its address and every connection is direct. The proxy
//! is for when only one machine on the printer's network can be reached (`ssh -D`, Tailscale's
//! userspace SOCKS5 server, any SOCKS5 jump host). Every TCP connection only3d makes goes
//! through [`dial`]: MQTT, the FTPS control and data channels, and both camera streams, so
//! the printer keeps its address, serial, access code and pinned certificate on either route.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::config::PrinterConfig;
use crate::error::{Error, Result};
use crate::tls::tcp_connect;

/// The way a connection reached the printer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Route {
    /// Straight to the printer's address (its own network, or a VPN that routes to it).
    Direct,
    /// Through the printer's `via` proxy.
    Proxy,
}

impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Route::Direct => "direct",
            Route::Proxy => "via",
        }
    }
}

/// With a remote route set, how long the printer's own address gets before the route is tried.
const DIRECT_FIRST: Duration = Duration::from_secs(3);

/// A SOCKS5 proxy, from `socks5://[user:password@]host:port` (`socks5h://` is the same: the
/// proxy always resolves the printer's name).
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    pub auth: Option<(String, String)>,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

/// The address without the password.
impl std::fmt::Display for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match &self.auth {
            Some((user, _)) => write!(f, "socks5://{user}:********@{host}:{}", self.port),
            None => write!(f, "socks5://{host}:{}", self.port),
        }
    }
}

impl Proxy {
    pub fn parse(text: &str) -> Result<Proxy> {
        let bad = |why: &str| Error::InvalidConfig { detail: format!("via {text:?} {why}; it is a SOCKS5 proxy address like socks5://127.0.0.1:1055") };
        let t = text.trim();
        let rest = t.strip_prefix("socks5h://").or_else(|| t.strip_prefix("socks5://")).ok_or_else(|| bad("is not a socks5:// address"))?;
        let rest = rest.trim_end_matches('/');
        if rest.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/') {
            return Err(bad("contains invalid characters"));
        }
        let (auth, addr) = match rest.rsplit_once('@') {
            Some((a, addr)) => {
                let (user, pass) = a.split_once(':').unwrap_or((a, ""));
                if user.is_empty() || user.len() > 255 || pass.len() > 255 {
                    return Err(bad("has a user name or password SOCKS5 can't carry"));
                }
                (Some((user.to_string(), pass.to_string())), addr)
            }
            None => (None, rest),
        };
        let (host, port) = addr.rsplit_once(':').ok_or_else(|| bad("has no port"))?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let port: u16 = port.parse().ok().filter(|p| *p != 0).ok_or_else(|| bad("has no valid port"))?;
        if host.is_empty() {
            return Err(bad("has no host"));
        }
        Ok(Proxy { host: host.to_string(), port, auth })
    }

    /// A TCP connection to `host:port` made by the proxy (SOCKS5 CONNECT, RFC 1928/1929).
    pub fn connect(&self, host: &str, port: u16, timeout: Duration) -> Result<TcpStream> {
        let unreachable = |source: io::Error| Error::Unreachable { host: host.to_string(), port, source };
        let via = |e: io::Error| io::Error::new(e.kind(), format!("through {self}: {e}"));
        let mut s = match tcp_connect(&self.host, self.port, timeout) {
            Ok(s) => s,
            Err(Error::Unreachable { source, .. }) => return Err(unreachable(io::Error::new(source.kind(), format!("the proxy {self} doesn't answer: {source}")))),
            Err(e) => return Err(e),
        };
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        self.handshake(&mut s, host, port).map_err(|e| unreachable(via(e)))?;
        s.set_read_timeout(None)?;
        s.set_write_timeout(None)?;
        Ok(s)
    }

    fn handshake(&self, s: &mut TcpStream, host: &str, port: u16) -> io::Result<()> {
        let other = |m: String| io::Error::other(m);
        s.write_all(if self.auth.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] })?;
        let mut r = [0u8; 2];
        s.read_exact(&mut r)?;
        if r[0] != 5 {
            return Err(other("it is not a SOCKS5 proxy".into()));
        }
        match (r[1], &self.auth) {
            (0, _) => {}
            (2, Some((user, pass))) => {
                let mut m = vec![1, user.len() as u8];
                m.extend_from_slice(user.as_bytes());
                m.push(pass.len() as u8);
                m.extend_from_slice(pass.as_bytes());
                s.write_all(&m)?;
                s.read_exact(&mut r)?;
                if r[1] != 0 {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the proxy refused the user name or password"));
                }
            }
            _ => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the proxy wants a sign-in only3d can't give (a user name and password go in the address: socks5://user:password@host:port)")),
        }
        let mut m = vec![5, 1, 0];
        match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => {
                m.push(1);
                m.extend_from_slice(&ip.octets());
            }
            Ok(IpAddr::V6(ip)) => {
                m.push(4);
                m.extend_from_slice(&ip.octets());
            }
            Err(_) => {
                let name = host.as_bytes();
                if name.len() > 255 {
                    return Err(other("the printer's host name is too long".into()));
                }
                m.push(3);
                m.push(name.len() as u8);
                m.extend_from_slice(name);
            }
        }
        m.extend_from_slice(&port.to_be_bytes());
        s.write_all(&m)?;
        let mut head = [0u8; 4];
        s.read_exact(&mut head)?;
        if head[1] != 0 {
            let (kind, why) = match head[1] {
                2 => (io::ErrorKind::PermissionDenied, "the proxy's rules don't allow this connection"),
                3 => (io::ErrorKind::NetworkUnreachable, "the proxy has no route to the printer's network"),
                4 => (io::ErrorKind::HostUnreachable, "the proxy can't reach the printer"),
                5 => (io::ErrorKind::ConnectionRefused, "the printer refused the connection"),
                6 => (io::ErrorKind::TimedOut, "the proxy's connection to the printer timed out"),
                _ => (io::ErrorKind::Other, "the proxy failed to connect"),
            };
            return Err(io::Error::new(kind, format!("{why} (SOCKS5 reply {})", head[1])));
        }
        // the bound address, which nothing needs
        let left = match head[3] {
            1 => 4,
            4 => 16,
            3 => {
                let mut n = [0u8; 1];
                s.read_exact(&mut n)?;
                n[0] as usize
            }
            t => return Err(other(format!("unexpected SOCKS5 address type {t}"))),
        };
        let mut skip = vec![0u8; left + 2];
        s.read_exact(&mut skip)
    }
}

/// The route that last worked for each printer address, so a session doesn't wait for the
/// printer's own address to time out before every connection.
fn last_route() -> &'static Mutex<HashMap<String, Route>> {
    static LAST: OnceLock<Mutex<HashMap<String, Route>>> = OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// One connection over one route.
pub fn dial_route(cfg: &PrinterConfig, route: Route, port: u16, timeout: Duration) -> Result<TcpStream> {
    let host = cfg.host_trimmed();
    match route {
        Route::Direct => tcp_connect(host, port, timeout),
        Route::Proxy => match cfg.proxy()? {
            Some(p) => p.connect(host, port, timeout),
            None => Err(Error::InvalidConfig { detail: "the printer has no remote route (via)".into() }),
        },
    }
}

/// Connect to the printer's `port`: straight to its address, and when that doesn't answer,
/// through its remote route if it has one. The route that worked is tried first next time.
pub fn dial(cfg: &PrinterConfig, port: u16, timeout: Duration) -> Result<(TcpStream, Route)> {
    if cfg.proxy()?.is_none() {
        return dial_route(cfg, Route::Direct, port, timeout).map(|s| (s, Route::Direct));
    }
    let key = cfg.host_trimmed().to_string();
    let first = last_route().lock().ok().and_then(|m| m.get(&key).copied()).unwrap_or(Route::Direct);
    let second = if first == Route::Direct { Route::Proxy } else { Route::Direct };
    let budget = |r: Route| if r == Route::Direct { timeout.min(DIRECT_FIRST) } else { timeout };
    let first_err = match dial_route(cfg, first, port, budget(first)) {
        Ok(s) => return Ok((s, first)),
        Err(e) => e,
    };
    match dial_route(cfg, second, port, budget(second)) {
        Ok(s) => {
            if let Ok(mut m) = last_route().lock() {
                m.insert(key, second);
            }
            Ok((s, second))
        }
        Err(second_err) => {
            let text = |e: &Error| match e {
                Error::Unreachable { source, .. } => source.to_string(),
                e => e.to_string(),
            };
            let (direct, proxy) = if first == Route::Direct { (&first_err, &second_err) } else { (&second_err, &first_err) };
            Err(Error::Unreachable {
                host: key,
                port,
                source: io::Error::new(io::ErrorKind::HostUnreachable, format!("directly: {}; {}", text(direct), text(proxy))),
            })
        }
    }
}

/// A port on this computer that carries connections to one of the printer's ports through
/// the remote route, for a program that can't use the proxy itself (ffmpeg and the camera's
/// RTSPS stream). It closes when dropped.
pub struct LocalForward {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Drop for LocalForward {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn pipe(mut from: TcpStream, mut to: TcpStream) {
    let _ = io::copy(&mut from, &mut to);
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}

pub fn forward_local(cfg: &PrinterConfig, port: u16, timeout: Duration) -> Result<LocalForward> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (cfg, stopped) = (cfg.clone(), stop.clone());
    std::thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            let Ok((local, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let cfg = cfg.clone();
            std::thread::spawn(move || {
                let _ = local.set_nonblocking(false);
                let _ = local.set_nodelay(true);
                let Ok(remote) = dial_route(&cfg, Route::Proxy, port, timeout) else { return };
                let (Ok(l2), Ok(r2)) = (local.try_clone(), remote.try_clone()) else { return };
                std::thread::spawn(move || pipe(l2, remote));
                pipe(r2, local);
            });
        }
    });
    Ok(LocalForward { addr, stop })
}

/// `host:port` as a URL or a socket address takes it (IPv6 in brackets).
pub fn host_port(host: &str, port: u16) -> String {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Whether `host:port` resolves at all (a name the proxy must resolve doesn't, here).
pub fn resolves(host: &str, port: u16) -> bool {
    host_port(host, port).to_socket_addrs().map(|mut a| a.next().is_some()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_addresses() {
        let p = Proxy::parse("socks5://127.0.0.1:1055").unwrap();
        assert_eq!((p.host.as_str(), p.port, p.auth.clone()), ("127.0.0.1", 1055, None));
        let p = Proxy::parse(" socks5h://me:s3cret@jump.example:1080/ ").unwrap();
        assert_eq!((p.host.as_str(), p.port), ("jump.example", 1080));
        assert_eq!(p.auth, Some(("me".into(), "s3cret".into())));
        assert_eq!(p.to_string(), "socks5://me:********@jump.example:1080", "the password is never shown");
        assert_eq!(Proxy::parse("socks5://[::1]:1080").unwrap().host, "::1");
        for bad in ["127.0.0.1:1055", "http://127.0.0.1:1055", "socks5://127.0.0.1", "socks5://:1080", "socks5://h:0", "socks5://h:1080/x y"] {
            assert_eq!(Proxy::parse(bad).unwrap_err().code(), "invalid_config", "{bad}");
        }
    }

    #[test]
    fn host_and_port_text() {
        assert_eq!(host_port("192.168.1.20", 322), "192.168.1.20:322");
        assert_eq!(host_port("[fd7a::1]", 322), "[fd7a::1]:322");
        assert_eq!(host_port("printer.lan", 322), "printer.lan:322");
    }
}
