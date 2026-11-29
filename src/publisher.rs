// SPDX-License-Identifier: GPL-3.0-only
use crate::control::{self, Connection};
use crate::error::{Error, ErrorCode, Result};
use crate::json::Json;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct ServiceKey {
    protocol: String,
    address: [u8; 4],
    port: u16,
}

#[derive(Clone, Debug)]
struct Service {
    key: ServiceKey,
    inode: u64,
}

impl Service {
    fn host_address(&self) -> SocketAddrV4 {
        let address = if self.key.address[0] == 127 {
            Ipv4Addr::from(self.key.address)
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        SocketAddrV4::new(address, self.key.port)
    }

    fn to_json(&self) -> Json {
        Json::object([
            ("protocol", Json::string(&self.key.protocol)),
            (
                "address",
                Json::string(Ipv4Addr::from(self.key.address).to_string()),
            ),
            ("port", Json::Number(self.key.port as u64)),
            ("inode", Json::Number(self.inode)),
        ])
    }
}

enum Published {
    Tcp(TcpListener),
    Udp {
        socket: UdpSocket,
        clients: BTreeMap<SocketAddr, UdpClient>,
    },
}

struct UdpClient {
    tunnel: TcpStream,
    last_used: Instant,
}

impl Drop for UdpClient {
    fn drop(&mut self) {
        let _ = self.tunnel.shutdown(Shutdown::Both);
    }
}

struct Conflicted {
    first_seen: Instant,
    last_attempt: Instant,
    reason: String,
    stopped: bool,
}

pub struct Publisher {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Publisher {
    /// A host port can be briefly unavailable: a killed VM keeps its listener reserved on
    /// Windows for minutes, and another program may be restarting. Stop the owning guest
    /// service only after the conflict outlives this grace period.
    const DEFAULT_GRACE: Duration = Duration::from_secs(120);

    pub fn start(control_port: u16, status_path: PathBuf) -> Result<Self> {
        Self::start_with_grace(control_port, status_path, Self::DEFAULT_GRACE)
    }

    pub fn start_with_grace(
        control_port: u16,
        status_path: PathBuf,
        grace: Duration,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("agent-vm-publisher".into())
            .spawn(move || {
                let mut worker = Worker {
                    control_port,
                    status_path,
                    stop: thread_stop,
                    published: BTreeMap::new(),
                    conflicts: BTreeMap::new(),
                    conflict_grace: grace,
                };
                worker.run();
            })
            .map_err(|error| Error::io("start service publisher", error))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    control_port: u16,
    status_path: PathBuf,
    stop: Arc<AtomicBool>,
    published: BTreeMap<ServiceKey, Published>,
    conflicts: BTreeMap<ServiceKey, Conflicted>,
    conflict_grace: Duration,
}

impl Worker {
    fn run(&mut self) {
        let mut last_scan = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .unwrap_or_else(Instant::now);
        while !self.stop.load(Ordering::Acquire) {
            if last_scan.elapsed() >= Duration::from_millis(750) {
                match self.scan() {
                    Ok(services) => self.reconcile(services),
                    Err(_) => {
                        if !self.published.is_empty() || !self.conflicts.is_empty() {
                            self.published.clear();
                            self.conflicts.clear();
                        }
                    }
                }
                let _ = self.write_status();
                last_scan = Instant::now();
            }
            self.poll_tcp();
            self.poll_udp();
            std::thread::sleep(Duration::from_millis(20));
        }
        self.published.clear();
    }

    fn scan(&self) -> Result<BTreeMap<ServiceKey, Service>> {
        let response = Connection::connect(self.control_port, 2)?
            .call(Json::object([("op", Json::string("enumerate"))]))?;
        let services = response
            .get("services")
            .and_then(Json::as_array)
            .ok_or_else(|| Error::new(ErrorCode::Remote, "enumerate response lacks services"))?;
        let mut output = BTreeMap::new();
        for value in services {
            let protocol = value
                .get("protocol")
                .and_then(Json::as_str)
                .unwrap_or_default();
            if protocol != "tcp" && protocol != "udp" {
                continue;
            }
            let address = value
                .get("address")
                .and_then(Json::as_str)
                .and_then(|text| text.parse::<Ipv4Addr>().ok())
                .ok_or_else(|| Error::new(ErrorCode::Remote, "invalid service IPv4"))?;
            let port = value
                .get("port")
                .and_then(Json::as_u64)
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port != 0)
                .ok_or_else(|| Error::new(ErrorCode::Remote, "invalid service port"))?;
            let inode = value
                .get("inode")
                .and_then(Json::as_u64)
                .ok_or_else(|| Error::new(ErrorCode::Remote, "invalid service inode"))?;
            let key = ServiceKey {
                protocol: protocol.to_owned(),
                address: address.octets(),
                port,
            };
            output.insert(key.clone(), Service { key, inode });
        }
        Ok(output)
    }

    fn reconcile(&mut self, services: BTreeMap<ServiceKey, Service>) {
        self.published.retain(|key, _| services.contains_key(key));
        self.conflicts.retain(|key, conflict| {
            services.contains_key(key)
                || (conflict.stopped && conflict.last_attempt.elapsed() < Duration::from_secs(30))
        });
        for (key, service) in services {
            if self.published.contains_key(&key) {
                continue;
            }
            if self
                .conflicts
                .get(&key)
                .is_some_and(|state| state.last_attempt.elapsed() < Duration::from_secs(2))
            {
                continue;
            }
            let address = service.host_address();
            let result = if key.protocol == "tcp" {
                TcpListener::bind(address).map(|listener| {
                    let _ = listener.set_nonblocking(true);
                    Published::Tcp(listener)
                })
            } else {
                UdpSocket::bind(address).map(|socket| {
                    let _ = socket.set_nonblocking(true);
                    Published::Udp {
                        socket,
                        clients: BTreeMap::new(),
                    }
                })
            };
            match result {
                Ok(endpoint) => {
                    eprintln!(
                        "agent-vm: published {} {} -> guest {}:{}",
                        key.protocol,
                        address,
                        Ipv4Addr::from(key.address),
                        key.port
                    );
                    self.published.insert(key, endpoint);
                    self.conflicts.remove(&service.key);
                }
                Err(error) => {
                    let conflict = error.kind() == std::io::ErrorKind::AddrInUse;
                    let reason = format!("cannot bind host {}: {}", address, error);
                    let (first_seen, already_stopped) = match self.conflicts.get(&key) {
                        Some(state) => (state.first_seen, state.stopped),
                        None => (Instant::now(), false),
                    };
                    let stop_service =
                        conflict && !already_stopped && first_seen.elapsed() >= self.conflict_grace;
                    if stop_service {
                        let request = Json::object([
                            ("op", Json::string("kill")),
                            ("service", service.to_json()),
                        ]);
                        match Connection::connect(self.control_port, 5)
                            .and_then(|mut connection| connection.call(request))
                        {
                            Ok(_) => eprintln!(
                                "agent-vm: {}; stopped the owning guest service; VM remains running",
                                reason
                            ),
                            Err(kill_error) => eprintln!(
                                "agent-vm: {}; additionally could not stop guest service: {}",
                                reason, kill_error.message
                            ),
                        }
                    } else if conflict {
                        eprintln!("agent-vm: {}; retrying the bind", reason);
                    } else {
                        eprintln!(
                            "agent-vm: {}; will retry without stopping the guest",
                            reason
                        );
                    }
                    self.conflicts.insert(
                        key,
                        Conflicted {
                            first_seen,
                            last_attempt: Instant::now(),
                            reason,
                            stopped: already_stopped || stop_service,
                        },
                    );
                }
            }
        }
    }

    fn poll_tcp(&mut self) {
        if self.stop.load(Ordering::Acquire) {
            return;
        }
        let keys: Vec<_> = self.published.keys().cloned().collect();
        for key in keys {
            let Some(Published::Tcp(listener)) = self.published.get(&key) else {
                continue;
            };
            loop {
                match listener.accept() {
                    Ok((stream, _)) => spawn_tcp(self.control_port, &key, stream),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
    }

    fn poll_udp(&mut self) {
        let keys: Vec<_> = self.published.keys().cloned().collect();
        for key in keys {
            let Some(Published::Udp { socket, clients }) = self.published.get_mut(&key) else {
                continue;
            };
            loop {
                let mut buffer = [0u8; 65535];
                match socket.recv_from(&mut buffer) {
                    Ok((size, remote)) => {
                        if let std::collections::btree_map::Entry::Vacant(entry) =
                            clients.entry(remote)
                        {
                            match udp_client(self.control_port, &key, socket, remote) {
                                Ok(tunnel) => {
                                    entry.insert(UdpClient {
                                        tunnel,
                                        last_used: Instant::now(),
                                    });
                                }
                                Err(error) => {
                                    eprintln!("agent-vm: UDP tunnel failed: {}", error.message);
                                    continue;
                                }
                            }
                        }
                        let client = clients.get_mut(&remote).unwrap();
                        client.last_used = Instant::now();
                        if control::write_chunk(&mut client.tunnel, &buffer[..size])
                            .and_then(|_| client.tunnel.flush().map_err(Error::from))
                            .is_err()
                        {
                            clients.remove(&remote);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
            clients.retain(|_, client| client.last_used.elapsed() < Duration::from_secs(120));
        }
    }

    fn write_status(&self) -> Result<()> {
        let mut entries = Vec::new();
        for (key, endpoint) in &self.published {
            let protocol = match endpoint {
                Published::Tcp(_) => "tcp",
                Published::Udp { .. } => "udp",
            };
            let address = if key.address[0] == 127 {
                Ipv4Addr::from(key.address)
            } else {
                Ipv4Addr::UNSPECIFIED
            };
            entries.push(Json::object([
                ("protocol", Json::string(protocol)),
                (
                    "guest",
                    Json::string(format!("{}:{}", Ipv4Addr::from(key.address), key.port)),
                ),
                ("host", Json::string(format!("{}:{}", address, key.port))),
                ("state", Json::string("published")),
            ]));
        }
        for (key, conflict) in &self.conflicts {
            entries.push(Json::object([
                ("protocol", Json::string(&key.protocol)),
                (
                    "guest",
                    Json::string(format!("{}:{}", Ipv4Addr::from(key.address), key.port)),
                ),
                ("host", Json::String("not-bound".into())),
                (
                    "state",
                    Json::string(if conflict.stopped {
                        "guest-stopped-host-conflict"
                    } else {
                        "host-port-conflict-retrying"
                    }),
                ),
                ("error", Json::string(&conflict.reason)),
            ]));
        }
        let document = Json::object([("services", Json::Array(entries))]).render();
        if let Some(parent) = self.status_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::io("create ports status directory", error))?;
        }
        let temporary = self.status_path.with_extension("tmp");
        std::fs::write(&temporary, document + "\n")
            .map_err(|error| Error::io("write ports status replacement", error))?;
        crate::platform::replace_file(&temporary, &self.status_path)
    }
}

fn tunnel_request(key: &ServiceKey) -> Json {
    Json::object([
        ("op", Json::string("connect")),
        ("protocol", Json::string(&key.protocol)),
        (
            "address",
            Json::string(Ipv4Addr::from(key.address).to_string()),
        ),
        ("port", Json::Number(key.port as u64)),
    ])
}

fn spawn_tcp(control_port: u16, key: &ServiceKey, external: TcpStream) {
    // The listener is non-blocking so the poll loop can drain it, but on Windows an
    // accepted socket inherits that mode: io::copy would fail with WouldBlock at once
    // and every published connection would close immediately.
    if let Err(error) = external.set_nonblocking(false) {
        eprintln!("agent-vm: cannot set the published connection blocking: {error}");
        return;
    }
    let key = key.clone();
    let _ = std::thread::Builder::new()
        .name("agent-vm-tcp".into())
        .spawn(move || {
            let result = Connection::connect(control_port, 5)
                .and_then(|connection| connection.tunnel(tunnel_request(&key)));
            let guest = match result {
                Ok(guest) => guest,
                Err(error) => {
                    // Without this the client only sees an instant close and the
                    // reason is recorded nowhere.
                    eprintln!(
                        "agent-vm: TCP tunnel to guest {}:{} failed: {}",
                        Ipv4Addr::from(key.address),
                        key.port,
                        error.message
                    );
                    return;
                }
            };
            let mut external_reader = match external.try_clone() {
                Ok(value) => value,
                Err(_) => return,
            };
            let mut guest_writer = match guest.try_clone() {
                Ok(value) => value,
                Err(_) => return,
            };
            let thread = std::thread::spawn(move || {
                let _ = std::io::copy(&mut external_reader, &mut guest_writer);
                let _ = guest_writer.shutdown(Shutdown::Write);
            });
            let mut guest_reader = guest;
            let mut external_writer = external;
            let _ = std::io::copy(&mut guest_reader, &mut external_writer);
            let _ = external_writer.shutdown(Shutdown::Write);
            let _ = thread.join();
        });
}

fn udp_client(
    control_port: u16,
    key: &ServiceKey,
    socket: &UdpSocket,
    remote: SocketAddr,
) -> Result<TcpStream> {
    let stream = Connection::connect(control_port, 5)?.tunnel(tunnel_request(key))?;
    let mut reader = stream
        .try_clone()
        .map_err(|error| Error::io("clone UDP tunnel", error))?;
    let sender = socket
        .try_clone()
        .map_err(|error| Error::io("clone published UDP socket", error))?;
    std::thread::Builder::new()
        .name("agent-vm-udp-reply".into())
        .spawn(move || loop {
            let mut length = [0u8; 4];
            if reader.read_exact(&mut length).is_err() {
                break;
            }
            let length = u32::from_be_bytes(length) as usize;
            if length == 0 || length > 65535 {
                break;
            }
            let mut data = vec![0u8; length];
            if reader.read_exact(&mut data).is_err() {
                break;
            }
            if sender.send_to(&data, remote).is_err() {
                break;
            }
        })
        .map_err(|error| Error::io("start UDP reply pump", error))?;
    Ok(stream)
}

pub fn read_status(path: &Path) -> Result<Json> {
    match std::fs::read_to_string(path) {
        Ok(text) => Json::parse(&text),
        // A VM that has not enumerated any guest socket yet writes no status file.
        // That is an empty answer, not a failure, so `ports` stays usable.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(Json::object([("services", Json::Array(Vec::new()))]))
        }
        Err(error) => Err(Error::io(
            format!("read ports status {}", path.display()),
            error,
        )),
    }
}

#[cfg(test)]
mod status_tests {
    use super::read_status;
    use crate::json::Json;

    #[test]
    fn absent_ports_status_reads_as_empty() {
        let path =
            std::env::temp_dir().join(format!("agent-vm-ports-absent-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let status = read_status(&path)
            .expect("a VM that has not published anything yet has no status file");
        assert!(status
            .get("services")
            .and_then(Json::as_array)
            .unwrap()
            .is_empty());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    struct Children(Vec<Child>);
    impl Drop for Children {
        fn drop(&mut self) {
            for child in &mut self.0 {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn free_port() -> u16 {
        TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn service(port: u16) -> Child {
        Command::new("python3")
            .arg("tests/echo_service.py")
            .arg(port.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn host_tcp_udp_publishing_and_conflict_scoping() {
        let guest_port = free_port();
        let port = free_port();
        let control_port = free_port();
        let conflict_guest_port = free_port();
        let conflict_port = free_port();
        assert_ne!(port, guest_port);
        assert_ne!(conflict_port, conflict_guest_port);
        let occupied =
            TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, conflict_port)).unwrap();
        let directory = std::env::temp_dir().join(format!(
            "agent-vm-publisher-test-{}-{}",
            std::process::id(),
            port
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let first_service = service(guest_port);
        let second_service = service(conflict_guest_port);
        let service_pid = second_service.id();
        let allowed_pids = format!("{},{}", first_service.id(), second_service.id());
        let agent = Command::new("python3")
            .arg("guest/agent-control")
            .env("AGENT_CONTROL_WORKDIR", &directory)
            .env("AGENT_CONTROL_PORT", control_port.to_string())
            .env(
                "AGENT_CONTROL_ALLOWED_PORTS",
                format!("{},{}", guest_port, conflict_guest_port),
            )
            .env("AGENT_CONTROL_ALLOWED_SERVICE_PIDS", allowed_pids)
            .env(
                "AGENT_CONTROL_TEST_PORT_MAP",
                format!(
                    "{}:{},{}:{}",
                    port, guest_port, conflict_port, conflict_guest_port
                ),
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let children = Children(vec![first_service, second_service, agent]);
        std::thread::sleep(Duration::from_millis(250));
        let status = directory.join("ports.json");
        let publisher =
            Publisher::start_with_grace(control_port, status.clone(), Duration::ZERO).unwrap();
        // The conflict path is exercised with no grace period so the documented stop
        // behaviour stays observable in a test.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(value) = read_status(&status) {
                if value
                    .get("services")
                    .and_then(Json::as_array)
                    .is_some_and(|values| {
                        values.iter().any(|entry| {
                            entry.get("state").and_then(Json::as_str) == Some("published")
                        })
                    })
                {
                    break;
                }
            }
            assert!(
                Instant::now() < deadline,
                "publisher did not publish test service"
            );
            std::thread::sleep(Duration::from_millis(50));
        }

        let mut tcp = TcpStream::connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).unwrap();
        tcp.write_all(b"host").unwrap();
        let mut reply = [0u8; 8];
        tcp.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"tcp:host");

        let udp = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        udp.send_to(b"host", SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))
            .unwrap();
        let mut reply = [0u8; 8];
        udp.recv_from(&mut reply).unwrap();
        assert_eq!(&reply, b"udp:host");

        std::thread::sleep(Duration::from_secs(4));
        let status = read_status(&status).unwrap();
        assert!(status
            .get("services")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .any(|entry| entry
                .get("state")
                .and_then(Json::as_str)
                .is_some_and(|state| state.contains("conflict"))));
        let mut killed = false;
        for _ in 0..20 {
            let text = format!("/proc/{}/status", service_pid);
            if std::fs::read_to_string(text)
                .map(|text| text.contains("State:\tZ") || text.contains("State:\tX"))
                .unwrap_or(true)
            {
                killed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(killed, "the conflicting guest service was not stopped");
        let mut probe = Connection::connect(control_port, 2).unwrap();
        assert!(probe
            .call(Json::object([("op", Json::string("health"))]))
            .is_ok());
        drop(occupied);
        drop(publisher);
        drop(children);
        let _ = std::fs::remove_dir_all(directory);
    }
}
