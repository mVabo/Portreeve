---
layout: home
pageClass: home-page
title: Portreeve
titleTemplate: A fast, native container manager

hero:
  name: Portreeve
  tagline: A fast, native container manager for Docker Engine, Moby and Colima
  image:
    src: /logo.png
    alt: Portreeve logo
  actions:
    - theme: brand
      text: Install
      link: /docs/install
    - theme: alt
      text: GitHub
      link: https://github.com/mVabo/Portreeve
---

<p class="origin"><em>A portreeve was the official who ran a medieval English port town, keeping watch over everything that came and went. This one does the same for your containers.</em></p>

## Install

macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.ps1 | iex
```

Run the same command again to update. You can also download the files from the
[Releases](https://github.com/mVabo/Portreeve/releases/latest) page; the
[install guide](/docs/install) says what to expect on each system.

Developed and tested on macOS. Linux and Windows support is written but has not been tried on
a real machine yet; reports are welcome.

## What it is

Portreeve is a desktop app for the containers on your own machine: an alternative to the
Docker Desktop window that works with the engine you choose. It talks to Colima, Docker
Engine, Moby (Rancher Desktop) and remote engines over the Docker Engine API, can run several
of them side by side, and sets Colima up for you if you have no engine yet.

It is written in Rust with [GPUI](https://www.gpui.rs), so it opens instantly and stays light.
There is nothing to host: no server, no container holding the Docker socket, no login and no
open port.

<Screenshot name="dashboard" alt="The Portreeve dashboard" />

The pictures on this page follow the site's light or dark theme, and all show a
[demo engine](/docs/demo-engine) with made-up projects.

## Where it fits

**On your laptop or workstation.** Portreeve replaces the window, not the engine. Keep Colima,
Docker Engine or Rancher Desktop underneath, and get a dashboard, a terminal in each
container, Compose, notifications and a menu bar icon on top. Everything on one running engine
can be [copied into another](/docs/engines), so trying a different engine does not mean
starting over.

**Not on a server.** Web interfaces such as Portainer and Arcane are built for that: you host
them next to your containers and open them in a browser from any device, with accounts and
many hosts at once. Portreeve does none of that. It reaches a remote engine over `ssh://` or
`tcp://` from your desktop, for one person at a time.

## Topology

A canvas of how everything is wired: volumes → containers → networks → published ports. It
fits itself to the window, and you can pan, zoom and drag nodes or whole Compose projects
around. Layers can be hidden, live connections can pulse, and the layout is ordered to keep
lines from crossing.

<Screenshot name="topology" alt="Topology: volumes, containers, networks and ports" />

Click anything to trace its path and fade out the rest:

<Screenshot name="topology-trace" alt="Topology with one container traced" />

## Activity

CPU and memory per container over the last 15 minutes, with the lowest, average and highest
use. Each spike is listed with what coincided with it: a health check, network traffic, a
restart, or the busiest process at that moment.

<Screenshot name="activity" alt="Activity: usage history and what caused each spike" />

## Containers

Search, state filters and Compose project grouping. Starting a project follows `depends_on`,
including waiting for health checks; stopping goes in reverse.

<Screenshot name="containers" alt="Containers grouped by Compose project" />

Each container has its ports, mounts, networks, environment and live stats, the raw inspect
JSON, and streaming logs with filter and follow.

<div class="shots two">
  <Screenshot name="container" alt="Container detail" caption="Container detail" />
  <Screenshot name="logs" alt="Container logs" caption="Logs" />
</div>

There is more to do than watch: run a container from a form, edit one, open a shell in it,
browse its files, bring a Compose file up or down, read a project's logs side by side, and
update containers whose image has a newer version. Portreeve tells you when a container
fails, turns unhealthy or keeps restarting.
[What you can do with containers](/docs/containers)

## Images, volumes and networks

Pull, remove and clean up, with what is in use and what is not. There is also a Kubernetes
view for pods running on the engine, grouped by namespace.

<div class="shots three">
  <Screenshot name="images" alt="Images" caption="Images" />
  <Screenshot name="volumes" alt="Volumes" caption="Volumes" />
  <Screenshot name="networks" alt="Networks" caption="Networks" />
</div>

## Make it yours

Light, dark or follow the system; seven accent colours or any hex colour; compact rows; and an
optional translucent "liquid glass" look that lets your desktop through. Dashboard sections
can be reordered by dragging, or hidden.

<div class="shots two">
  <Screenshot name="dashboard" alt="Dashboard, solid" caption="Solid" />
  <Screenshot name="dashboard" glass alt="Dashboard with liquid glass" caption="Liquid glass" />
  <Screenshot name="topology" alt="Topology, solid" caption="Solid" />
  <Screenshot name="topology" glass alt="Topology with liquid glass" caption="Liquid glass" />
</div>

## Several engines side by side

Portreeve looks for each engine's socket in its usual places. Colima is the default; if it is
not running, the next engine that is gets used. Switch engines from the card at the bottom of
the sidebar, or add more, including remote engines over `ssh://` or `tcp://`, in
Settings → Engines or the config file.

Everything on one running engine can be copied into another: existing items are kept, nothing
is removed from the source, and containers arrive stopped.

<Screenshot name="settings" alt="Settings: engines and appearance" />

[How engines are found and configured](/docs/engines)
