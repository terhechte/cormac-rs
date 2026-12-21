//! Trusted-device management lives exclusively on the native side. Possession
//! of an invite permits one approval request, never access to workspace data.
use super::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use cormac_link::{ALPN, Hello, MAX_REQUEST, Reader, TEXT, send};
use iroh::{
    Endpoint, SecretKey, Watcher,
    endpoint::{Connection, presets},
};
use std::io::{self, Error, Write};
use tokio::{sync::Semaphore, time::timeout};

const LIFETIME: Duration = Duration::from_secs(180);
type Shared = Arc<Mutex<Access>>;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Identity {
    secret: [u8; 32],
    client_url: String,
    trusted: BTreeMap<String, String>,
}

fn client_url(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    let invalid = "Use an HTTPS client directory without credentials, query or fragment.";
    let mut url = url::Url::parse(value).map_err(|_| invalid)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > 300
    {
        return Err(invalid.into());
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut().map_err(|_| invalid)?.push("");
    }
    Ok(url.into())
}

impl Identity {
    fn open(path: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        check_owner(&fs::metadata(path.parent().unwrap())?, 0o022)?;
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(
                windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
            );
        }
        match options.open(path) {
            Ok(file) => {
                let meta = file.metadata()?;
                if !meta.is_file() {
                    return Err(Error::other("Expected a regular devices.json file."));
                }
                #[cfg(unix)]
                check_owner(&meta, 0o077)?;
                let profile: Self = serde_json::from_reader(io::BufReader::new(file))?;
                client_url(&profile.client_url).map_err(Error::other)?;
                Ok(profile)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let identity = Self {
                    secret: SecretKey::generate().to_bytes(),
                    client_url: String::new(),
                    trusted: BTreeMap::new(),
                };
                identity.save(path)?;
                Ok(identity)
            }
            Err(e) => Err(e),
        }
    }
    fn save(&self, path: &Path) -> io::Result<()> {
        let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer(&mut f, self)?;
        f.flush()?;
        f.as_file().sync_all()?;
        f.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

struct Pending {
    peer: String,
    view: Approval,
    reply: oneshot::Sender<PairingDecision>,
}
struct Invitation {
    expires: Instant,
    code: String,
    pending: Option<Pending>,
}
struct Access {
    path: PathBuf,
    identity: Identity,
    host: String,
    online: bool,
    status: String,
    invite: Option<Invitation>,
    active: HashMap<usize, Connection>,
    // Connection IDs, never peer keys. Other connections from the same
    // device must not inherit a one-time grant.
    temporary: HashMap<usize, String>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("system randomness unavailable");
    bytes
}
fn device_name(hello: &Hello) -> String {
    hello
        .name
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_.".contains(*c))
        .take(40)
        .collect()
}
impl Access {
    fn expire(&mut self) {
        if self.invite.as_ref().is_some_and(|i| {
            Instant::now() >= i.expires || i.pending.as_ref().is_some_and(|p| p.reply.is_closed())
        }) {
            self.invite = None;
        }
    }

    fn view(&mut self) -> Devices {
        self.expire();
        let mut view = Devices {
            enabled: true,
            online: self.online,
            status: self.status.clone(),
            client_url: self.identity.client_url.clone(),
            trusted: self
                .identity
                .trusted
                .iter()
                .map(|(id, name)| TrustedDevice {
                    id: id.clone(),
                    name: name.clone(),
                    temporary: false,
                    connected: self
                        .active
                        .values()
                        .any(|c| c.remote_id().to_string() == *id && c.close_reason().is_none()),
                })
                .collect(),
            ..Default::default()
        };
        for (id, name) in &self.temporary {
            if let Some(conn) = self.active.get(id)
                && conn.close_reason().is_none()
            {
                view.trusted.push(TrustedDevice {
                    id: conn.remote_id().to_string(),
                    name: name.clone(),
                    temporary: true,
                    connected: true,
                });
            }
        }
        if let Some(i) = &self.invite {
            view.seconds = i
                .expires
                .saturating_duration_since(Instant::now())
                .as_secs()
                + 1;
            if let Some(p) = &i.pending {
                view.pending = Some(p.view.clone());
            } else {
                view.invite = Some(format!("{}#pair={}.{}", view.client_url, self.host, i.code));
            }
        }
        view
    }

    fn update(&mut self, f: impl FnOnce(&mut Identity)) -> Result<(), String> {
        let mut identity = self.identity.clone();
        f(&mut identity);
        identity.save(&self.path).map_err(|e| e.to_string())?;
        self.identity = identity;
        Ok(())
    }

    fn act(&mut self, action: DeviceAction) -> Result<(), String> {
        self.expire();
        match action {
            DeviceAction::Invite => {
                self.invite = Some(Invitation {
                    expires: Instant::now() + LIFETIME,
                    code: URL_SAFE_NO_PAD.encode(random::<24>()),
                    pending: None,
                });
            }
            DeviceAction::Cancel => self.invite = None,
            DeviceAction::SetUrl(input) => {
                let url = client_url(&input)?;
                self.update(|i| i.client_url = url)?;
                self.invite = None;
            }
            DeviceAction::Decide(request, decision) => {
                let pending = self
                    .invite
                    .as_ref()
                    .and_then(|i| i.pending.as_ref())
                    .filter(|p| p.view.request == request)
                    .ok_or("The pairing request expired.")?;
                if decision == PairingDecision::Remember {
                    let peer = pending.peer.clone();
                    let name = pending.view.name.clone();
                    self.update(|i| {
                        i.trusted.insert(peer, name);
                    })?;
                }
                let pending = self.invite.take().unwrap().pending.unwrap();
                let _ = pending.reply.send(decision);
            }
            DeviceAction::Revoke(id) => {
                // Disconnect even if durable removal fails (e.g. disk full).
                for conn in self
                    .active
                    .values()
                    .filter(|c| c.remote_id().to_string() == id)
                {
                    conn.close(1u32.into(), b"revoked");
                }
                if self.identity.trusted.contains_key(&id) {
                    self.update(|i| {
                        i.trusted.remove(&id);
                    })?;
                }
            }
            DeviceAction::Enable | DeviceAction::Disable => unreachable!(),
        }
        Ok(())
    }

    fn request(
        &mut self,
        peer: &str,
        hello: &Hello,
    ) -> Option<(String, Duration, oneshot::Receiver<PairingDecision>)> {
        self.expire();
        let invite = self.invite.as_mut()?;
        if hello.pane.is_some()
            || invite.pending.is_some()
            || hello.invite.as_deref() != Some(&invite.code)
        {
            return None;
        }
        let name = device_name(hello);
        if name.is_empty() {
            return None;
        }
        let (reply, rx) = oneshot::channel();
        let code = format!("{:06}", u32::from_be_bytes(random()) % 1_000_000);
        invite.pending = Some(Pending {
            peer: peer.into(),
            view: Approval {
                request: URL_SAFE_NO_PAD.encode(random::<16>()),
                name,
                code: code.clone(),
            },
            reply,
        });
        Some((
            code,
            invite.expires.saturating_duration_since(Instant::now()),
            rx,
        ))
    }
}

pub(super) fn offline_view(dir: &Path) -> Devices {
    let path = dir.join("devices.json");
    let mut view = Devices::default();
    if path.exists()
        && let Ok(identity) = Identity::open(&path)
    {
        view.client_url = identity.client_url;
        view.trusted = identity
            .trusted
            .into_iter()
            .map(|(id, name)| TrustedDevice {
                id,
                name,
                connected: false,
                temporary: false,
            })
            .collect();
    }
    view
}

pub(super) fn offline_action(dir: &Path, action: DeviceAction) -> Result<(), String> {
    let path = dir.join("devices.json");
    let mut identity = Identity::open(&path).map_err(|e| e.to_string())?;
    match action {
        DeviceAction::Revoke(id) => {
            identity.trusted.remove(&id);
        }
        DeviceAction::SetUrl(url) => identity.client_url = client_url(&url)?,
        _ => return Err("Turn on remote access first.".into()),
    }
    identity.save(&path).map_err(|e| e.to_string())
}

pub(super) struct Server {
    shared: Shared,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    pub fn start(service: Service, dir: &Path) -> io::Result<Self> {
        let path = dir.join("devices.json");
        let identity = Identity::open(&path)?;
        let secret = SecretKey::from_bytes(&identity.secret);
        let shared = Arc::new(Mutex::new(Access {
            path,
            identity,
            host: secret.public().to_string(),
            online: false,
            status: "Connecting to iroh…".into(),
            invite: None,
            active: HashMap::new(),
            temporary: HashMap::new(),
        }));
        let state = shared.clone();
        let (stop, rx) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let thread = std::thread::Builder::new()
            .name("Cormac iroh".into())
            .spawn(move || {
                runtime.block_on(async move {
                    tokio::select! {
                        _=rx=>{}
                        result=run(service,secret,state.clone())=>{
                            let mut access=state.lock().unwrap();
                            access.online=false;
                            access.invite=None;
                            access.status=match result {
                                Err(e)=>format!("Connection failed: {e}"),
                                _=>"Remote access stopped".into(),
                            };
                        }
                    }
                });
                runtime.shutdown_timeout(Duration::from_millis(300));
            })?;
        Ok(Self {
            shared,
            stop: Some(stop),
            thread: Some(thread),
        })
    }
    pub fn view(&self) -> Devices {
        self.shared.lock().unwrap().view()
    }
    pub fn act(&self, a: DeviceAction) -> Result<(), String> {
        self.shared.lock().unwrap().act(a)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let mut state = self.shared.lock().unwrap();
        state.invite = None;
        for (_, c) in state.active.drain() {
            c.close(0u32.into(), b"stopped");
        }
        drop(state);
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// Respect the OS resolver, including split DNS on VPNs and networks that
// disallow raw DNS sockets. Leave iroh-specific TXT records to iroh.
#[derive(Debug)]
struct SystemDns;
type Lookup<T> = std::pin::Pin<
    Box<
        dyn std::future::Future<Output = Result<iroh::dns::BoxIter<T>, iroh::dns::DnsError>> + Send,
    >,
>;
impl iroh::dns::Resolver for SystemDns {
    fn lookup_ipv4(&self, host: String) -> Lookup<std::net::Ipv4Addr> {
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| iroh::dns::DnsError::from(n0_error::AnyError::from_std(e)))?;
            let ips: Vec<_> = addrs
                .filter_map(|a| match a.ip() {
                    std::net::IpAddr::V4(ip) => Some(ip),
                    _ => None,
                })
                .collect();
            Ok(Box::new(ips.into_iter()) as iroh::dns::BoxIter<_>)
        })
    }
    fn lookup_ipv6(&self, host: String) -> Lookup<std::net::Ipv6Addr> {
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| iroh::dns::DnsError::from(n0_error::AnyError::from_std(e)))?;
            let ips: Vec<_> = addrs
                .filter_map(|a| match a.ip() {
                    std::net::IpAddr::V6(ip) => Some(ip),
                    _ => None,
                })
                .collect();
            Ok(Box::new(ips.into_iter()) as iroh::dns::BoxIter<_>)
        })
    }
    fn lookup_txt(&self, host: String) -> Lookup<iroh::dns::TxtRecordData> {
        Box::pin(async move {
            let records = iroh::dns::DnsResolver::new()
                .lookup_txt(host, Duration::from_secs(3))
                .await?
                .collect::<Vec<_>>();
            Ok(Box::new(records.into_iter()) as iroh::dns::BoxIter<_>)
        })
    }
    fn clear_cache(&self) {}
    fn reset(&self) -> Box<dyn iroh::dns::Resolver> {
        Box::new(Self)
    }
}

async fn run(service: Service, secret: SecretKey, shared: Shared) -> io::Result<()> {
    let endpoint = Endpoint::builder(presets::N0)
        .dns_resolver(iroh::dns::DnsResolver::custom(SystemDns))
        .secret_key(secret)
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .map_err(Error::other)?;
    listen(endpoint, service, shared).await;
    Ok(())
}

fn relay_status(endpoint: &Endpoint, shared: &Shared) {
    let relays = endpoint.home_relay_status().get();
    let mut state = shared.lock().unwrap();
    state.expire();
    state.online = relays.iter().any(|r| r.is_connected());
    state.status = if state.online {
        "Online via iroh".into()
    } else if let Some(reason) = relays.iter().find_map(|r| r.auth_denied_reason()) {
        format!("Relay denied access: {reason}")
    } else if let Some(error) = relays.iter().find_map(|r| r.last_error()) {
        format!("Retrying relay: {error:#}")
    } else {
        "Waiting for iroh relay…".into()
    };
}

async fn listen(endpoint: Endpoint, service: Service, shared: Shared) {
    let limit = Arc::new(Semaphore::new(48));
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = tick.tick() => relay_status(&endpoint, &shared),
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break };
                let Ok(permit) = limit.clone().try_acquire_owned() else {
                    incoming.refuse();
                    continue;
                };
                let (service, state) = (service.clone(), shared.clone());
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Ok(Ok(conn)) = timeout(Duration::from_secs(10), incoming).await {
                        connection(conn, service, state).await;
                    }
                });
            }
        }
    }
}

async fn connection(conn: Connection, service: Service, state: Shared) {
    let id = conn.stable_id();
    let peer = conn.remote_id().to_string();
    {
        let mut access = state.lock().unwrap();
        access.expire();
        if access.invite.is_none() && !access.identity.trusted.contains_key(&peer) {
            conn.close(1u32.into(), b"unauthorized");
            return;
        }
        access.active.insert(id, conn.clone());
    }
    let mut streams = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(10)), if streams.is_empty() => break,
            result = conn.accept_bi(), if streams.len() < 12 => {
                let Ok((tx, rx)) = result else { break };
                streams.spawn(channel(service.clone(), state.clone(), conn.clone(), tx, rx));
            }
            _ = conn.closed() => break,
            _ = streams.join_next(), if !streams.is_empty() => {}
        }
    }
    let mut access = state.lock().unwrap();
    access.temporary.remove(&id);
    access.active.remove(&id);
}

async fn channel(
    service: Service,
    state: Shared,
    conn: Connection,
    mut tx: iroh::endpoint::SendStream,
    rx: iroh::endpoint::RecvStream,
) {
    let peer = conn.remote_id().to_string();
    let mut reader = Reader::new(rx, 1024);
    let Ok(Ok((TEXT, bytes))) = timeout(Duration::from_secs(8), reader.read()).await else {
        return;
    };
    let Ok(hello) = serde_json::from_slice::<Hello>(&bytes) else {
        return;
    };
    let id = conn.stable_id();
    let request = {
        let mut access = state.lock().unwrap();
        if access.identity.trusted.contains_key(&peer) || access.temporary.contains_key(&id) {
            None
        } else {
            access.request(&peer, &hello)
        }
    };
    let mut once = false;
    if let Some((code, ttl, rx)) = request {
        if send(&mut tx, TEXT, format!("pending:{code}").as_bytes())
            .await
            .is_err()
        {
            return;
        }
        tokio::select! {
            _=conn.closed()=>return,
            decision=timeout(ttl,rx)=> {
                once = matches!(decision, Ok(Ok(PairingDecision::Once)));
            }
        }
    }
    let allowed = {
        let mut access = state.lock().unwrap();
        if once && conn.close_reason().is_none() && access.active.contains_key(&id) {
            access.temporary.insert(id, device_name(&hello));
            true
        } else {
            access.identity.trusted.contains_key(&peer)
                || (hello.pane.is_some() && access.temporary.contains_key(&id))
        }
    };
    if !allowed || conn.close_reason().is_some() {
        let _ = send(&mut tx, TEXT, b"denied").await;
        let _ = tx.finish();
        return;
    }
    if send(&mut tx, TEXT, if once { b"once" } else { b"ok" })
        .await
        .is_err()
    {
        if once {
            conn.close(1u32.into(), b"pairing failed");
        }
        return;
    }
    reader.set_limit(if hello.pane.is_some() {
        65536
    } else {
        MAX_REQUEST
    });
    let socket = wire::Socket::Peer(tx, reader);
    if let Some(pane) = hello.pane {
        remote::serve(socket, service, pane).await;
    } else {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        wire::peer(socket, service, format!("iroh/{peer}/{id}")).await;
        if once {
            conn.close(0u32.into(), b"session ended");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::{EndpointAddr, endpoint::SendStream};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn access(dir: &Path) -> Access {
        let path = dir.join("devices.json");
        let identity = Identity::open(&path).unwrap();
        Access {
            host: SecretKey::from_bytes(&identity.secret).public().to_string(),
            path,
            identity,
            online: false,
            status: String::new(),
            invite: None,
            active: HashMap::new(),
            temporary: HashMap::new(),
        }
    }

    fn hello(code: &str) -> Hello {
        Hello {
            invite: Some(code.into()),
            pane: None,
            name: "Phone".into(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn private_identity_rejects_shared_files_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.json");
        Identity::open(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Identity::open(&path).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("other.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(Identity::open(&link).is_err());
        assert!(Identity::open(&path).is_ok());
    }

    #[test]
    fn one_use_expiry_and_stale_approval() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = access(dir.path());
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&a.path).unwrap().permissions().mode() & 0o077,
            0
        );
        assert!(client_url("http://example.org").is_err());
        assert!(client_url("https://user:pass@example.org/").is_err());
        a.act(DeviceAction::SetUrl("https://example.org/client".into()))
            .unwrap();
        a.act(DeviceAction::Invite).unwrap();
        let link = a.view().invite.unwrap();
        assert!(link.starts_with("https://example.org/client/#pair="));
        let h = hello(link.rsplit('.').next().unwrap());
        assert!(a.request("other", &hello("wrong")).is_none());
        let _pending = a.request("device", &h).unwrap();
        assert!(a.request("second", &h).is_none());
        let req = a.view().pending.unwrap().request;
        a.act(DeviceAction::Decide(req.clone(), PairingDecision::Deny))
            .unwrap();
        assert!(a.request("device", &h).is_none());
        a.act(DeviceAction::Invite).unwrap();
        let h = hello(&a.invite.as_ref().unwrap().code);
        let _next = a.request("device", &h).unwrap();
        assert!(
            a.act(DeviceAction::Decide(req, PairingDecision::Remember))
                .is_err()
        );
        let req = a.view().pending.unwrap().request;
        a.invite.as_mut().unwrap().expires = Instant::now();
        assert!(
            a.act(DeviceAction::Decide(req, PairingDecision::Remember))
                .is_err()
        );
        assert!(a.view().trusted.is_empty());
    }

    async fn open(conn: &Connection, hello: Hello) -> (SendStream, Reader) {
        let (mut tx, rx) = conn.open_bi().await.unwrap();
        send(&mut tx, TEXT, &serde_json::to_vec(&hello).unwrap())
            .await
            .unwrap();
        (tx, Reader::new(rx, MAX_REQUEST))
    }

    #[tokio::test]
    async fn real_iroh_pair_resume_and_revoke() {
        timeout(Duration::from_secs(20), exercise()).await.unwrap();
    }

    async fn exercise() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = cormac_core::Workspace::default();
        workspace.settings.profiles.clear();
        workspace
            .edit(Edit::Project(dir.path().display().to_string()))
            .unwrap();
        crate::save(&dir.path().join("workspace.json"), &workspace).unwrap();
        let (host, _client) = start(dir.path().into(), dir.path().into(), false).unwrap();
        let mut a = access(dir.path());
        let key = SecretKey::from_bytes(&a.identity.secret);
        a.act(DeviceAction::Invite).unwrap();
        let ticket = a.invite.as_ref().unwrap().code.clone();
        let state = Arc::new(Mutex::new(a));
        let localhost = "127.0.0.1:0".parse::<std::net::SocketAddr>().unwrap();
        let ep = Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .bind_addr(localhost)
            .unwrap()
            .secret_key(key)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();
        let address = EndpointAddr::new(ep.id()).with_ip_addr(ep.bound_sockets()[0]);
        let task = tokio::spawn(listen(ep, host.service.clone(), state.clone()));
        let client = Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .bind_addr(localhost)
            .unwrap()
            .bind()
            .await
            .unwrap();
        let conn = client.connect(address.clone(), ALPN).await.unwrap();
        let (_tx, mut rx) = open(&conn, hello("wrong")).await;
        assert_eq!(rx.read().await.unwrap().1, b"denied");

        let (_tx, mut rx) = open(&conn, hello(&ticket)).await;
        assert!(rx.read().await.unwrap().1.starts_with(b"pending:"));
        let approval = state.lock().unwrap().view().pending.unwrap();
        state
            .lock()
            .unwrap()
            .act(DeviceAction::Decide(
                approval.request,
                PairingDecision::Once,
            ))
            .unwrap();
        assert_eq!(rx.read().await.unwrap().1, b"once");
        assert!(
            String::from_utf8(rx.read().await.unwrap().1)
                .unwrap()
                .contains("Snapshot")
        );
        assert!(access(dir.path()).identity.trusted.is_empty());
        assert!(state.lock().unwrap().view().trusted[0].temporary);
        let (_second, mut duplicate) = open(&conn, hello(&ticket)).await;
        assert_eq!(duplicate.read().await.unwrap().1, b"denied");
        let (_browser, mut pane) = open(
            &conn,
            Hello {
                pane: Some(999),
                ..hello("")
            },
        )
        .await;
        assert_eq!(pane.read().await.unwrap().1, b"ok");

        // A fresh connection with the exact same device key must still pair.
        state.lock().unwrap().act(DeviceAction::Invite).unwrap();
        let next = client.connect(address.clone(), ALPN).await.unwrap();
        let (_tx, mut other) = open(&next, hello(&ticket)).await;
        assert_eq!(other.read().await.unwrap().1, b"denied");
        conn.close(0u32.into(), b"done");
        while !state.lock().unwrap().view().trusted.is_empty() {
            tokio::task::yield_now().await;
        }
        let conn = next;
        let ticket = state.lock().unwrap().invite.as_ref().unwrap().code.clone();
        let (_tx, mut rx) = open(&conn, hello(&ticket)).await;
        let pending = rx.read().await.unwrap().1;
        let approval = state.lock().unwrap().view().pending.unwrap();
        assert_eq!(pending, format!("pending:{}", approval.code).into_bytes());
        assert!(
            timeout(Duration::from_millis(100), rx.read())
                .await
                .is_err()
        );
        state
            .lock()
            .unwrap()
            .act(DeviceAction::Decide(
                approval.request,
                PairingDecision::Remember,
            ))
            .unwrap();
        assert_eq!(rx.read().await.unwrap().1, b"ok");
        assert!(
            String::from_utf8(rx.read().await.unwrap().1)
                .unwrap()
                .contains("Snapshot")
        );
        let saved = access(dir.path());
        assert!(
            saved
                .identity
                .trusted
                .contains_key(&client.id().to_string())
        );
        assert_eq!(saved.host, address.id.to_string());
        conn.close(0u32.into(), b"switch");

        let next = client.connect(address, ALPN).await.unwrap();
        let (mut tx, mut rx) = open(
            &next,
            Hello {
                invite: None,
                ..hello("")
            },
        )
        .await;
        assert_eq!(rx.read().await.unwrap().1, b"ok");
        assert!(
            String::from_utf8(rx.read().await.unwrap().1)
                .unwrap()
                .contains("Snapshot")
        );
        let req = Request {
            version: VERSION,
            id: 5,
            command: Command::Change {
                revision: 1,
                edit: Edit::Rename(1, "Remote".into()),
            },
        };
        send(&mut tx, TEXT, &serde_json::to_vec(&req).unwrap())
            .await
            .unwrap();
        while let Ok((kind, bytes)) = rx.read().await {
            if kind == TEXT && String::from_utf8(bytes).unwrap().contains("Remote") {
                break;
            }
        }
        assert_eq!(
            host.service.states.borrow().workspace.projects[0].name,
            "Remote"
        );
        state
            .lock()
            .unwrap()
            .act(DeviceAction::Revoke(client.id().to_string()))
            .unwrap();
        next.closed().await;
        assert!(access(dir.path()).identity.trusted.is_empty());
        task.abort();
    }
}
