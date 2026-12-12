//! What the run and edit forms collect about a container, how that becomes a
//! create request, and replacing a container with an edited or updated copy.

use crate::engine;
use anyhow::{Context as _, Result, anyhow, bail};
use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, EndpointSettings, HostConfig, ImageConfig, NetworkingConfig, PortBinding,
    RestartPolicy, RestartPolicyNameEnum,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, RemoveContainerOptionsBuilder, RenameContainerOptionsBuilder,
    StartContainerOptions, StopContainerOptionsBuilder,
};
use std::collections::HashMap;

/// A container as the forms see it. Lists hold one entry per row, written the
/// way the `docker` command takes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub image: String,
    pub name: String,
    /// `8080:80`, `127.0.0.1:8080:80`, `53:53/udp`, or `80` for any free port.
    pub ports: Vec<String>,
    /// `KEY=value`.
    pub env: Vec<String>,
    /// `volume:/path`, `/host/path:/path:ro`, or `/path` for an anonymous volume.
    pub volumes: Vec<String>,
    /// no, always, unless-stopped or on-failure.
    pub restart: String,
    pub command: String,
    pub entrypoint: String,
    pub workdir: String,
    pub user: String,
    pub hostname: String,
    pub network: String,
    /// `key=value`.
    pub labels: Vec<String>,
    /// `512m`, `2g`, or a number of bytes.
    pub memory: String,
    /// `1.5` for one and a half cores.
    pub cpus: String,
    /// `host:ip`.
    pub extra_hosts: Vec<String>,
    pub privileged: bool,
    pub read_only: bool,
    pub auto_remove: bool,
    /// Keep standard input open with a terminal attached (`-it`).
    pub interactive: bool,
    pub init: bool,
}

/// Splits a command line the way a shell would: quotes group, backslash escapes.
pub fn split_words(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => match chars.next() {
                Some(next @ ('"' | '\\' | '$' | '`')) => word.push(next),
                Some(next) => {
                    word.push('\\');
                    word.push(next);
                }
                None => word.push('\\'),
            },
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                    started = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => word.push(c),
        }
    }
    if quote.is_some() {
        bail!("a quote is not closed in: {line}");
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    Ok(words)
}

/// Quotes a word for a POSIX shell when it needs it.
pub fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn join_words(words: &[String]) -> String {
    words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ")
}

/// `512m` → bytes. Empty means no limit.
fn parse_memory(text: &str) -> Result<Option<i64>> {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return Ok(None);
    }
    let t = t.strip_suffix('b').unwrap_or(&t);
    let (number, scale) = match t.chars().last() {
        Some('k') => (&t[..t.len() - 1], 1u64 << 10),
        Some('m') => (&t[..t.len() - 1], 1 << 20),
        Some('g') => (&t[..t.len() - 1], 1 << 30),
        _ => (t, 1),
    };
    let value: f64 = number
        .trim()
        .parse()
        .map_err(|_| anyhow!("memory limit {text:?} is not a size such as 512m or 2g"))?;
    if value <= 0. {
        bail!("memory limit {text:?} must be more than zero");
    }
    Ok(Some((value * scale as f64) as i64))
}

fn format_memory(bytes: i64) -> String {
    for (scale, unit) in [(1i64 << 30, "g"), (1 << 20, "m"), (1 << 10, "k")] {
        if bytes >= scale && bytes % scale == 0 {
            return format!("{}{unit}", bytes / scale);
        }
    }
    bytes.to_string()
}

/// One published port: the key the engine files it under, and where it listens.
fn parse_port(text: &str) -> Result<(String, PortBinding)> {
    let bad = || anyhow!("port {text:?} is not of the form 8080:80, 127.0.0.1:8080:80 or 80/udp");
    let (mapping, proto) = match text.trim().rsplit_once('/') {
        Some((m, p)) => (m, p.to_lowercase()),
        None => (text.trim(), "tcp".to_string()),
    };
    if !matches!(proto.as_str(), "tcp" | "udp" | "sctp") {
        return Err(bad());
    }
    // The address may be an IPv6 one in brackets, which has colons of its own.
    let (ip, rest) = match mapping.strip_prefix('[') {
        Some(after) => {
            let (ip, rest) = after.split_once("]:").ok_or_else(bad)?;
            (ip.to_string(), rest)
        }
        None => match mapping.matches(':').count() {
            2 => {
                let (ip, rest) = mapping.split_once(':').ok_or_else(bad)?;
                (ip.to_string(), rest)
            }
            0 | 1 => (String::new(), mapping),
            _ => return Err(bad()),
        },
    };
    let (host, container) = match rest.split_once(':') {
        Some((h, c)) => (h, c),
        None => ("", rest),
    };
    let valid = |p: &str| {
        let (from, to) = p.split_once('-').unwrap_or((p, p));
        from.parse::<u16>().is_ok() && to.parse::<u16>().is_ok()
    };
    if !valid(container) || !(host.is_empty() || valid(host)) {
        return Err(bad());
    }
    Ok((
        format!("{container}/{proto}"),
        PortBinding {
            host_ip: Some(ip),
            host_port: Some(host.to_string()),
        },
    ))
}

fn format_port(key: &str, binding: &PortBinding) -> String {
    let (container, proto) = key.split_once('/').unwrap_or((key, "tcp"));
    let ip = binding.host_ip.as_deref().unwrap_or("");
    let host = binding.host_port.as_deref().unwrap_or("");
    let mut out = String::new();
    if !ip.is_empty() && ip != "0.0.0.0" && ip != "::" {
        if ip.contains(':') {
            out.push_str(&format!("[{ip}]:"));
        } else {
            out.push_str(&format!("{ip}:"));
        }
    }
    if !host.is_empty() || !out.is_empty() {
        out.push_str(&format!("{host}:"));
    }
    out.push_str(container);
    if proto != "tcp" {
        out.push_str(&format!("/{proto}"));
    }
    out
}

fn pairs(lines: &[String], what: &str) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for line in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        if key.trim().is_empty() {
            bail!("{what} {line:?} has no name before the =");
        }
        out.insert(key.trim().to_string(), value.to_string());
    }
    Ok(out)
}

fn filled(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn text(value: &str) -> Option<String> {
    Some(value.trim().to_string()).filter(|v| !v.is_empty())
}

/// How a mount is written in the volumes list.
fn mount_line(mount: &bollard::models::Mount) -> Option<String> {
    let target = mount.target.as_deref()?;
    let source = mount.source.as_deref().unwrap_or("");
    let mut line = if source.is_empty() {
        target.to_string()
    } else {
        format!("{source}:{target}")
    };
    if mount.read_only == Some(true) {
        line.push_str(":ro");
    }
    Some(line)
}

impl Spec {
    /// Reads a create request back into form fields.
    pub fn from_body(name: &str, body: &ContainerCreateBody) -> Self {
        let host = body.host_config.clone().unwrap_or_default();
        let mut ports: Vec<String> = host
            .port_bindings
            .iter()
            .flatten()
            .flat_map(|(key, bindings)| {
                bindings
                    .iter()
                    .flatten()
                    .map(move |b| format_port(key, b))
                    .collect::<Vec<_>>()
            })
            .collect();
        ports.sort();
        let mut volumes: Vec<String> = host.binds.clone().unwrap_or_default();
        volumes.extend(host.mounts.iter().flatten().filter_map(mount_line));
        volumes.extend(body.volumes.iter().flatten().cloned());
        let mut labels: Vec<String> = body
            .labels
            .iter()
            .flatten()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        labels.sort();
        let network = host
            .network_mode
            .clone()
            .filter(|n| n != "default" && n != "bridge")
            .unwrap_or_default();
        Spec {
            image: body.image.clone().unwrap_or_default(),
            name: name.trim_start_matches('/').to_string(),
            ports,
            env: body.env.clone().unwrap_or_default(),
            volumes,
            restart: host
                .restart_policy
                .and_then(|r| r.name)
                .map(|n| n.to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "no".into()),
            command: body.cmd.as_deref().map(join_words).unwrap_or_default(),
            entrypoint: body
                .entrypoint
                .as_deref()
                .map(join_words)
                .unwrap_or_default(),
            workdir: body.working_dir.clone().unwrap_or_default(),
            user: body.user.clone().unwrap_or_default(),
            hostname: body.hostname.clone().unwrap_or_default(),
            network,
            labels,
            memory: host
                .memory
                .filter(|m| *m > 0)
                .map(format_memory)
                .unwrap_or_default(),
            cpus: host
                .nano_cpus
                .filter(|n| *n > 0)
                .map(|n| format!("{}", n as f64 / 1e9))
                .unwrap_or_default(),
            extra_hosts: host.extra_hosts.clone().unwrap_or_default(),
            privileged: host.privileged == Some(true),
            read_only: host.readonly_rootfs == Some(true),
            auto_remove: host.auto_remove == Some(true),
            interactive: body.tty == Some(true) && body.open_stdin == Some(true),
            init: host.init == Some(true),
        }
    }

    /// Writes the form fields into a create request, leaving alone everything
    /// the form does not cover.
    pub fn apply(&self, body: &mut ContainerCreateBody) -> Result<()> {
        let image = self.image.trim();
        if image.is_empty() {
            bail!("an image is needed, such as nginx:alpine");
        }
        body.image = Some(image.to_string());

        let mut host: HostConfig = body.host_config.take().unwrap_or_default();

        let mut bindings: HashMap<String, Option<Vec<PortBinding>>> = HashMap::new();
        for port in filled(&self.ports) {
            let (key, binding) = parse_port(&port)?;
            bindings
                .entry(key)
                .or_insert_with(|| Some(Vec::new()))
                .get_or_insert_with(Vec::new)
                .push(binding);
        }
        let mut exposed = body.exposed_ports.take().unwrap_or_default();
        for key in bindings.keys() {
            if !exposed.contains(key) {
                exposed.push(key.clone());
            }
        }
        body.exposed_ports = Some(exposed).filter(|e| !e.is_empty());
        host.port_bindings = Some(bindings).filter(|b| !b.is_empty());

        pairs(&self.env, "variable")?;
        body.env = Some(filled(&self.env)).filter(|e| !e.is_empty());

        // Mounts that are still listed stay as they are, with their options;
        // everything else is taken as written.
        let mut wanted = filled(&self.volumes);
        let kept: Vec<_> = host
            .mounts
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|m| {
                let line = mount_line(m);
                match wanted.iter().position(|w| Some(w) == line.as_ref()) {
                    Some(at) => {
                        wanted.remove(at);
                        true
                    }
                    None => false,
                }
            })
            .collect();
        host.mounts = Some(kept).filter(|m| !m.is_empty());
        let (binds, anonymous): (Vec<String>, Vec<String>) =
            wanted.into_iter().partition(|w| w.contains(':'));
        for bind in &binds {
            let target = bind.splitn(3, ':').nth(1).unwrap_or("");
            // A Windows path as the source has a colon of its own.
            if !target.starts_with('/') && !bind.contains(":\\") && !bind.contains(":/") {
                bail!("volume {bind:?} should be source:/path/in/container");
            }
        }
        host.binds = Some(binds).filter(|b| !b.is_empty());
        body.volumes = Some(anonymous).filter(|a| !a.is_empty());

        let restart = match self.restart.trim() {
            "" | "no" => RestartPolicyNameEnum::NO,
            "always" => RestartPolicyNameEnum::ALWAYS,
            "unless-stopped" => RestartPolicyNameEnum::UNLESS_STOPPED,
            "on-failure" => RestartPolicyNameEnum::ON_FAILURE,
            other => bail!("unknown restart policy {other:?}"),
        };
        let retries = host
            .restart_policy
            .as_ref()
            .and_then(|r| r.maximum_retry_count)
            .filter(|_| restart == RestartPolicyNameEnum::ON_FAILURE);
        host.restart_policy = Some(RestartPolicy {
            name: Some(restart),
            maximum_retry_count: retries,
        });

        body.cmd = Some(split_words(&self.command)?).filter(|c| !c.is_empty());
        body.entrypoint = Some(split_words(&self.entrypoint)?).filter(|c| !c.is_empty());
        body.working_dir = text(&self.workdir);
        body.user = text(&self.user);
        body.hostname = text(&self.hostname);

        let labels = pairs(&self.labels, "label")?;
        body.labels = Some(labels).filter(|l| !l.is_empty());

        let network = self.network.trim();
        let before = host.network_mode.clone().unwrap_or_default();
        let same = network == before
            || (network.is_empty() && matches!(before.as_str(), "" | "default" | "bridge"));
        if !same {
            host.network_mode = text(network);
            // The old network's addresses and aliases do not carry over.
            body.networking_config = text(network)
                .filter(|n| !matches!(n.as_str(), "host" | "none") && !n.starts_with("container:"))
                .map(|n| NetworkingConfig {
                    endpoints_config: Some([(n, EndpointSettings::default())].into()),
                });
        }

        host.memory = parse_memory(&self.memory)?;
        host.nano_cpus = match self.cpus.trim() {
            "" => None,
            cpus => {
                let n: f64 = cpus
                    .parse()
                    .ok()
                    .filter(|n: &f64| *n > 0.)
                    .ok_or_else(|| anyhow!("CPU limit {cpus:?} is not a number such as 1.5"))?;
                Some((n * 1e9) as i64)
            }
        };
        for entry in filled(&self.extra_hosts) {
            if !entry.contains(':') {
                bail!("extra host {entry:?} should be name:address");
            }
        }
        host.extra_hosts = Some(filled(&self.extra_hosts)).filter(|h| !h.is_empty());
        host.privileged = Some(self.privileged);
        host.readonly_rootfs = Some(self.read_only);
        host.auto_remove = Some(self.auto_remove);
        if self.auto_remove && restart != RestartPolicyNameEnum::NO {
            bail!("a container that removes itself cannot also have a restart policy");
        }
        host.init = self.init.then_some(true);
        body.tty = Some(self.interactive);
        body.open_stdin = Some(self.interactive);
        body.host_config = Some(host);
        Ok(())
    }

    /// The `docker run` command that makes the same container.
    pub fn command_line(&self) -> String {
        let mut out: Vec<String> = vec!["docker".into(), "run".into(), "-d".into()];
        let mut flag = |name: &str, value: &str| {
            if !value.trim().is_empty() {
                out.push(name.to_string());
                out.push(quote(value.trim()));
            }
        };
        flag("--name", &self.name);
        for p in &self.ports {
            flag("-p", p);
        }
        for e in &self.env {
            flag("-e", e);
        }
        for v in &self.volumes {
            flag("-v", v);
        }
        if !matches!(self.restart.trim(), "" | "no") {
            flag("--restart", &self.restart);
        }
        flag("--network", &self.network);
        flag("-w", &self.workdir);
        flag("-u", &self.user);
        flag("-h", &self.hostname);
        for l in &self.labels {
            flag("-l", l);
        }
        flag("-m", &self.memory);
        flag("--cpus", &self.cpus);
        for h in &self.extra_hosts {
            flag("--add-host", h);
        }
        let entry = split_words(&self.entrypoint).unwrap_or_default();
        if let Some(first) = entry.first() {
            flag("--entrypoint", first);
        }
        for (on, name) in [
            (self.privileged, "--privileged"),
            (self.read_only, "--read-only"),
            (self.auto_remove, "--rm"),
            (self.init, "--init"),
            (self.interactive, "-it"),
        ] {
            if on {
                out.push(name.into());
            }
        }
        out.push(quote(self.image.trim()));
        // `--entrypoint` takes one word; the rest of it goes in front of the command.
        out.extend(entry.iter().skip(1).map(|w| quote(w)));
        if !self.command.trim().is_empty() {
            out.push(self.command.trim().to_string());
        }
        out.join(" ")
    }
}

/// Takes out of a create request what its image supplies anyway, so that a
/// container recreated from a newer image picks up that image's own settings.
fn strip_image_defaults(body: &mut ContainerCreateBody, image: &ImageConfig) {
    fn same<T: PartialEq>(mine: &Option<T>, theirs: &Option<T>) -> bool {
        mine.is_some() && mine == theirs
    }
    if let (Some(env), Some(theirs)) = (&mut body.env, &image.env) {
        env.retain(|e| !theirs.contains(e));
    }
    if same(&body.cmd, &image.cmd) {
        body.cmd = None;
    }
    if same(&body.entrypoint, &image.entrypoint) {
        body.entrypoint = None;
    }
    if same(&body.working_dir, &image.working_dir) {
        body.working_dir = None;
    }
    if same(&body.user, &image.user) {
        body.user = None;
    }
    if same(&body.stop_signal, &image.stop_signal) {
        body.stop_signal = None;
    }
    if same(&body.healthcheck, &image.healthcheck) {
        body.healthcheck = None;
    }
    if let (Some(labels), Some(theirs)) = (&mut body.labels, &image.labels) {
        labels.retain(|k, v| theirs.get(k) != Some(v));
    }
    if let (Some(ports), Some(theirs)) = (&mut body.exposed_ports, &image.exposed_ports) {
        ports.retain(|p| !theirs.contains(p));
    }
    if let (Some(volumes), Some(theirs)) = (&mut body.volumes, &image.volumes) {
        volumes.retain(|v| !theirs.contains(v));
    }
    // The engine fills in a hostname from the container's ID.
    body.hostname = None;
}

/// A container's configuration as it would be asked for today: its name, the
/// request that recreates it, and whether it is running.
async fn current(docker: &Docker, id: &str) -> Result<(String, ContainerCreateBody, bool)> {
    let inspect = docker.inspect_container(id, None).await?;
    let name = inspect
        .name
        .clone()
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string();
    let running = inspect
        .state
        .as_ref()
        .and_then(|s| s.running)
        .unwrap_or(false);
    let short: String = inspect
        .id
        .clone()
        .unwrap_or_default()
        .chars()
        .take(12)
        .collect();
    let value = serde_json::to_value(&inspect)?;
    let mut body = crate::migrate::recreate_body(&value)?;
    // The engine names a container after its own ID unless told otherwise.
    let own_hostname = body.hostname.as_deref() == Some(short.as_str());
    if let Some(image_id) = inspect.image.as_deref() {
        if let Ok(image) = docker
            .inspect_image(
                image_id,
                None::<bollard::query_parameters::InspectImageOptions>,
            )
            .await
        {
            if let Some(config) = &image.config {
                let hostname = body.hostname.clone();
                strip_image_defaults(&mut body, config);
                body.hostname = hostname;
            }
        }
    }
    if own_hostname {
        body.hostname = None;
    }
    // Anonymous volumes hold data too: mount them by name so the copy keeps them.
    let host = body.host_config.get_or_insert_with(Default::default);
    let covered: Vec<String> = host
        .binds
        .iter()
        .flatten()
        .filter_map(|b| b.splitn(3, ':').nth(1).map(str::to_string))
        .chain(
            host.mounts
                .iter()
                .flatten()
                .filter_map(|m| m.target.clone()),
        )
        .collect();
    for mount in inspect.mounts.iter().flatten() {
        let is_volume = mount.typ.as_deref() == Some("volume");
        if let (true, Some(name), Some(target)) = (is_volume, &mount.name, &mount.destination) {
            if !covered.contains(target) {
                let mode = if mount.rw == Some(false) { ":ro" } else { "" };
                host.binds
                    .get_or_insert_with(Vec::new)
                    .push(format!("{name}:{target}{mode}"));
            }
        }
    }
    if let Some(volumes) = &mut body.volumes {
        let named: Vec<String> = host
            .binds
            .iter()
            .flatten()
            .filter_map(|b| b.splitn(3, ':').nth(1).map(str::to_string))
            .collect();
        volumes.retain(|v| !named.contains(v));
    }
    Ok((name, body, running))
}

/// The form fields of an existing container.
pub async fn load(docker: Docker, id: String) -> Result<Spec> {
    let (name, body, _) = current(&docker, &id).await?;
    Ok(Spec::from_body(&name, &body))
}

async fn say(progress: &Option<async_channel::Sender<String>>, line: impl Into<String>) {
    if let Some(tx) = progress {
        let _ = tx.send(line.into()).await;
    }
}

/// Pulls `image` unless the engine has it already (or always, with `refresh`).
async fn ensure_image(
    docker: &Docker,
    image: &str,
    refresh: bool,
    progress: &Option<async_channel::Sender<String>>,
) -> Result<()> {
    if !refresh
        && docker
            .inspect_image(
                image,
                None::<bollard::query_parameters::InspectImageOptions>,
            )
            .await
            .is_ok()
    {
        return Ok(());
    }
    say(progress, format!("Pulling {image}…")).await;
    let (tx, rx) = async_channel::bounded::<String>(256);
    let forward = async {
        while let Ok(line) = rx.recv().await {
            say(progress, line).await;
        }
    };
    let (result, _) = tokio::join!(
        engine::pull_image(docker.clone(), image.to_string(), tx),
        forward
    );
    result.with_context(|| format!("pulling {image}"))
}

/// Creates a container from the form, pulling its image first if needed, and
/// starts it unless `start` is off. Returns the new container's ID.
pub async fn run(
    docker: Docker,
    spec: Spec,
    start: bool,
    progress: Option<async_channel::Sender<String>>,
) -> Result<String> {
    let mut body = ContainerCreateBody::default();
    spec.apply(&mut body)?;
    ensure_image(&docker, spec.image.trim(), false, &progress).await?;
    say(&progress, "Creating the container…").await;
    let options = text(&spec.name).map(|n| CreateContainerOptionsBuilder::new().name(&n).build());
    let created = docker.create_container(options, body).await?;
    if start {
        if let Err(err) = docker
            .start_container(&created.id, None::<StartContainerOptions>)
            .await
        {
            // Leave nothing half-made behind.
            let _ = docker
                .remove_container(
                    &created.id,
                    Some(RemoveContainerOptionsBuilder::new().force(true).build()),
                )
                .await;
            return Err(err).context("the container was created but would not start");
        }
    }
    Ok(created.id)
}

/// Replaces a container with a new one of the same name: with `edit`, as the
/// form now describes it; with `refresh`, from a freshly pulled image. The old
/// container is kept until the new one is up, and put back if that fails.
pub async fn recreate(
    docker: Docker,
    id: String,
    edit: Option<Spec>,
    refresh: bool,
    timeout: i32,
    progress: Option<async_channel::Sender<String>>,
) -> Result<String> {
    let (old_name, mut body, was_running) = current(&docker, &id).await?;
    let mut name = old_name.clone();
    if let Some(spec) = &edit {
        spec.apply(&mut body)?;
        if let Some(wanted) = text(&spec.name) {
            name = wanted;
        }
    }
    let image = body
        .image
        .clone()
        .ok_or_else(|| anyhow!("the container does not say which image it uses"))?;
    ensure_image(&docker, &image, refresh, &progress).await?;

    if was_running {
        say(&progress, format!("Stopping {old_name}…")).await;
        docker
            .stop_container(
                &id,
                Some(StopContainerOptionsBuilder::new().t(timeout).build()),
            )
            .await?;
    }
    let short: String = id.chars().take(8).collect();
    let parked = format!("{old_name}-replaced-{short}");
    docker
        .rename_container(
            &id,
            RenameContainerOptionsBuilder::new().name(&parked).build(),
        )
        .await?;
    // From here on, a failure has to put the old container back.
    let restore = |docker: Docker, id: String, old_name: String| async move {
        let _ = docker
            .rename_container(
                &id,
                RenameContainerOptionsBuilder::new().name(&old_name).build(),
            )
            .await;
        if was_running {
            let _ = docker
                .start_container(&id, None::<StartContainerOptions>)
                .await;
        }
    };

    say(&progress, format!("Creating {name}…")).await;
    let created = match docker
        .create_container(
            Some(CreateContainerOptionsBuilder::new().name(&name).build()),
            body,
        )
        .await
    {
        Ok(created) => created,
        Err(err) => {
            restore(docker.clone(), id.clone(), old_name.clone()).await;
            return Err(err).context("the new container could not be created; the old one is back");
        }
    };
    if was_running {
        if let Err(err) = docker
            .start_container(&created.id, None::<StartContainerOptions>)
            .await
        {
            let _ = docker
                .remove_container(
                    &created.id,
                    Some(RemoveContainerOptionsBuilder::new().force(true).build()),
                )
                .await;
            restore(docker.clone(), id.clone(), old_name.clone()).await;
            return Err(err).context("the new container would not start; the old one is back");
        }
    }
    docker
        .remove_container(
            &id,
            Some(RemoveContainerOptionsBuilder::new().force(true).build()),
        )
        .await
        .context("the new container is up, but the old one could not be removed")?;
    Ok(created.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_and_quotes_words() {
        assert_eq!(
            split_words(r#"sh -c "echo 'hi there' && sleep 1" plain\ word ''"#).unwrap(),
            lines(&["sh", "-c", "echo 'hi there' && sleep 1", "plain word", ""])
        );
        assert!(split_words("sh -c 'unterminated").is_err());
        assert_eq!(quote("nginx:alpine"), "nginx:alpine");
        assert_eq!(quote("it's here"), r#"'it'\''s here'"#);
        let words = lines(&["sh", "-c", "echo $HOME; ls -la", ""]);
        assert_eq!(split_words(&join_words(&words)).unwrap(), words);
    }

    #[test]
    fn reads_ports() {
        let (key, b) = parse_port("8080:80").unwrap();
        assert_eq!(
            (key.as_str(), b.host_port.as_deref(), b.host_ip.as_deref()),
            ("80/tcp", Some("8080"), Some(""))
        );
        let (key, b) = parse_port("127.0.0.1:5353:53/udp").unwrap();
        assert_eq!(key, "53/udp");
        assert_eq!(format_port(&key, &b), "127.0.0.1:5353:53/udp");
        let (key, b) = parse_port("[::1]:8080:80").unwrap();
        assert_eq!(format_port(&key, &b), "[::1]:8080:80");
        let (key, b) = parse_port("80").unwrap();
        assert_eq!(format_port(&key, &b), "80");
        for bad in ["", "abc", "80:80:80:80", "8080:80/icmp", "99999:80"] {
            assert!(parse_port(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_sizes() {
        assert_eq!(parse_memory("512m").unwrap(), Some(512 << 20));
        assert_eq!(parse_memory("1.5g").unwrap(), Some(3 << 29));
        assert_eq!(parse_memory(" 2GB ").unwrap(), Some(2 << 30));
        assert_eq!(parse_memory("").unwrap(), None);
        assert!(parse_memory("lots").is_err());
        assert_eq!(format_memory(512 << 20), "512m");
        assert_eq!(format_memory(3 << 30), "3g");
    }

    fn sample() -> Spec {
        Spec {
            image: "nginx:alpine".into(),
            name: "web".into(),
            ports: lines(&["127.0.0.1:8080:80", "8443:443"]),
            env: lines(&["MODE=fast", "GREETING=hello world"]),
            volumes: lines(&["site:/usr/share/nginx/html:ro", "/cache"]),
            restart: "unless-stopped".into(),
            command: "nginx -g 'daemon off;'".into(),
            workdir: "/srv".into(),
            labels: lines(&["team=web"]),
            memory: "256m".into(),
            cpus: "0.5".into(),
            extra_hosts: lines(&["db:10.0.0.5"]),
            init: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_form_survives_the_round_trip() {
        let spec = sample();
        let mut body = ContainerCreateBody::default();
        spec.apply(&mut body).unwrap();
        assert_eq!(Spec::from_body("/web", &body), spec);
        let host = body.host_config.as_ref().unwrap();
        assert_eq!(host.memory, Some(256 << 20));
        assert_eq!(host.nano_cpus, Some(500_000_000));
        assert_eq!(body.volumes, Some(lines(&["/cache"])));
        assert_eq!(body.cmd, Some(lines(&["nginx", "-g", "daemon off;"])));
    }

    #[test]
    fn rejects_what_cannot_work() {
        let mut body = ContainerCreateBody::default();
        let broken = |edit: fn(&mut Spec)| {
            let mut spec = sample();
            edit(&mut spec);
            spec
        };
        assert!(broken(|s| s.image.clear()).apply(&mut body).is_err());
        assert!(
            broken(|s| s.ports.push("eighty".into()))
                .apply(&mut body)
                .is_err()
        );
        assert!(
            broken(|s| s.restart = "sometimes".into())
                .apply(&mut body)
                .is_err()
        );
        assert!(broken(|s| s.auto_remove = true).apply(&mut body).is_err());
        assert!(
            broken(|s| s.env.push("=nameless".into()))
                .apply(&mut body)
                .is_err()
        );
    }

    #[test]
    fn writes_the_docker_command() {
        assert_eq!(
            sample().command_line(),
            "docker run -d --name web -p 127.0.0.1:8080:80 -p 8443:443 -e MODE=fast \
             -e 'GREETING=hello world' -v site:/usr/share/nginx/html:ro -v /cache \
             --restart unless-stopped -w /srv -l team=web -m 256m --cpus 0.5 \
             --add-host db:10.0.0.5 --init nginx:alpine nginx -g 'daemon off;'"
        );
    }

    #[test]
    fn leaves_out_what_the_image_supplies() {
        let image = ImageConfig {
            env: Some(lines(&["PATH=/usr/bin", "NGINX_VERSION=1.27"])),
            cmd: Some(lines(&["nginx"])),
            working_dir: Some("/srv".into()),
            labels: Some([("maintainer".to_string(), "them".to_string())].into()),
            exposed_ports: Some(lines(&["80/tcp"])),
            ..Default::default()
        };
        let mut body = ContainerCreateBody {
            env: Some(lines(&["PATH=/usr/bin", "NGINX_VERSION=1.27", "MODE=fast"])),
            cmd: Some(lines(&["nginx"])),
            working_dir: Some("/app".into()),
            labels: Some(
                [
                    ("maintainer".to_string(), "them".to_string()),
                    ("team".to_string(), "web".to_string()),
                ]
                .into(),
            ),
            exposed_ports: Some(lines(&["80/tcp", "9000/tcp"])),
            ..Default::default()
        };
        strip_image_defaults(&mut body, &image);
        assert_eq!(body.env, Some(lines(&["MODE=fast"])));
        assert_eq!(body.cmd, None);
        assert_eq!(body.working_dir.as_deref(), Some("/app"));
        assert_eq!(body.labels.unwrap().len(), 1);
        assert_eq!(body.exposed_ports, Some(lines(&["9000/tcp"])));
    }

    #[test]
    #[ignore = "needs PORTREEVE_TEST_ENGINE"]
    fn runs_edits_and_replaces_a_container() {
        let docker = engine::test_engine();
        engine::RT.block_on(async {
            let force = || Some(RemoveContainerOptionsBuilder::new().force(true).build());
            for name in ["pt-spec", "pt-spec-blocker"] {
                let _ = docker.remove_container(name, force()).await;
            }
            let spec = Spec {
                image: "alpine:3.20".into(),
                name: "pt-spec".into(),
                command: "sleep 600".into(),
                env: lines(&["A=1"]),
                ports: lines(&["18080:80"]),
                volumes: lines(&["pt-spec-data:/data", "/anon"]),
                restart: "no".into(),
                ..Default::default()
            };
            let id = run(docker.clone(), spec.clone(), true, None).await.unwrap();
            let anon = |id: String| {
                let docker = docker.clone();
                async move {
                    let c = docker.inspect_container(&id, None).await.unwrap();
                    c.mounts
                        .unwrap()
                        .into_iter()
                        .find(|m| m.destination.as_deref() == Some("/anon"))
                        .and_then(|m| m.name)
                        .unwrap()
                }
            };
            let volume = anon(id.clone()).await;

            // What comes back is what went in, without the image's own settings.
            let loaded = load(docker.clone(), id.clone()).await.unwrap();
            assert_eq!(loaded.env, spec.env);
            assert_eq!(loaded.command, "sleep 600");
            assert_eq!(loaded.ports, spec.ports);
            assert!(loaded.volumes.contains(&"pt-spec-data:/data".to_string()));
            assert!(loaded.volumes.contains(&format!("{volume}:/anon")));

            // An edit replaces the container and keeps its data and its state.
            let mut edited = loaded.clone();
            edited.env.push("B=2".into());
            edited.ports = lines(&["18081:80"]);
            let new = recreate(docker.clone(), id.clone(), Some(edited), false, 1, None)
                .await
                .unwrap();
            assert_ne!(new, id);
            assert!(docker.inspect_container(&id, None).await.is_err());
            let c = docker.inspect_container("pt-spec", None).await.unwrap();
            assert_eq!(c.id.as_deref(), Some(new.as_str()));
            assert_eq!(c.state.unwrap().running, Some(true));
            let env = c.config.unwrap().env.unwrap();
            assert!(env.contains(&"B=2".to_string()));
            assert_eq!(env.iter().filter(|e| e.starts_with("PATH=")).count(), 1);
            assert_eq!(anon(new.clone()).await, volume);

            // A copy that cannot start gives way to the original again.
            let blocker = Spec {
                image: "alpine:3.20".into(),
                name: "pt-spec-blocker".into(),
                command: "sleep 600".into(),
                ports: lines(&["18082:80"]),
                ..Default::default()
            };
            run(docker.clone(), blocker, true, None).await.unwrap();
            let mut clash = load(docker.clone(), new.clone()).await.unwrap();
            clash.ports = lines(&["18082:80"]);
            let failed = recreate(docker.clone(), new.clone(), Some(clash), false, 1, None).await;
            assert!(failed.is_err());
            let c = docker.inspect_container("pt-spec", None).await.unwrap();
            assert_eq!(c.id.as_deref(), Some(new.as_str()));
            assert_eq!(c.state.unwrap().running, Some(true));

            for name in ["pt-spec", "pt-spec-blocker"] {
                let _ = docker.remove_container(name, force()).await;
            }
            let _ = docker
                .remove_volume(
                    "pt-spec-data",
                    None::<bollard::query_parameters::RemoveVolumeOptions>,
                )
                .await;
        });
    }
}
