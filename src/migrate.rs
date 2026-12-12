//! Copying everything from one engine into another: images, networks, volumes
//! (with their data) and containers. Only ever adds to the target — anything
//! whose name already exists there is left alone — and never changes the source
//! beyond short-lived helper containers used to read volume data.

use anyhow::{Context as _, Result, anyhow};
use bollard::Docker;
use bollard::models::{ContainerCreateBody, HostConfig, NetworkCreateRequest, VolumeCreateRequest};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, DownloadFromContainerOptionsBuilder, ImportImageOptionsBuilder,
    ListContainersOptionsBuilder, ListImagesOptionsBuilder, ListNetworksOptions,
    ListVolumesOptions, RemoveContainerOptionsBuilder, UploadToContainerOptionsBuilder,
};
use futures_util::{StreamExt, TryStreamExt};
use std::collections::HashSet;

pub(crate) const HELPER_DIR: &str = "/portreeve-volume";

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub images: usize,
    pub networks: usize,
    pub volumes: usize,
    pub containers: usize,
    pub skipped: usize,
    pub failed: usize,
}

impl Summary {
    pub fn describe(&self) -> String {
        let mut text = format!(
            "Imported {} images, {} volumes, {} networks and {} containers",
            self.images, self.volumes, self.networks, self.containers
        );
        if self.skipped > 0 {
            text.push_str(&format!("; {} already existed", self.skipped));
        }
        if self.failed > 0 {
            text.push_str(&format!("; {} failed", self.failed));
        }
        text
    }
}

struct Run {
    src: Docker,
    dst: Docker,
    out: async_channel::Sender<String>,
    /// Only items whose name contains this are copied.
    only: Option<String>,
    sum: Summary,
}

impl Run {
    async fn say(&self, line: impl Into<String>) {
        let _ = self.out.send(line.into()).await;
    }

    fn wanted(&self, name: &str) -> bool {
        self.only.as_ref().is_none_or(|o| name.contains(o.as_str()))
    }

    async fn fail(&mut self, what: &str, err: anyhow::Error) {
        self.sum.failed += 1;
        self.say(format!("  ! {what}: {err:#}")).await;
    }
}

async fn tagged_images(docker: &Docker) -> Result<Vec<(String, i64)>> {
    let images = docker
        .list_images(Some(ListImagesOptionsBuilder::new().all(false).build()))
        .await?;
    let mut out = Vec::new();
    for image in images {
        for tag in image.repo_tags {
            if tag != "<none>:<none>" {
                out.push((tag, image.size));
            }
        }
    }
    out.sort();
    Ok(out)
}

async fn images(run: &mut Run) -> Result<()> {
    let have: HashSet<String> = tagged_images(&run.dst)
        .await?
        .into_iter()
        .map(|i| i.0)
        .collect();
    let all = tagged_images(&run.src).await?;
    let todo: Vec<&(String, i64)> = all.iter().filter(|(tag, _)| run.wanted(tag)).collect();
    for (n, (tag, size)) in todo.iter().enumerate() {
        if have.contains(tag) {
            run.sum.skipped += 1;
            continue;
        }
        run.say(format!(
            "Image {}/{}: {tag} ({})",
            n + 1,
            todo.len(),
            crate::util::bytes(*size)
        ))
        .await;
        let export = run
            .src
            .export_image(tag, None::<bollard::query_parameters::ExportImageOptions>);
        let mut import = run.dst.import_image_stream(
            ImportImageOptionsBuilder::new().quiet(true).build(),
            export,
            None,
        );
        let mut result = Ok(());
        while let Some(item) = import.next().await {
            match item {
                Ok(info) => {
                    if let Some(err) = info.error_detail.and_then(|e| e.message) {
                        result = Err(anyhow!(err));
                    }
                }
                Err(err) => result = Err(err.into()),
            }
        }
        match result {
            Ok(()) => run.sum.images += 1,
            Err(err) => run.fail(tag, err).await,
        }
    }
    Ok(())
}

async fn networks(run: &mut Run) -> Result<()> {
    let have: HashSet<String> = run
        .dst
        .list_networks(None::<ListNetworksOptions>)
        .await?
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    for net in run.src.list_networks(None::<ListNetworksOptions>).await? {
        let Some(name) = net.name.clone() else {
            continue;
        };
        if matches!(name.as_str(), "bridge" | "host" | "none") || !run.wanted(&name) {
            continue;
        }
        if have.contains(&name) {
            run.sum.skipped += 1;
            continue;
        }
        run.say(format!("Network: {name}")).await;
        let request = |ipam| NetworkCreateRequest {
            name: name.clone(),
            driver: net.driver.clone(),
            internal: net.internal,
            attachable: net.attachable,
            enable_ipv6: net.enable_ipv6,
            options: net.options.clone(),
            labels: net.labels.clone(),
            ipam,
            ..Default::default()
        };
        // Keep the subnet so fixed addresses still work; if the target cannot
        // use it, let the target choose one.
        let mut result = run.dst.create_network(request(net.ipam.clone())).await;
        if result.is_err() {
            result = run.dst.create_network(request(None)).await;
        }
        match result {
            Ok(_) => run.sum.networks += 1,
            Err(err) => run.fail(&name, err.into()).await,
        }
    }
    Ok(())
}

/// An image both engines have, to make the helper containers from. They are
/// never started, so any image will do; the smallest keeps it quick.
async fn helper_image(run: &Run) -> Result<Option<String>> {
    let theirs: HashSet<String> = tagged_images(&run.dst)
        .await?
        .into_iter()
        .map(|i| i.0)
        .collect();
    let mut shared: Vec<(String, i64)> = tagged_images(&run.src)
        .await?
        .into_iter()
        .filter(|(tag, _)| theirs.contains(tag))
        .collect();
    shared.sort_by_key(|(_, size)| *size);
    Ok(shared.into_iter().next().map(|i| i.0))
}

pub(crate) async fn helper(
    docker: &Docker,
    image: &str,
    volume: &str,
    read_only: bool,
) -> Result<String> {
    let bind = format!(
        "{volume}:{HELPER_DIR}{}",
        if read_only { ":ro" } else { "" }
    );
    let created = docker
        .create_container(
            None,
            ContainerCreateBody {
                image: Some(image.to_string()),
                labels: Some([("portreeve.helper".to_string(), "volume-copy".to_string())].into()),
                network_disabled: Some(true),
                host_config: Some(HostConfig {
                    binds: Some(vec![bind]),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await?;
    Ok(created.id)
}

pub(crate) async fn drop_helper(docker: &Docker, id: &str) {
    let _ = docker
        .remove_container(
            id,
            Some(RemoveContainerOptionsBuilder::new().force(true).build()),
        )
        .await;
}

async fn copy_volume_data(run: &Run, image: &str, volume: &str) -> Result<()> {
    let from = helper(&run.src, image, volume, true)
        .await
        .context("reading the volume")?;
    let to = match helper(&run.dst, image, volume, false).await {
        Ok(id) => id,
        Err(err) => {
            drop_helper(&run.src, &from).await;
            return Err(err).context("writing the volume");
        }
    };
    // `<dir>/.` is the directory's contents, as a tar stream, piped straight across.
    let archive = run
        .src
        .download_from_container(
            &from,
            Some(
                DownloadFromContainerOptionsBuilder::new()
                    .path(&format!("{HELPER_DIR}/."))
                    .build(),
            ),
        )
        .map_err(std::io::Error::other);
    let result = run
        .dst
        .upload_to_container(
            &to,
            Some(
                UploadToContainerOptionsBuilder::new()
                    .path(HELPER_DIR)
                    .build(),
            ),
            bollard::body_try_stream(archive),
        )
        .await;
    drop_helper(&run.src, &from).await;
    drop_helper(&run.dst, &to).await;
    Ok(result?)
}

async fn volumes(run: &mut Run) -> Result<()> {
    let have: HashSet<String> = run
        .dst
        .list_volumes(None::<ListVolumesOptions>)
        .await?
        .volumes
        .unwrap_or_default()
        .into_iter()
        .map(|v| v.name)
        .collect();
    let all = run
        .src
        .list_volumes(None::<ListVolumesOptions>)
        .await?
        .volumes
        .unwrap_or_default();
    let todo: Vec<_> = all.into_iter().filter(|v| run.wanted(&v.name)).collect();
    if todo.iter().all(|v| have.contains(&v.name)) {
        run.sum.skipped += todo.len();
        return Ok(());
    }
    let image = helper_image(run).await?;
    if image.is_none() {
        run.say("  ! No image exists on both engines, so volumes are created without their data.")
            .await;
    }
    for (n, volume) in todo.iter().enumerate() {
        let name = &volume.name;
        if have.contains(name) {
            run.sum.skipped += 1;
            continue;
        }
        run.say(format!("Volume {}/{}: {name}", n + 1, todo.len()))
            .await;
        let created = run
            .dst
            .create_volume(VolumeCreateRequest {
                name: Some(name.clone()),
                driver: Some(volume.driver.clone()),
                driver_opts: Some(volume.options.clone()),
                labels: Some(volume.labels.clone()),
                ..Default::default()
            })
            .await;
        if let Err(err) = created {
            run.fail(name, err.into()).await;
            continue;
        }
        match &image {
            None => run.sum.volumes += 1,
            Some(image) => match copy_volume_data(run, image, name).await {
                Ok(()) => run.sum.volumes += 1,
                Err(err) => {
                    run.fail(
                        &format!("{name} (created, but its data was not copied)"),
                        err,
                    )
                    .await
                }
            },
        }
    }
    Ok(())
}

/// Turns what `inspect` reports into the request that creates the same container.
pub(crate) fn recreate_body(inspect: &serde_json::Value) -> Result<ContainerCreateBody> {
    let mut body = inspect
        .get("Config")
        .cloned()
        .filter(|c| c.is_object())
        .ok_or_else(|| anyhow!("no configuration reported"))?;
    if let Some(host) = inspect.get("HostConfig") {
        body["HostConfig"] = host.clone();
    }
    let mut endpoints = serde_json::Map::new();
    if let Some(nets) = inspect
        .pointer("/NetworkSettings/Networks")
        .and_then(|n| n.as_object())
    {
        let short_id: String = inspect["Id"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(12)
            .collect();
        for (name, endpoint) in nets {
            let mut settings = serde_json::Map::new();
            // The engine adds the container's own ID as an alias; it would be wrong on the copy.
            if let Some(aliases) = endpoint.get("Aliases").and_then(|a| a.as_array()) {
                let kept: Vec<_> = aliases
                    .iter()
                    .filter(|a| a.as_str().is_some_and(|a| a != short_id))
                    .cloned()
                    .collect();
                if !kept.is_empty() {
                    settings.insert("Aliases".into(), kept.into());
                }
            }
            if let Some(ipam) = endpoint.get("IPAMConfig").filter(|i| !i.is_null()) {
                settings.insert("IPAMConfig".into(), ipam.clone());
            }
            endpoints.insert(name.clone(), settings.into());
        }
    }
    if !endpoints.is_empty() {
        body["NetworkingConfig"] = serde_json::json!({ "EndpointsConfig": endpoints });
    }
    Ok(serde_json::from_value(body)?)
}

async fn containers(run: &mut Run) -> Result<()> {
    let list = |docker: &Docker| {
        let docker = docker.clone();
        async move {
            docker
                .list_containers(Some(ListContainersOptionsBuilder::new().all(true).build()))
                .await
        }
    };
    let have: HashSet<String> = list(&run.dst)
        .await?
        .into_iter()
        .flat_map(|c| c.names.unwrap_or_default())
        .collect();
    for c in list(&run.src).await? {
        let labels = c.labels.unwrap_or_default();
        // Kubernetes recreates its own containers; helpers are ours.
        if labels.contains_key("io.kubernetes.pod.name") || labels.contains_key("portreeve.helper")
        {
            continue;
        }
        let Some(full_name) = c.names.unwrap_or_default().into_iter().next() else {
            continue;
        };
        let name = full_name.trim_start_matches('/').to_string();
        if !run.wanted(&name) {
            continue;
        }
        if have.contains(&full_name) {
            run.sum.skipped += 1;
            continue;
        }
        run.say(format!("Container: {name}")).await;
        let id = c.id.unwrap_or_default();
        let result = async {
            let inspect = serde_json::to_value(run.src.inspect_container(&id, None).await?)?;
            let body = recreate_body(&inspect)?;
            run.dst
                .create_container(
                    Some(CreateContainerOptionsBuilder::new().name(&name).build()),
                    body,
                )
                .await?;
            anyhow::Ok(())
        }
        .await;
        match result {
            Ok(()) => run.sum.containers += 1,
            Err(err) => run.fail(&name, err).await,
        }
    }
    Ok(())
}

/// Copies images, networks, volumes and containers from `src` into `dst`.
/// Containers are created stopped, so nothing competes for ports with the source.
pub async fn import_all(
    src: Docker,
    dst: Docker,
    only: Option<String>,
    out: async_channel::Sender<String>,
) -> Result<Summary> {
    let mut run = Run {
        src,
        dst,
        out,
        only,
        sum: Summary::default(),
    };
    images(&mut run).await.context("images")?;
    networks(&mut run).await.context("networks")?;
    volumes(&mut run).await.context("volumes")?;
    containers(&mut run).await.context("containers")?;
    run.say(run.sum.describe()).await;
    Ok(run.sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilds_a_create_request_from_inspect_output() {
        let inspect = serde_json::json!({
            "Id": "0123456789abcdef",
            "Config": { "Image": "postgres:16", "Env": ["A=1"], "Labels": { "x": "y" } },
            "HostConfig": {
                "Binds": ["data:/var/lib/postgresql/data"],
                "RestartPolicy": { "Name": "unless-stopped" }
            },
            "NetworkSettings": { "Networks": { "app_default": {
                "Aliases": ["db", "0123456789ab"], "IPAMConfig": null
            } } }
        });
        let body = recreate_body(&inspect).unwrap();
        assert_eq!(body.image.as_deref(), Some("postgres:16"));
        assert_eq!(body.env, Some(vec!["A=1".to_string()]));
        let host = body.host_config.unwrap();
        assert_eq!(
            host.binds,
            Some(vec!["data:/var/lib/postgresql/data".to_string()])
        );
        let endpoints = body.networking_config.unwrap().endpoints_config.unwrap();
        assert_eq!(
            endpoints["app_default"].aliases,
            Some(vec!["db".to_string()])
        );
    }
}
