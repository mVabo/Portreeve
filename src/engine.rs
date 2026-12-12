//! Container engine access. Docker Engine and Moby speak the same API, so one
//! client serves both; what differs is where each is found on disk and how the
//! daemon identifies itself. All I/O runs on a private Tokio runtime and hands
//! plain data back to the UI.

use anyhow::{Context as _, Result, anyhow, bail};
use bollard::Docker;
use bollard::query_parameters::{
    CreateImageOptionsBuilder, EventsOptionsBuilder, ListContainersOptionsBuilder,
    ListImagesOptionsBuilder, ListNetworksOptions, ListVolumesOptions, LogsOptionsBuilder,
    PruneContainersOptions, PruneImagesOptionsBuilder, PruneNetworksOptions, PruneVolumesOptions,
    RemoveContainerOptionsBuilder, RemoveImageOptionsBuilder, RemoveVolumeOptionsBuilder,
    RestartContainerOptionsBuilder, StatsOptionsBuilder, StopContainerOptionsBuilder,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::runtime::Runtime;

pub static RT: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("portreeve-io")
        .enable_all()
        .build()
        .expect("tokio runtime")
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Docker,
    Moby,
    /// Docker Engine inside a Colima-managed Linux VM.
    Colima,
    /// An engine on another machine, reached over SSH or TCP.
    Remote,
}

impl EngineKind {
    pub fn label(self) -> &'static str {
        match self {
            EngineKind::Docker => "Docker Engine",
            EngineKind::Moby => "Moby",
            EngineKind::Colima => "Colima",
            EngineKind::Remote => "Remote",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EngineProfile {
    pub name: String,
    pub kind: EngineKind,
    /// Explicit endpoint. When unset the usual locations for `kind` are probed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// For tcp:// endpoints secured with TLS: a folder holding ca.pem, cert.pem and key.pem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_path: Option<String>,
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

fn unix(path: PathBuf) -> String {
    format!("unix://{}", path.display())
}

/// On Windows engines listen on named pipes instead of sockets.
fn pipe(name: &str) -> String {
    format!("npipe:////./pipe/{name}")
}

/// Whether a named pipe is there. Pipes are listed rather than asked for by
/// name, because looking one up opens a connection to it.
fn pipe_exists(path: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    match std::fs::read_dir(r"\\.\pipe\") {
        Ok(pipes) => pipes
            .flatten()
            .any(|p| p.file_name().to_string_lossy().eq_ignore_ascii_case(name)),
        // The list could not be read; let the connection attempt decide.
        Err(_) => true,
    }
}

/// Whether the socket or pipe of a local endpoint is there, without
/// connecting. `None` for endpoints on the network, which cannot be told.
fn present(endpoint: &str) -> Option<bool> {
    if let Some(path) = endpoint.strip_prefix("unix://") {
        Some(std::path::Path::new(path).exists())
    } else {
        endpoint.strip_prefix("npipe://").map(pipe_exists)
    }
}

impl EngineProfile {
    /// Endpoints to try, in order.
    pub fn candidates(&self) -> Vec<String> {
        if let Some(host) = self.host.as_ref().filter(|h| !h.trim().is_empty()) {
            return vec![host.trim().to_string()];
        }
        let h = home();
        let mut out = Vec::new();
        match self.kind {
            EngineKind::Docker => {
                if let Ok(host) = std::env::var("DOCKER_HOST") {
                    if !host.is_empty() {
                        out.push(host);
                    }
                }
                if cfg!(windows) {
                    out.push(pipe("docker_engine"));
                    out.push(pipe("dockerDesktopLinuxEngine"));
                } else {
                    out.push("unix:///var/run/docker.sock".to_string());
                    out.push(unix(h.join(".docker/run/docker.sock")));
                    out.push(unix(h.join(".docker/desktop/docker.sock")));
                    out.push(unix(h.join(".orbstack/run/docker.sock")));
                }
            }
            // A remote engine is only ever its configured host.
            EngineKind::Remote => {}
            // Colima does not run on Windows.
            EngineKind::Colima if cfg!(windows) => {}
            EngineKind::Colima => {
                out.push(unix(h.join(".colima/default/docker.sock")));
                // On Linux, Colima follows XDG_CONFIG_HOME when it is set.
                if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
                    out.push(unix(PathBuf::from(dir).join("colima/default/docker.sock")));
                }
                // Other Colima profiles (`colima start <name>`).
                if let Ok(dir) = std::fs::read_dir(h.join(".colima")) {
                    let mut extra: Vec<String> = dir
                        .flatten()
                        .map(|e| e.path().join("docker.sock"))
                        .filter(|p| p.exists())
                        .map(unix)
                        .collect();
                    extra.sort();
                    out.extend(extra);
                }
            }
            // Rancher Desktop on Windows serves the same pipe as Docker Desktop.
            EngineKind::Moby if cfg!(windows) => out.push(pipe("docker_engine")),
            EngineKind::Moby => {
                out.push(unix(h.join(".rd/docker.sock")));
                if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
                    out.push(unix(PathBuf::from(dir).join("docker.sock")));
                }
                out.push(unix(h.join(".lima/default/sock/docker.sock")));
                out.push(unix(h.join(".lima/docker/sock/docker.sock")));
                out.push("unix:///run/docker.sock".to_string());
            }
        }
        let mut seen = HashSet::new();
        out.retain(|c| seen.insert(c.clone()));
        out
    }

    /// Whether any candidate endpoint looks present, without connecting.
    pub fn looks_available(&self) -> bool {
        self.candidates().iter().any(|c| present(c).unwrap_or(true))
    }
}

#[derive(Clone, Debug, Default)]
pub struct EngineInfo {
    pub profile: String,
    pub endpoint: String,
    /// What the daemon says it is, e.g. "Docker Engine - Community" or "Moby".
    pub flavor: String,
    pub version: String,
    pub api_version: String,
    pub os: String,
    pub arch: String,
    pub kernel: String,
    pub cpus: i64,
    pub mem_total: i64,
    pub storage_driver: String,
    pub root_dir: String,
    pub host_name: String,
    pub operating_system: String,
}

#[derive(Clone)]
pub struct Connection {
    pub docker: Docker,
    pub info: Arc<EngineInfo>,
}

/// A local engine: a Unix socket, or a named pipe on Windows.
fn open_local(endpoint: &str) -> Result<Docker> {
    let v = bollard::API_DEFAULT_VERSION;
    #[cfg(unix)]
    return Ok(Docker::connect_with_unix(endpoint, 30, v)?);
    #[cfg(windows)]
    return Ok(Docker::connect_with_named_pipe(endpoint, 30, v)?);
}

fn open(endpoint: &str, cert_path: Option<&str>) -> Result<Docker> {
    let v = bollard::API_DEFAULT_VERSION;
    if let Some(path) = endpoint.strip_prefix("unix://") {
        if cfg!(windows) {
            bail!("{endpoint} is a Unix socket (use npipe:// or tcp:// on Windows)");
        }
        if !std::path::Path::new(path).exists() {
            bail!("no socket at {path}");
        }
        open_local(path)
    } else if endpoint.starts_with("npipe://") {
        if !cfg!(windows) {
            bail!("{endpoint} is a named pipe, which only Windows has");
        }
        open_local(endpoint)
    } else if endpoint.starts_with("ssh://") {
        // Uses the system ssh, so keys, agent and ~/.ssh/config apply as usual.
        #[cfg(unix)]
        return Ok(Docker::connect_with_ssh(endpoint, 30, v, None)?);
        #[cfg(not(unix))]
        bail!("engines over SSH are not supported on Windows yet (use tcp://)");
    } else if endpoint.starts_with("tcp://")
        || endpoint.starts_with("http://")
        || endpoint.starts_with("https://")
    {
        match cert_path.map(str::trim).filter(|c| !c.is_empty()) {
            Some(dir) => {
                let dir = match dir.strip_prefix("~/") {
                    Some(rest) => home().join(rest),
                    None => PathBuf::from(dir),
                };
                Ok(Docker::connect_with_ssl(
                    endpoint,
                    &dir.join("key.pem"),
                    &dir.join("cert.pem"),
                    &dir.join("ca.pem"),
                    30,
                    v,
                )?)
            }
            None => Ok(Docker::connect_with_http(endpoint, 30, v)?),
        }
    } else if endpoint.starts_with('/') && cfg!(unix) {
        open_local(endpoint)
    } else if cfg!(windows) {
        bail!("unsupported endpoint {endpoint} (use npipe:// or tcp://)")
    } else {
        bail!("unsupported endpoint {endpoint} (use unix://, ssh:// or tcp://)")
    }
}

/// The engine that tests may create and remove things on, if one is named:
/// `PORTREEVE_TEST_ENGINE=tcp://127.0.0.1:23751 cargo test -- --ignored`.
#[cfg(test)]
pub fn test_engine() -> Docker {
    let host = std::env::var("PORTREEVE_TEST_ENGINE")
        .expect("set PORTREEVE_TEST_ENGINE to an engine that tests may use");
    open(&host, None).expect("the test engine's address")
}

pub async fn connect(profile: EngineProfile) -> Result<Connection> {
    let candidates = profile.candidates();
    if cfg!(windows) && profile.kind == EngineKind::Colima && candidates.is_empty() {
        bail!("Colima does not run on Windows");
    }
    if !profile.looks_available() {
        bail!(
            "not running (no socket in {} known location{})",
            candidates.len(),
            if candidates.len() == 1 { "" } else { "s" }
        );
    }
    let mut last = anyhow!("no endpoints configured for {}", profile.name);
    for endpoint in candidates {
        if present(&endpoint) == Some(false) {
            continue;
        }
        let attempt = async {
            let docker = open(&endpoint, profile.cert_path.as_deref())?;
            let docker = tokio::time::timeout(
                // Remote links need longer than a local socket.
                Duration::from_secs(
                    if endpoint.starts_with("unix://") || endpoint.starts_with("npipe://") {
                        4
                    } else {
                        20
                    },
                ),
                docker.negotiate_version(),
            )
            .await
            .map_err(|_| anyhow!("timed out"))??;
            let version = docker.version().await?;
            let info = docker.info().await.ok();
            anyhow::Ok((docker, version, info))
        };
        match attempt.await {
            Ok((docker, version, info)) => {
                let platform = version
                    .platform
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let flavor = if !platform.trim().is_empty() {
                    platform
                } else if endpoint.contains("/.rd/") {
                    "Moby (Rancher Desktop)".to_string()
                } else {
                    "Moby".to_string()
                };
                let info = info.unwrap_or_default();
                return Ok(Connection {
                    docker,
                    info: Arc::new(EngineInfo {
                        profile: profile.name.clone(),
                        endpoint,
                        flavor,
                        version: version.version.unwrap_or_default(),
                        api_version: version.api_version.unwrap_or_default(),
                        os: version.os.unwrap_or_default(),
                        arch: version.arch.unwrap_or_default(),
                        kernel: version.kernel_version.unwrap_or_default(),
                        cpus: info.ncpu.unwrap_or(0),
                        mem_total: info.mem_total.unwrap_or(0),
                        storage_driver: info.driver.unwrap_or_default(),
                        root_dir: info.docker_root_dir.unwrap_or_default(),
                        host_name: info.name.unwrap_or_default(),
                        operating_system: info.operating_system.unwrap_or_default(),
                    }),
                });
            }
            Err(err) => last = err.context(endpoint),
        }
    }
    Err(last)
}

// ---------------------------------------------------------------------------
// Snapshot of everything the lists show.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CState {
    Running,
    Paused,
    Restarting,
    Exited,
    Created,
    Dead,
    Other,
}

impl CState {
    fn parse(s: &str) -> Self {
        match s {
            "running" => CState::Running,
            "paused" => CState::Paused,
            "restarting" => CState::Restarting,
            "exited" => CState::Exited,
            "created" => CState::Created,
            "dead" | "removing" => CState::Dead,
            _ => CState::Other,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            CState::Running => "Running",
            CState::Paused => "Paused",
            CState::Restarting => "Restarting",
            CState::Exited => "Stopped",
            CState::Created => "Created",
            CState::Dead => "Dead",
            CState::Other => "Unknown",
        }
    }
    pub fn is_active(self) -> bool {
        matches!(self, CState::Running | CState::Paused | CState::Restarting)
    }
}

#[derive(Clone, Debug)]
pub struct PortMap {
    pub host: Option<u16>,
    pub container: u16,
    pub proto: String,
}

/// Where a container sits in a Kubernetes cluster, when the kubelet created it.
#[derive(Clone, Debug)]
pub struct K8s {
    pub namespace: String,
    pub pod: String,
    pub container: String,
    /// The pod's pause container, which only holds its network namespace.
    pub sandbox: bool,
}

#[derive(Clone, Debug)]
pub struct ContainerRow {
    pub k8s: Option<K8s>,
    pub id: String,
    pub name: String,
    pub image: String,
    pub image_id: String,
    pub state: CState,
    pub status: String,
    pub ports: Vec<PortMap>,
    pub created: i64,
    pub project: Option<String>,
    /// The Compose service this is a container of.
    pub service: Option<String>,
    /// The compose file its project was started from, as the engine noted it.
    pub compose_file: Option<String>,
    pub networks: Vec<String>,
    pub volumes: Vec<String>,
}

impl ContainerRow {
    /// Name to show: Kubernetes container names are long and machine-made.
    pub fn display_name(&self) -> String {
        match &self.k8s {
            Some(k) => format!("{} / {}", k.pod, k.container),
            None => self.name.clone(),
        }
    }
    pub fn short_id(&self) -> &str {
        &self.id[..self.id.len().min(12)]
    }
    pub fn ports_label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for p in &self.ports {
            let s = match p.host {
                Some(h) => format!("{h}:{}", p.container),
                None => continue,
            };
            if !parts.contains(&s) {
                parts.push(s);
            }
        }
        parts.join(", ")
    }
    pub fn first_host_port(&self) -> Option<u16> {
        self.ports.iter().find_map(|p| p.host)
    }
}

#[derive(Clone, Debug)]
pub struct ImageRow {
    pub id: String,
    pub name: String,
    pub tag: String,
    pub size: i64,
    pub created: i64,
    pub in_use: usize,
    pub dangling: bool,
}

impl ImageRow {
    pub fn short_id(&self) -> &str {
        let id = self.id.strip_prefix("sha256:").unwrap_or(&self.id);
        &id[..id.len().min(12)]
    }
    pub fn reference(&self) -> String {
        if self.dangling {
            self.id.clone()
        } else {
            format!("{}:{}", self.name, self.tag)
        }
    }
}

#[derive(Clone, Debug)]
pub struct VolumeRow {
    pub name: String,
    pub driver: String,
    pub mountpoint: String,
    pub created: String,
    pub in_use: usize,
}

#[derive(Clone, Debug)]
pub struct NetworkRow {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub scope: String,
    pub subnet: String,
    pub in_use: usize,
    pub builtin: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub containers: Vec<ContainerRow>,
    pub images: Vec<ImageRow>,
    pub volumes: Vec<VolumeRow>,
    pub networks: Vec<NetworkRow>,
}

impl Snapshot {
    /// Containers the user manages directly, i.e. not created by Kubernetes.
    pub fn plain(&self) -> impl Iterator<Item = &ContainerRow> {
        self.containers.iter().filter(|c| c.k8s.is_none())
    }
    /// Kubernetes workload containers, without the pods' pause containers.
    pub fn kube(&self) -> impl Iterator<Item = &ContainerRow> {
        self.containers
            .iter()
            .filter(|c| c.k8s.as_ref().is_some_and(|k| !k.sandbox))
    }
    pub fn running(&self) -> usize {
        self.containers
            .iter()
            .filter(|c| c.state == CState::Running)
            .count()
    }
    pub fn image_bytes(&self) -> i64 {
        let mut seen = HashSet::new();
        self.images
            .iter()
            .filter(|i| seen.insert(i.id.as_str()))
            .map(|i| i.size)
            .sum()
    }
}

pub async fn snapshot(docker: Docker) -> Result<Snapshot> {
    let (containers, images, volumes, networks) = tokio::join!(
        docker.list_containers(Some(ListContainersOptionsBuilder::new().all(true).build())),
        docker.list_images(Some(ListImagesOptionsBuilder::new().all(false).build())),
        docker.list_volumes(None::<ListVolumesOptions>),
        docker.list_networks(None::<ListNetworksOptions>),
    );
    let containers = containers.context("listing containers")?;

    let mut rows: Vec<ContainerRow> = containers
        .into_iter()
        .map(|c| {
            let labels = c.labels.unwrap_or_default();
            let name = c
                .names
                .unwrap_or_default()
                .into_iter()
                .next()
                .map(|n| n.trim_start_matches('/').to_string())
                .unwrap_or_default();
            let mut ports: Vec<PortMap> = c
                .ports
                .unwrap_or_default()
                .into_iter()
                .map(|p| PortMap {
                    host: p.public_port,
                    container: p.private_port,
                    proto: p.typ.map(|t| t.to_string()).unwrap_or_default(),
                })
                .collect();
            ports.sort_by_key(|p| (p.host.is_none(), p.host, p.container));
            let mut networks: Vec<String> = c
                .network_settings
                .and_then(|n| n.networks)
                .map(|n| n.into_keys().collect())
                .unwrap_or_default();
            networks.sort();
            let volumes = c
                .mounts
                .unwrap_or_default()
                .into_iter()
                .filter_map(|m| m.name)
                .collect();
            let k8s = labels.get("io.kubernetes.pod.name").map(|pod| K8s {
                namespace: labels
                    .get("io.kubernetes.pod.namespace")
                    .cloned()
                    .unwrap_or_else(|| "default".into()),
                pod: pod.clone(),
                container: labels
                    .get("io.kubernetes.container.name")
                    .cloned()
                    .unwrap_or_default(),
                sandbox: labels.get("io.kubernetes.docker.type").map(String::as_str)
                    == Some("podsandbox"),
            });
            ContainerRow {
                k8s,
                id: c.id.unwrap_or_default(),
                name,
                image: c.image.unwrap_or_default(),
                image_id: c.image_id.unwrap_or_default(),
                state: CState::parse(&c.state.map(|s| s.to_string()).unwrap_or_default()),
                status: c.status.unwrap_or_default(),
                ports,
                created: c.created.unwrap_or(0),
                project: labels.get("com.docker.compose.project").cloned(),
                service: labels.get("com.docker.compose.service").cloned(),
                compose_file: labels
                    .get("com.docker.compose.project.config_files")
                    .and_then(|files| files.split(',').next())
                    .map(str::to_string),
                networks,
                volumes,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let mut image_use: HashMap<&str, usize> = HashMap::new();
    let mut volume_use: HashMap<&str, usize> = HashMap::new();
    let mut network_use: HashMap<&str, usize> = HashMap::new();
    for c in &rows {
        *image_use.entry(c.image_id.as_str()).or_default() += 1;
        for v in &c.volumes {
            *volume_use.entry(v.as_str()).or_default() += 1;
        }
        for n in &c.networks {
            *network_use.entry(n.as_str()).or_default() += 1;
        }
    }

    let mut image_rows = Vec::new();
    for img in images.unwrap_or_default() {
        let in_use = image_use.get(img.id.as_str()).copied().unwrap_or(0);
        let tags: Vec<String> = img
            .repo_tags
            .iter()
            .filter(|t| t.as_str() != "<none>:<none>")
            .cloned()
            .collect();
        if tags.is_empty() {
            let name = img
                .repo_digests
                .first()
                .and_then(|d| d.split('@').next())
                .unwrap_or("<none>")
                .to_string();
            image_rows.push(ImageRow {
                id: img.id.clone(),
                name,
                tag: "<none>".into(),
                size: img.size,
                created: img.created,
                in_use,
                dangling: true,
            });
        }
        for t in tags {
            let (name, tag) = match t.rsplit_once(':') {
                Some((n, tg)) if !tg.contains('/') => (n.to_string(), tg.to_string()),
                _ => (t.clone(), "latest".to_string()),
            };
            image_rows.push(ImageRow {
                id: img.id.clone(),
                name,
                tag,
                size: img.size,
                created: img.created,
                in_use,
                dangling: false,
            });
        }
    }
    image_rows.sort_by(|a, b| {
        (a.dangling, a.name.to_lowercase(), &a.tag).cmp(&(
            b.dangling,
            b.name.to_lowercase(),
            &b.tag,
        ))
    });

    let mut volume_rows: Vec<VolumeRow> = volumes
        .ok()
        .and_then(|v| v.volumes)
        .unwrap_or_default()
        .into_iter()
        .map(|v| VolumeRow {
            in_use: volume_use.get(v.name.as_str()).copied().unwrap_or(0),
            name: v.name,
            driver: v.driver,
            mountpoint: v.mountpoint,
            created: v.created_at.unwrap_or_default(),
        })
        .collect();
    volume_rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let mut network_rows: Vec<NetworkRow> = networks
        .unwrap_or_default()
        .into_iter()
        .map(|n| {
            let name = n.name.unwrap_or_default();
            let subnet = n
                .ipam
                .and_then(|i| i.config)
                .and_then(|c| c.into_iter().find_map(|c| c.subnet))
                .unwrap_or_default();
            NetworkRow {
                id: n.id.unwrap_or_default(),
                builtin: matches!(name.as_str(), "bridge" | "host" | "none"),
                in_use: network_use.get(name.as_str()).copied().unwrap_or(0),
                name,
                driver: n.driver.unwrap_or_default(),
                scope: n.scope.unwrap_or_default(),
                subnet,
            }
        })
        .collect();
    network_rows.sort_by(|a, b| {
        (!a.builtin, a.name.to_lowercase()).cmp(&(!b.builtin, b.name.to_lowercase()))
    });

    Ok(Snapshot {
        containers: rows,
        images: image_rows,
        volumes: volume_rows,
        networks: network_rows,
    })
}

// ---------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerOp {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Kill,
    Remove,
}

impl ContainerOp {
    pub fn past(self) -> &'static str {
        match self {
            ContainerOp::Start => "Started",
            ContainerOp::Stop => "Stopped",
            ContainerOp::Restart => "Restarted",
            ContainerOp::Pause => "Paused",
            ContainerOp::Unpause => "Resumed",
            ContainerOp::Kill => "Killed",
            ContainerOp::Remove => "Removed",
        }
    }
}

/// What a Compose service waits for in a service it depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Started,
    Healthy,
    Completed,
}

/// Reads Compose's `com.docker.compose.depends_on` label, which looks like
/// `db:service_healthy:false,cache:service_started:true`.
pub fn parse_depends_on(label: &str) -> Vec<(String, Wait)> {
    label
        .split(',')
        .filter_map(|entry| {
            let mut parts = entry.trim().split(':');
            let service = parts.next().filter(|s| !s.is_empty())?;
            let wait = match parts.next() {
                Some("service_healthy") => Wait::Healthy,
                Some("service_completed_successfully") => Wait::Completed,
                _ => Wait::Started,
            };
            Some((service.to_string(), wait))
        })
        .collect()
}

/// Orders services so each comes after the ones it depends on. `deps[i]` lists
/// the indexes service `i` depends on. A dependency cycle cannot be honoured;
/// its members keep their given order.
pub fn dependency_order(deps: &[Vec<usize>]) -> Vec<usize> {
    let mut order = Vec::with_capacity(deps.len());
    let mut placed = vec![false; deps.len()];
    while order.len() < deps.len() {
        let ready = (0..deps.len())
            .find(|&i| !placed[i] && deps[i].iter().all(|&d| d >= deps.len() || placed[d]))
            .or_else(|| (0..deps.len()).find(|&i| !placed[i]));
        let Some(i) = ready else { break };
        placed[i] = true;
        order.push(i);
    }
    order
}

/// Blocks until container `id` meets `wait`, as `docker compose up` would.
async fn wait_for(docker: &Docker, id: &str, name: &str, wait: Wait) -> Result<()> {
    if wait == Wait::Started {
        return Ok(());
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    loop {
        let state = serde_json::to_value(docker.inspect_container(id, None).await?)?;
        let state = &state["State"];
        let status = state["Status"].as_str().unwrap_or("");
        match wait {
            Wait::Healthy => match state["Health"]["Status"].as_str() {
                Some("healthy") => return Ok(()),
                Some("unhealthy") => {
                    bail!("{name} is unhealthy, so what depends on it was not started")
                }
                // No health check defined: running is all there is to wait for.
                None | Some("none") | Some("") if status == "running" => return Ok(()),
                _ if matches!(status, "exited" | "dead") => {
                    bail!(
                        "{name} stopped before becoming healthy, so what depends on it was not started"
                    )
                }
                _ => {}
            },
            _ => {
                if status == "exited" {
                    if state["ExitCode"].as_i64() == Some(0) {
                        return Ok(());
                    }
                    bail!("{name} failed, so what depends on it was not started");
                }
            }
        }
        if std::time::Instant::now() > deadline {
            bail!("gave up waiting for {name} after 3 minutes");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Runs `op` on every container of a Compose project. Starting follows the
/// project's `depends_on` (including waiting for health checks); stopping goes
/// the other way round. Returns how many containers were acted on.
pub async fn project_op(
    docker: Docker,
    project: String,
    op: ContainerOp,
    timeout: i32,
) -> Result<usize> {
    struct Member {
        id: String,
        name: String,
        service: String,
        depends: Vec<(String, Wait)>,
        active: bool,
    }
    let members: Vec<Member> = docker
        .list_containers(Some(ListContainersOptionsBuilder::new().all(true).build()))
        .await?
        .into_iter()
        .filter_map(|c| {
            let labels = c.labels.unwrap_or_default();
            if labels.get("com.docker.compose.project") != Some(&project) {
                return None;
            }
            let id = c.id?;
            let name = c
                .names
                .unwrap_or_default()
                .first()
                .map(|n| n.trim_start_matches('/').to_string())
                .unwrap_or_else(|| id.chars().take(12).collect());
            let state = c.state.map(|s| s.to_string()).unwrap_or_default();
            Some(Member {
                id,
                name,
                service: labels
                    .get("com.docker.compose.service")
                    .cloned()
                    .unwrap_or_default(),
                depends: labels
                    .get("com.docker.compose.depends_on")
                    .map(|l| parse_depends_on(l))
                    .unwrap_or_default(),
                active: matches!(state.as_str(), "running" | "paused" | "restarting"),
            })
        })
        .collect();
    let deps: Vec<Vec<usize>> = members
        .iter()
        .map(|m| {
            (0..members.len())
                .filter(|&i| {
                    m.depends
                        .iter()
                        .any(|(service, _)| *service == members[i].service)
                })
                .collect()
        })
        .collect();
    let order = dependency_order(&deps);
    let mut done = 0;

    let stop = matches!(op, ContainerOp::Stop | ContainerOp::Restart);
    let start = matches!(op, ContainerOp::Start | ContainerOp::Restart);
    if !stop && !start {
        // Pause, kill, remove…: order does not matter.
        let results = futures_util::future::join_all(
            members
                .iter()
                .map(|m| container_op(docker.clone(), m.id.clone(), op, timeout)),
        )
        .await;
        if let Some(err) = results.into_iter().find_map(|r| r.err()) {
            return Err(err);
        }
        return Ok(members.len());
    }
    if stop {
        // Dependents first, then what they depend on.
        for &i in order.iter().rev() {
            if members[i].active {
                container_op(
                    docker.clone(),
                    members[i].id.clone(),
                    ContainerOp::Stop,
                    timeout,
                )
                .await?;
                done += 1;
            }
        }
    }
    if start {
        let mut started = 0;
        for &i in &order {
            let m = &members[i];
            for (service, wait) in &m.depends {
                for dep in members.iter().filter(|d| &d.service == service) {
                    wait_for(&docker, &dep.id, &dep.name, *wait).await?;
                }
            }
            if !m.active || op == ContainerOp::Restart {
                container_op(docker.clone(), m.id.clone(), ContainerOp::Start, timeout).await?;
                started += 1;
            }
        }
        done = done.max(started);
    }
    Ok(done)
}

pub async fn container_op(docker: Docker, id: String, op: ContainerOp, timeout: i32) -> Result<()> {
    match op {
        ContainerOp::Start => {
            docker.start_container(&id, None).await?;
        }
        ContainerOp::Stop => {
            docker
                .stop_container(
                    &id,
                    Some(StopContainerOptionsBuilder::new().t(timeout).build()),
                )
                .await?;
        }
        ContainerOp::Restart => {
            docker
                .restart_container(
                    &id,
                    Some(RestartContainerOptionsBuilder::new().t(timeout).build()),
                )
                .await?
        }
        ContainerOp::Pause => docker.pause_container(&id).await?,
        ContainerOp::Unpause => docker.unpause_container(&id).await?,
        ContainerOp::Kill => docker.kill_container(&id, None).await?,
        ContainerOp::Remove => {
            docker
                .remove_container(
                    &id,
                    Some(RemoveContainerOptionsBuilder::new().force(true).build()),
                )
                .await?
        }
    }
    Ok(())
}

pub async fn remove_image(docker: Docker, reference: String, force: bool) -> Result<()> {
    docker
        .remove_image(
            &reference,
            Some(RemoveImageOptionsBuilder::new().force(force).build()),
            None,
        )
        .await?;
    Ok(())
}

pub async fn remove_volume(docker: Docker, name: String) -> Result<()> {
    docker
        .remove_volume(&name, Some(RemoveVolumeOptionsBuilder::new().build()))
        .await?;
    Ok(())
}

pub async fn remove_network(docker: Docker, id: String) -> Result<()> {
    docker.remove_network(&id).await?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PruneKind {
    Containers,
    Images,
    Volumes,
    Networks,
}

impl PruneKind {
    pub fn noun(self) -> &'static str {
        match self {
            PruneKind::Containers => "stopped containers",
            PruneKind::Images => "unused images",
            PruneKind::Volumes => "unused volumes",
            PruneKind::Networks => "unused networks",
        }
    }
}

/// Returns a short human summary of what was removed.
pub async fn prune(docker: Docker, kind: PruneKind) -> Result<String> {
    Ok(match kind {
        PruneKind::Containers => {
            let r = docker
                .prune_containers(None::<PruneContainersOptions>)
                .await?;
            format!(
                "Removed {} containers, reclaimed {}",
                r.containers_deleted.map(|c| c.len()).unwrap_or(0),
                crate::util::bytes(r.space_reclaimed.unwrap_or(0))
            )
        }
        PruneKind::Images => {
            // dangling=false also prunes tagged images that no container uses.
            let mut filters = HashMap::new();
            filters.insert("dangling", vec!["false"]);
            let r = docker
                .prune_images(Some(
                    PruneImagesOptionsBuilder::new().filters(&filters).build(),
                ))
                .await?;
            format!(
                "Removed {} image layers, reclaimed {}",
                r.images_deleted.map(|c| c.len()).unwrap_or(0),
                crate::util::bytes(r.space_reclaimed.unwrap_or(0))
            )
        }
        PruneKind::Volumes => {
            let r = docker.prune_volumes(None::<PruneVolumesOptions>).await?;
            format!(
                "Removed {} volumes, reclaimed {}",
                r.volumes_deleted.map(|c| c.len()).unwrap_or(0),
                crate::util::bytes(r.space_reclaimed.unwrap_or(0))
            )
        }
        PruneKind::Networks => {
            let r = docker.prune_networks(None::<PruneNetworksOptions>).await?;
            format!(
                "Removed {} networks",
                r.networks_deleted.map(|c| c.len()).unwrap_or(0)
            )
        }
    })
}

/// Pulls an image, reporting progress lines through `progress`.
pub async fn pull_image(
    docker: Docker,
    reference: String,
    progress: async_channel::Sender<String>,
) -> Result<()> {
    let (image, tag) = match reference.rsplit_once(':') {
        Some((i, t)) if !t.contains('/') => (i.to_string(), t.to_string()),
        _ => (reference.clone(), "latest".to_string()),
    };
    let opts = CreateImageOptionsBuilder::new()
        .from_image(&image)
        .tag(&tag)
        .build();
    let mut stream = docker.create_image(Some(opts), None, None);
    while let Some(item) = stream.next().await {
        let item = item?;
        if let Some(err) = item.error_detail.and_then(|e| e.message) {
            bail!(err);
        }
        if let Some(status) = item.status {
            let line = match item.id {
                Some(id) => format!("{id}: {status}"),
                None => status,
            };
            let _ = progress.try_send(line);
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DiskUsage {
    pub images: i64,
    pub containers: i64,
    pub volumes: i64,
    pub build_cache: i64,
    pub reclaimable: i64,
}

impl DiskUsage {
    pub fn total(&self) -> i64 {
        self.images + self.containers + self.volumes + self.build_cache
    }
}

/// What the engine's storage is spent on. Slow on large installs, so call sparingly.
pub async fn disk_usage(docker: Docker) -> Result<DiskUsage> {
    let r = docker.df(None).await?;
    let images = r.image_usage.unwrap_or_default();
    let containers = r.container_usage.unwrap_or_default();
    let volumes = r.volume_usage.unwrap_or_default();
    let cache = r.build_cache_usage.unwrap_or_default();
    Ok(DiskUsage {
        images: images.total_size.unwrap_or(0),
        containers: containers.total_size.unwrap_or(0),
        volumes: volumes.total_size.unwrap_or(0),
        build_cache: cache.total_size.unwrap_or(0),
        reclaimable: images.reclaimable.unwrap_or(0)
            + containers.reclaimable.unwrap_or(0)
            + volumes.reclaimable.unwrap_or(0)
            + cache.reclaimable.unwrap_or(0),
    })
}

pub async fn inspect_container(docker: Docker, id: String) -> Result<serde_json::Value> {
    let r = docker.inspect_container(&id, None).await?;
    Ok(serde_json::to_value(r)?)
}

// ---------------------------------------------------------------------------
// Streams. Each returns a receiver; dropping the returned handle stops it.
// ---------------------------------------------------------------------------

/// Aborts the background task when dropped.
pub struct StreamHandle(pub tokio::task::JoinHandle<()>);

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The image references among `references` that the registry now serves a
/// different version of. Images built here, and registries that do not answer,
/// are passed over.
pub async fn outdated_images(docker: Docker, references: Vec<String>) -> HashSet<String> {
    let mut out = HashSet::new();
    for reference in references {
        if reference.starts_with("sha256:") || reference.contains('@') {
            continue;
        }
        let local = docker
            .inspect_image(
                &reference,
                None::<bollard::query_parameters::InspectImageOptions>,
            )
            .await;
        let digests = match local {
            Ok(image) => image.repo_digests.unwrap_or_default(),
            Err(_) => continue,
        };
        // No digest: it never came from a registry.
        if digests.is_empty() {
            continue;
        }
        let Ok(remote) = docker.inspect_registry_image(&reference, None).await else {
            continue;
        };
        let Some(digest) = remote.descriptor.digest else {
            continue;
        };
        if !digests.iter().any(|d| d.ends_with(&digest)) {
            out.insert(reference);
        }
    }
    out
}

/// Emits `()` whenever something the lists show has changed, and what
/// happened to containers for those who want to know more.
pub fn watch_events(
    docker: Docker,
) -> (
    async_channel::Receiver<()>,
    async_channel::Receiver<crate::notify::Happening>,
    StreamHandle,
) {
    let (tx, rx) = async_channel::bounded(1);
    let (happen_tx, happen_rx) = async_channel::bounded(256);
    let handle = RT.spawn(async move {
        let mut filters = HashMap::new();
        filters.insert("type", vec!["container", "image", "volume", "network"]);
        loop {
            let mut stream =
                docker.events(Some(EventsOptionsBuilder::new().filters(&filters).build()));
            while let Some(ev) = stream.next().await {
                let Ok(ev) = ev else { break };
                // exec_* events fire constantly for health checks and change nothing we show.
                if ev.action.as_deref().is_some_and(|a| a.starts_with("exec_")) {
                    continue;
                }
                if ev.typ == Some(bollard::models::EventMessageTypeEnum::CONTAINER) {
                    let actor = ev.actor.unwrap_or_default();
                    let attributes = actor.attributes.unwrap_or_default();
                    let _ = happen_tx.try_send(crate::notify::Happening {
                        id: actor.id.unwrap_or_default(),
                        name: attributes.get("name").cloned().unwrap_or_default(),
                        action: ev.action.unwrap_or_default(),
                        exit_code: attributes.get("exitCode").and_then(|c| c.parse().ok()),
                        at: ev.time.unwrap_or_default(),
                    });
                }
                let _ = tx.try_send(());
            }
            if tx.is_closed() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
    (rx, happen_rx, StreamHandle(handle))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StatSample {
    pub cpu: f64,
    pub mem: u64,
    pub mem_limit: u64,
    pub rx: u64,
    pub tx: u64,
}

pub fn watch_stats(
    docker: Docker,
    id: String,
    tx: async_channel::Sender<(String, StatSample)>,
) -> StreamHandle {
    let handle = RT.spawn(async move {
        let mut stream = docker.stats(&id, Some(StatsOptionsBuilder::new().stream(true).build()));
        while let Some(Ok(s)) = stream.next().await {
            let cpu = (|| {
                let cur = s.cpu_stats.as_ref()?;
                let pre = s.precpu_stats.as_ref()?;
                let total = cur.cpu_usage.as_ref()?.total_usage? as f64
                    - pre.cpu_usage.as_ref()?.total_usage? as f64;
                let system = cur.system_cpu_usage? as f64 - pre.system_cpu_usage? as f64;
                let cpus = cur.online_cpus.unwrap_or(1).max(1) as f64;
                (system > 0.0 && total >= 0.0).then(|| total / system * cpus * 100.0)
            })()
            .unwrap_or(0.0);
            let (mem, mem_limit) = s
                .memory_stats
                .as_ref()
                .map(|m| {
                    let cache = m
                        .stats
                        .as_ref()
                        .and_then(|st| st.get("inactive_file").copied())
                        .unwrap_or(0);
                    (
                        m.usage.unwrap_or(0).saturating_sub(cache),
                        m.limit.unwrap_or(0),
                    )
                })
                .unwrap_or((0, 0));
            let (rx, txb) = s
                .networks
                .as_ref()
                .map(|n| {
                    n.values().fold((0, 0), |(r, t), v| {
                        (r + v.rx_bytes.unwrap_or(0), t + v.tx_bytes.unwrap_or(0))
                    })
                })
                .unwrap_or((0, 0));
            let sample = StatSample {
                cpu,
                mem,
                mem_limit,
                rx,
                tx: txb,
            };
            if tx.send((id.clone(), sample)).await.is_err() {
                return;
            }
        }
    });
    StreamHandle(handle)
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub text: String,
    pub stderr: bool,
}

pub fn watch_logs(
    docker: Docker,
    id: String,
    tail: u32,
    timestamps: bool,
) -> (async_channel::Receiver<LogLine>, StreamHandle) {
    let (tx, rx) = async_channel::bounded(4096);
    let handle = RT.spawn(async move {
        let opts = LogsOptionsBuilder::new()
            .follow(true)
            .stdout(true)
            .stderr(true)
            .timestamps(timestamps)
            .tail(&tail.to_string())
            .build();
        let mut stream = docker.logs(&id, Some(opts));
        // Frames are arbitrary chunks, so carry partial lines per stream.
        let mut pending: [String; 2] = [String::new(), String::new()];
        while let Some(item) = stream.next().await {
            let chunk = match item {
                Ok(c) => c,
                Err(err) => {
                    let _ = tx
                        .send(LogLine {
                            text: format!("[log stream ended: {err}]"),
                            stderr: true,
                        })
                        .await;
                    return;
                }
            };
            let stderr = matches!(chunk, bollard::container::LogOutput::StdErr { .. });
            let buf = &mut pending[stderr as usize];
            buf.push_str(&String::from_utf8_lossy(chunk.as_ref()));
            while let Some(pos) = buf.find('\n') {
                let line: String = buf.drain(..=pos).collect();
                let text = crate::util::clean_line(line.trim_end_matches(['\n', '\r']));
                if tx.send(LogLine { text, stderr }).await.is_err() {
                    return;
                }
            }
        }
        for (i, rest) in pending.into_iter().enumerate() {
            if !rest.is_empty() {
                let _ = tx
                    .send(LogLine {
                        text: crate::util::clean_line(&rest),
                        stderr: i == 1,
                    })
                    .await;
            }
        }
    });
    (rx, StreamHandle(handle))
}

#[cfg(test)]
mod tests {
    use super::{Wait, dependency_order, parse_depends_on};

    #[cfg(windows)]
    #[test]
    fn finds_named_pipes() {
        // Windows always has pipes of its own.
        let first = std::fs::read_dir(r"\\.\pipe\")
            .ok()
            .and_then(|mut pipes| pipes.next()?.ok())
            .expect("pipes can be listed");
        let name = first.file_name().to_string_lossy().into_owned();
        assert!(super::pipe_exists(&format!("//./pipe/{name}")));
        assert!(!super::pipe_exists("//./pipe/portreeve-no-such-pipe"));
    }

    #[test]
    fn reads_compose_dependencies() {
        assert_eq!(
            parse_depends_on("db:service_healthy:false,cache:service_started:true"),
            vec![
                ("db".to_string(), Wait::Healthy),
                ("cache".to_string(), Wait::Started)
            ]
        );
        assert_eq!(
            parse_depends_on("migrate:service_completed_successfully:false"),
            vec![("migrate".to_string(), Wait::Completed)]
        );
        assert!(parse_depends_on("").is_empty());
    }

    #[test]
    fn dependencies_start_first() {
        // editor → api → db, listed in the wrong order.
        assert_eq!(dependency_order(&[vec![1], vec![2], vec![]]), vec![2, 1, 0]);
        // A cycle still yields every service once.
        let mut cyclic = dependency_order(&[vec![1], vec![0]]);
        cyclic.sort_unstable();
        assert_eq!(cyclic, vec![0, 1]);
    }

    #[test]
    #[ignore = "needs PORTREEVE_TEST_ENGINE and the network"]
    fn tells_which_images_have_newer_versions() {
        use super::{RT, outdated_images, pull_image, test_engine};
        use bollard::query_parameters::{RemoveImageOptions, TagImageOptionsBuilder};
        use std::collections::HashSet;
        let docker = test_engine();
        RT.block_on(async {
            let (tx, _rx) = async_channel::unbounded();
            // An old release, tagged as the latest, stands in for one pulled long ago.
            pull_image(docker.clone(), "busybox:1.36.0".into(), tx.clone())
                .await
                .unwrap();
            pull_image(docker.clone(), "alpine:3.20".into(), tx)
                .await
                .unwrap();
            let tag = TagImageOptionsBuilder::new()
                .repo("busybox")
                .tag("latest")
                .build();
            docker.tag_image("busybox:1.36.0", Some(tag)).await.unwrap();
            let references = ["busybox:latest", "alpine:3.20", "sha256:abc"].map(String::from);
            let outdated = outdated_images(docker.clone(), references.to_vec()).await;
            for image in ["busybox:latest", "busybox:1.36.0"] {
                let _ = docker
                    .remove_image(image, None::<RemoveImageOptions>, None)
                    .await;
            }
            assert_eq!(outdated, HashSet::from(["busybox:latest".to_string()]));
        });
    }
}
