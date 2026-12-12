<div align="center">
  <img src="assets/logo.png" alt="Portreeve logo" width="128" />
  <h1>Portreeve</h1>
  <p>A fast, native container manager for Docker Engine, Moby and Colima.</p>
  <p><em>A portreeve was the official who ran a medieval English port town, keeping watch over everything that came and went. This one does the same for your containers.</em></p>
  <a href="https://github.com/mVabo/Portreeve/actions/workflows/ci.yml"><img src="https://github.com/mVabo/Portreeve/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache 2.0" /></a>
</div>

<br />

```sh
curl -fsSL https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.ps1 | iex
```

<div align="center">
  macOS and Linux · Windows (PowerShell) · or download from <a href="https://github.com/mVabo/Portreeve/releases/latest">Releases</a>
</div>

<br />

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark/dashboard.jpg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/light/dashboard.jpg" />
  <img src="docs/screenshots/light/dashboard.jpg" alt="The Portreeve dashboard" />
</picture>
</div>

Portreeve is a desktop app for the containers on your own machine: an alternative to the
Docker Desktop window that works with the engine you choose. It talks to Colima, Docker
Engine, Moby (Rancher Desktop) and remote engines over the Docker Engine API, can run several
of them side by side, and sets Colima up for you if you have no engine yet.

It is written in Rust with [GPUI](https://www.gpui.rs), so it opens instantly and stays light.
There is nothing to host: no server, no container holding the Docker socket, no login and no
open port.

Developed and tested on macOS. Linux and Windows support is written but has not been tried on
a real machine yet; reports are welcome.

The pictures here follow your GitHub theme, and all show a
[demo engine](#trying-it-without-your-own-containers) with made-up projects.

## Where it fits

**On your laptop or workstation.** Portreeve replaces the window, not the engine. Keep Colima,
Docker Engine or Rancher Desktop underneath, and get a dashboard, a terminal in each
container, Compose, notifications and a menu bar icon on top. Everything on one running engine
can be copied into another, so trying a different engine does not mean starting over.

**Not on a server.** Web interfaces such as Portainer and Arcane are built for that: you host
them next to your containers and open them in a browser from any device, with accounts and
many hosts at once. Portreeve does none of that. It reaches a remote engine over `ssh://` or
`tcp://` from your desktop, for one person at a time.

## Topology

A canvas of how everything is wired: volumes → containers → networks → published ports. It
fits itself to the window, and you can pan, zoom and drag nodes or whole Compose projects
around. Layers can be hidden, live connections can pulse, and the layout is ordered to keep
lines from crossing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark/topology.jpg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/light/topology.jpg" />
  <img src="docs/screenshots/light/topology.jpg" alt="Topology: volumes, containers, networks and ports" />
</picture>

Click anything to trace its path and fade out the rest:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark/topology-trace.jpg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/light/topology-trace.jpg" />
  <img src="docs/screenshots/light/topology-trace.jpg" alt="Topology with one container traced" />
</picture>

## Activity

CPU and memory per container over the last 15 minutes, with the lowest, average and highest
use. Each spike is listed with what coincided with it: a health check, network traffic, a
restart, or the busiest process at that moment.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark/activity.jpg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/light/activity.jpg" />
  <img src="docs/screenshots/light/activity.jpg" alt="Activity: usage history and what caused each spike" />
</picture>

## Containers

Search, state filters and Compose project grouping. Starting a project follows `depends_on`,
including waiting for health checks; stopping goes in reverse.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark/containers.jpg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/light/containers.jpg" />
  <img src="docs/screenshots/light/containers.jpg" alt="Containers grouped by Compose project" />
</picture>

Each container has its ports, mounts, networks, environment and live stats, the raw inspect
JSON, and streaming logs with filter and follow.

| | |
| --- | --- |
| ![Container detail](docs/screenshots/light/container.jpg) | ![Container logs](docs/screenshots/dark/logs.jpg) |

There is more to do with a container than watch it:

- **Run** one from an image with a form for the name, ports, environment, volumes and restart
  policy, and more options behind a button: command, entrypoint, user, network, limits, labels.
  The form shows the `docker run` command it amounts to.
- **Edit** a container's settings. Saving replaces it with a new one of the same name; the old
  one is put back if the new one will not start.
- **Shell**: a terminal inside the container, in a tab next to its logs.
- **Files**: look around inside a running container, copy files and folders in and out.
- **Update**: images with a newer version in their registry are marked, and a container can be
  recreated from the newer image in one click.

For Compose projects, **Compose** on the Containers page brings a `compose.yaml` up, pulls
newer images and recreates, or takes the project down, using `docker compose` against the
engine you are connected to. A project's logs can be read side by side, one colour per
service, and saved to a file.

Portreeve tells you when a container exits with an error, runs out of memory, turns unhealthy
or keeps restarting, also as system notifications while it is in the background. On macOS and
Windows an icon in the menu bar or tray shows how many containers are running and starts and
stops projects; Portreeve can stay running behind it when the window is closed.

## Images, volumes and networks

Pull, remove and clean up, with what is in use and what is not. A volume can be backed up to a
`.tar` file and restored from one. There is also a Kubernetes
view for pods running on the engine, grouped by namespace.

| | | |
| --- | --- | --- |
| ![Images](docs/screenshots/light/images.jpg) | ![Volumes](docs/screenshots/dark/volumes.jpg) | ![Networks](docs/screenshots/light/networks.jpg) |

## Make it yours

Light, dark or follow the system; seven accent colours or any hex colour; compact rows; and an
optional translucent "liquid glass" look that lets your desktop through. Dashboard sections
can be reordered by dragging, or hidden.

| | Solid | Liquid glass |
| --- | --- | --- |
| **Light** | ![Light](docs/screenshots/light/dashboard.jpg) | ![Light glass](docs/screenshots/light-glass/dashboard.jpg) |
| **Dark** | ![Dark](docs/screenshots/dark/dashboard.jpg) | ![Dark glass](docs/screenshots/dark-glass/dashboard.jpg) |
| **Light** | ![Light topology](docs/screenshots/light/topology.jpg) | ![Light glass topology](docs/screenshots/light-glass/topology.jpg) |
| **Dark** | ![Dark topology](docs/screenshots/dark/topology.jpg) | ![Dark glass topology](docs/screenshots/dark-glass/topology.jpg) |

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark/settings.jpg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/light/settings.jpg" />
  <img src="docs/screenshots/light/settings.jpg" alt="Settings: engines and appearance" />
</picture>


## Install

The command at the top installs the latest release: `Portreeve.app` into `/Applications` on
macOS (Apple silicon and Intel), or `~/.local/bin/portreeve` with a menu entry on Linux
(x86_64 and aarch64). Run it again to update. On Linux it needs a desktop with Vulkan, and
the installer lists any system library that is missing (usually `libxkbcommon-x11`).

On Windows (x86_64), the PowerShell command puts `portreeve.exe` in
`%LOCALAPPDATA%\Programs\Portreeve` and adds it to the Start menu.

You can also take the files from the
[Releases](https://github.com/mVabo/Portreeve/releases/latest) page. The macOS app is not
notarised by Apple, so a copy downloaded in a browser has to be allowed once: right-click the
app and choose Open, or run `xattr -dr com.apple.quarantine /Applications/Portreeve.app`. The
install command does not need this. The Windows program is not signed either, so a copy
downloaded in a browser shows a SmartScreen warning: choose More info, then Run anyway.

## Build from source

Needs Rust 1.100 or newer (`rustup update stable`). On Debian or Ubuntu, `./scripts/linux-deps.sh`
installs the system libraries. On Windows it needs the Visual Studio Build Tools with the
Windows SDK.

    cargo run --release              # the app
    cargo run --release -- --probe   # print what each engine reports, no window
    ./scripts/bundle.sh --install    # macOS: build Portreeve.app and copy it to /Applications

The app bundle is signed ad hoc, so a copy built on another Mac may need to be allowed in
System Settings → Privacy & Security on first launch.

## Engines

Portreeve looks for each engine's socket in its usual places. Colima is the default; if it is
not running, the next engine that is gets used. Switch engines from the card at
the bottom of the sidebar, or add more in Settings → Engines or the config file:

    [[engine]]
    name = "Docker Engine"
    kind = "docker"            # or "moby" / "colima" / "remote"
    # host = "unix:///var/run/docker.sock"   # omit to auto-discover

    [[engine]]
    name = "build01"
    kind = "remote"
    host = "ssh://deploy@build01"      # or tcp://build01:2376
    # cert_path = "~/.docker/build01"  # ca.pem, cert.pem, key.pem for TLS

Remote engines are never used as an automatic fallback.

**Windows.** Docker Desktop and Rancher Desktop both serve the named pipe
`npipe:////./pipe/docker_engine`, which the "Docker Engine" profile finds on its own. Colima
does not run on Windows, and remote engines can be reached over `tcp://` but not yet `ssh://`.

**Colima.** If it is not installed, Settings → Engines offers to set it up. On macOS, and on
Linux with Homebrew, that runs `brew install colima` (plus the `docker` CLI if missing). On
Linux without Homebrew it downloads the Colima and Lima release binaries into `~/.local`; QEMU
has to be installed from your distribution first. It then runs `colima start --activate=false`,
which leaves your current `docker` CLI context untouched.

**Importing.** Settings → Engines → "Import from another engine" copies everything from another
running engine into the connected one. Existing items are kept, nothing is removed from the
source, and containers arrive stopped. The same is available without a window:

    portreeve --import Moby Colima

## Configuration

`~/.config/portreeve/config.toml` (`%APPDATA%\portreeve\config.toml` on Windows), or the file
named by `$PORTREEVE_CONFIG`. The Settings page
edits it; the file itself holds a few extra options, such as the mono font and log buffer size.

## Shortcuts

Cmd on macOS, Ctrl on Linux and Windows.

| Keys | Action |
| --- | --- |
| 1–5 | Dashboard, Containers, Images, Volumes, Networks |
| 6, 7, 8 | Kubernetes, Topology, Activity |
| , | Settings |
| R | Refresh |
| F | Search |
| K | Command palette: pages, containers, projects and engines by name |
| [ | Back |

## Trying it without your own containers

    ./scripts/demo-engine.sh up      # a throwaway engine with example projects
    ./scripts/demo-engine.sh down    # remove it again

`up` prints the few config lines that point Portreeve at it. The demo engine's API listens on
127.0.0.1:23750 without authentication while it is up.

The pictures in this file are taken from it with `./scripts/screenshots.sh` (macOS).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security problems should be reported privately, as
described in [SECURITY.md](SECURITY.md).

## Licence

[Apache License 2.0](LICENSE).
