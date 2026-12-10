<div align="center">
  <img src="assets/logo.png" alt="Portreeve logo" width="128" />
  <h1>Portreeve</h1>
  <p>A fast, native container manager for Docker Engine, Moby and Colima.</p>
  <a href="https://github.com/mVabo/Portreeve/actions/workflows/ci.yml"><img src="https://github.com/mVabo/Portreeve/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache 2.0" /></a>
</div>

<br />

Written in Rust with [GPUI](https://www.gpui.rs). It talks to Docker Engine, Moby (Rancher
Desktop), Colima and remote engines over the Docker Engine API.

Developed and tested on macOS. Linux support is written but has not been tried on a real
machine yet; reports are welcome.

## Features

- **Dashboard** with counts, system CPU, memory and disk use, running containers and clean-up.
  Sections can be reordered or hidden.
- **Containers** with search, state filters and Compose project grouping. Starting a project
  follows `depends_on`, including waiting for health checks; stopping goes in reverse.
- **Container detail**: ports, mounts, networks, environment, live stats, streaming logs with
  filter and follow, and the raw inspect JSON.
- **Kubernetes** view for pods running on the engine, grouped by namespace.
- **Images, volumes and networks**: pull, remove, clean up.
- **Topology**: a pannable canvas showing volumes → containers → networks → published ports,
  with draggable nodes, click-to-trace, layers you can hide, and an optional pulse on live
  connections.
- **Activity**: CPU and memory over the last 15 minutes per container, with lowest, average and
  highest use, and what coincided with each spike (health checks, traffic, startup, busiest
  process).
- **Several engines** side by side, with automatic fallback, a one-click Colima setup, remote
  engines over SSH or TLS, and importing images, volumes, networks and containers from one
  engine into another.
- Light, dark and system themes, accent colours, and a translucent "liquid glass" look.

## Build and run

Needs Rust 1.100 or newer (`rustup update stable`).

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

`~/.config/portreeve/config.toml`, or the file named by `$PORTREEVE_CONFIG`. The Settings page
edits it; the file itself holds a few extra options, such as the mono font and log buffer size.

## Shortcuts

Cmd on macOS, Ctrl on Linux.

| Keys | Action |
| --- | --- |
| 1–5 | Dashboard, Containers, Images, Volumes, Networks |
| 6, 7, 8 | Kubernetes, Topology, Activity |
| , | Settings |
| R | Refresh |
| F | Search |
| [ | Back |

## Trying it without your own containers

    ./scripts/demo-engine.sh up      # a throwaway engine with example projects
    ./scripts/demo-engine.sh down    # remove it again

`up` prints the few config lines that point Portreeve at it. The demo engine's API listens on
127.0.0.1:23750 without authentication while it is up.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security problems should be reported privately, as
described in [SECURITY.md](SECURITY.md).

## Licence

[Apache License 2.0](LICENSE).
