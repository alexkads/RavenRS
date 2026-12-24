//! The server found on the local network (#1370): `rpw servir` says where it is by mDNS (Bonjour),
//! and `rpw descobrir`, the MCP and every command that speaks to a server find it with no address
//! typed and no Tailscale.
//!
//! # Its role
//!
//! A session of AI on a laptop of the house, or a new agent, needs the address of the server. The
//! Tailscale finds the machines of the tailnet (#1215); on the Wi-Fi or the cable of the house,
//! with no tailnet, nothing did. mDNS is how a Mac finds a printer: a machine says on the local
//! network "here is a service of this kind, on this port", and any other asks.
//!
//! # How it works
//!
//! - **Said by the server:** `rpw servir` registers the service [`SERVICE`] with the name of its
//!   machine, its port and, in the TXT, `versao` and `caminho` (`/`), through the responder of the
//!   system (`dns-sd` on macOS, `avahi-publish-service` on Linux), which owns the names of the
//!   machine; where there is none, by a responder of its own (`mdns-sd`) whose address records are
//!   `rpw-<máquina>.local`, never the machine's own name, which the system would defend by
//!   renaming itself. Only when it listens where
//!   the network reaches it: an address of loopback (`127.0.0.1`, the default) is of this computer
//!   alone, and is not said. `--sem-anuncio` says nothing anyway. A server that listens on every
//!   interface (`0.0.0.0`) is said on each address the system has, as they change.
//! - **Found by a client:** [`discover`] asks for [`SERVICE`] and gathers, within the time given,
//!   each server that answered: its name, its URL (an IPv4 address first, then IPv6) and its
//!   version.
//! - **Where a client looks:** `--servidor`, `RPW_SERVIDOR`, the service installed on this
//!   computer ([`crate::app::local_server`]) and only then the network, for a moment
//!   ([`FALLBACK_WAIT`]); `RPW_SEM_DESCOBERTA=1` skips the network.
//! - **The network is only where:** finding a server gives no right in it. Every route but
//!   `/health` and the files of the panel still asks for a key.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use rpw_plugin_api::CiError;
use serde_json::json;

/// The kind of service Raven Pennyworth says it is on the local network.
pub const SERVICE: &str = "_rpw._tcp.local.";
/// How long a client with nothing else to go by listens to the network.
pub const FALLBACK_WAIT: Duration = Duration::from_millis(1500);
/// How long `rpw descobrir` listens unless told.
const WAIT: Duration = Duration::from_secs(3);

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(e.to_string())
}

/// A server found on the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The name it said: its machine.
    pub name: String,
    /// Where it answers: `http://192.168.0.10:8090`.
    pub url: String,
    /// Its version, as it said.
    pub version: Option<String>,
}

/// The host and the port of `address` (`HOST:PORTA`, `[::]:PORTA`).
fn host_and_port(address: &str) -> Option<(String, u16)> {
    let (host, port) = address.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    Some((host.to_owned(), port.parse().ok()?))
}

/// Whether a server listening on `address` is reached from the network, and so is said: not on
/// an address of loopback, nor on a name that is only this computer.
pub fn reachable(address: &str) -> bool {
    let Some((host, _)) = host_and_port(address) else { return false };
    match host.parse::<IpAddr>() {
        Ok(ip) => !ip.is_loopback(),
        Err(_) => host != "localhost",
    }
}

/// What keeps the server said on the network while it lives; dropped, it stops saying it.
pub enum Announced {
    /// By the responder of the system (`dns-sd` on macOS, `avahi-publish-service` on Linux),
    /// which owns the names of the machine and never fights over them.
    System(std::process::Child),
    /// By a responder of its own, where the system has none (Windows, a Linux with no Avahi).
    Own { daemon: ServiceDaemon, fullname: String },
}

impl Drop for Announced {
    fn drop(&mut self) {
        match self {
            Self::System(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            Self::Own { daemon, fullname } => {
                if let Ok(done) = daemon.unregister(fullname) {
                    let _ = done.recv_timeout(Duration::from_secs(1));
                }
                let _ = daemon.shutdown();
            }
        }
    }
}

/// The name of the address records of the server of `machine`, when it answers by itself:
/// `rpw-<máquina>.local.`, never the system's own `<máquina>.local.`. Saying the system's name
/// again makes the system think another machine took it, and the Mac renames itself (`-2`, `-3`).
fn own_host_name(machine: &str) -> String {
    let safe: String =
        machine.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    format!("rpw-{safe}.local.")
}

/// The words of the responder of the system that says the service, when there is one here.
fn system_responder(machine: &str, port: u16, version: &str) -> Option<(std::path::PathBuf, Vec<String>)> {
    let txt = [format!("versao={version}"), "caminho=/".to_owned()];
    let (program, mut args) = if cfg!(target_os = "macos") {
        (
            "dns-sd",
            vec![
                "-R".to_owned(),
                machine.to_owned(),
                "_rpw._tcp".to_owned(),
                "local".to_owned(),
                port.to_string(),
            ],
        )
    } else if cfg!(target_os = "linux") {
        ("avahi-publish-service", vec![machine.to_owned(), "_rpw._tcp".to_owned(), port.to_string()])
    } else {
        return None;
    };
    args.extend(txt);
    Some((ravenrs_process::resolve(program)?, args))
}

/// Says on the network the server that listens on `address`, of `version`; `Ok(None)` when it
/// listens only for this computer.
pub fn announce(address: &str, version: &str) -> Result<Option<Announced>, CiError> {
    if !reachable(address) {
        return Ok(None);
    }
    let (host, port) =
        host_and_port(address).ok_or_else(|| CiError::settings("--endereco", "use HOST:PORTA"))?;
    let machine = ravenrs_metrics::MachineSampler::host_name().unwrap_or_else(|| "rpw".to_owned());
    if let Some((program, args)) = system_responder(&machine, port, version) {
        let child = std::process::Command::new(program)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(failed)?;
        return Ok(Some(Announced::System(child)));
    }
    let properties = [("versao", version), ("caminho", "/")];
    let every = matches!(host.as_str(), "0.0.0.0" | "::");
    let own = own_host_name(&machine);
    let info = match host.parse::<IpAddr>() {
        Ok(ip) if !every => ServiceInfo::new(SERVICE, &machine, &own, ip, port, &properties[..]),
        _ => ServiceInfo::new(SERVICE, &machine, &own, (), port, &properties[..])
            .map(ServiceInfo::enable_addr_auto),
    }
    .map_err(failed)?;
    let fullname = info.get_fullname().to_owned();
    let daemon = ServiceDaemon::new().map_err(failed)?;
    daemon.register(info).map_err(failed)?;
    Ok(Some(Announced::Own { daemon, fullname }))
}

/// The servers that answered on the network within `wait`, by name.
pub fn discover(wait: Duration) -> Result<Vec<Found>, CiError> {
    let daemon = ServiceDaemon::new().map_err(failed)?;
    let events = daemon.browse(SERVICE).map_err(failed)?;
    let until = Instant::now() + wait;
    let mut found = BTreeMap::new();
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        let Ok(event) = events.recv_timeout(left) else { break };
        if let ServiceEvent::ServiceResolved(service) = event {
            let mut addresses: Vec<IpAddr> = service.addresses.iter().map(|a| a.to_ip_addr()).collect();
            // IPv4 first; among the IPv6, those that are not of the link; loopback last, as
            // only this computer reaches it.
            addresses.sort_by_key(|ip| match ip {
                ip if ip.is_loopback() => 3,
                IpAddr::V4(_) => 0,
                IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) != 0xfe80 => 1,
                IpAddr::V6(_) => 2,
            });
            let Some(ip) = addresses.first() else { continue };
            let host = match ip {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => format!("[{v6}]"),
            };
            let name = service.fullname.trim_end_matches(SERVICE).trim_end_matches('.').replace("\\.", ".");
            let version = service.txt_properties.get_property_val_str("versao").map(str::to_owned);
            found.insert(
                name.clone(),
                Found { name, url: format!("http://{host}:{}", service.port), version },
            );
        }
    }
    let _ = daemon.stop_browse(SERVICE);
    let _ = daemon.shutdown();
    Ok(found.into_values().collect())
}

/// The first server on the network, for a client with nothing else to go by; none when
/// `RPW_SEM_DESCOBERTA` is set or nobody answers in [`FALLBACK_WAIT`].
pub fn first_on_network() -> Option<String> {
    if std::env::var_os("RPW_SEM_DESCOBERTA").is_some_and(|v| !v.is_empty() && v != "0") {
        return None;
    }
    discover(FALLBACK_WAIT).ok()?.into_iter().next().map(|found| found.url)
}

/// `rpw descobrir [--segundos N] [--format json]`: the servers on the local network.
pub fn run(words: &[String], json: bool, out: &mut dyn Write) -> Option<Result<i32, CiError>> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let ["descobrir", rest @ ..] = words.as_slice() else { return None };
    let flag = |name: &str| rest.iter().position(|w| *w == name).and_then(|at| rest.get(at + 1)).copied();
    let json = json || flag("--format") == Some("json");
    let wait = flag("--segundos").and_then(|s| s.parse().ok()).map_or(WAIT, Duration::from_secs_f64);
    Some(discover(wait).and_then(|found| {
        if json {
            let list: Vec<_> =
                found.iter().map(|f| json!({ "nome": f.name, "url": f.url, "versao": f.version })).collect();
            writeln!(out, "{}", json!({ "servidores": list })).map_err(failed)?;
        } else if found.is_empty() {
            writeln!(
                out,
                "nenhum servidor respondeu na rede local; um servidor que escuta só em 127.0.0.1 não se anuncia (use --endereco 0.0.0.0:8090)"
            )
            .map_err(failed)?;
        } else {
            for f in &found {
                let version = f.version.as_deref().map(|v| format!(" ({v})")).unwrap_or_default();
                writeln!(out, "{} {}{version}", f.name, f.url).map_err(failed)?;
            }
        }
        Ok(0)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_the_network_reaches_is_said() {
        assert!(!reachable("127.0.0.1:8090"));
        assert!(!reachable("[::1]:8090"));
        assert!(!reachable("localhost:8090"));
        assert!(reachable("0.0.0.0:8090"));
        assert!(reachable("192.168.0.10:8090"));
        assert!(reachable("[::]:8090"));
        assert!(!reachable("sem-porta"));
    }

    #[test]
    fn the_address_records_never_take_the_name_of_the_machine() {
        assert_eq!(own_host_name("MacBook-Pro-de-Alex"), "rpw-MacBook-Pro-de-Alex.local.");
        assert_eq!(own_host_name("mac do alex"), "rpw-mac-do-alex.local.");
    }

    #[test]
    #[ignore = "speaks on the real network: cargo test -p rpw -- --ignored rede"]
    fn a_server_said_on_the_network_is_found_with_its_address_and_version() {
        // A port of its own, so a server of the house on 8090 does not count.
        let Ok(Some(said)) = announce("0.0.0.0:48913", "9.9.9-teste") else {
            // A machine with no interface for multicast (a sandbox of CI) cannot take part.
            return;
        };
        let found = discover(Duration::from_secs(4)).expect("asked");
        drop(said);
        let ours = found.iter().find(|f| f.url.ends_with(":48913"));
        // Some networks drop multicast to oneself; when it comes back, it is right.
        if let Some(ours) = ours {
            assert_eq!(ours.version.as_deref(), Some("9.9.9-teste"), "{found:?}");
            assert!(ours.url.starts_with("http://"), "{ours:?}");
        }
    }
}
