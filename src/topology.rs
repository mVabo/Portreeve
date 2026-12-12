//! Topology: published ports, containers and networks drawn as a graph, so
//! what is wired to what (and what is not) can be seen at a glance.

use crate::app::*;
use crate::engine::CState;
use crate::shell::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Instant;

const PAD: f32 = 24.;
const NODE_H: f32 = 46.;
const GAP: f32 = 10.;
const HEAD_H: f32 = 30.;
/// Padding (including the 1px border) inside a project frame, and its label height.
const FRAME_PAD: f32 = 9.;
const FRAME_LABEL: f32 = 22.;
/// Spacing of the canvas's background dots.
const GRID: f32 = 24.;

fn node_y(ix: usize) -> f32 {
    HEAD_H + ix as f32 * (NODE_H + GAP) + NODE_H / 2.
}

/// Seconds a pulse takes to travel along a connection.
/// Seconds a pulse takes to cross one gap between columns, and the rest
/// between one wave reaching the ports and the next leaving the volumes.
const PULSE_SECS: f32 = 1.5;
const PULSE_REST: f32 = 0.5;

/// One thing to place in the middle column: its group, name and networks.
struct Item {
    project: Option<String>,
    name: String,
    networks: Vec<String>,
}

/// Orders containers and networks so connected ones sit at similar heights and
/// the lines between them cross as little as possible. Each side is repeatedly
/// moved to the average position of what it connects to; containers of one
/// project always stay together. Returns the container order and a rank per
/// network name (lower is higher up).
fn arrange(items: &[Item]) -> (Vec<usize>, HashMap<String, f32>) {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| {
        (
            items[i]
                .project
                .clone()
                .unwrap_or_else(|| "\u{10ffff}".into()),
            items[i].name.to_lowercase(),
        )
    });
    let mut rank: HashMap<String, f32> = HashMap::new();
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
    for _ in 0..6 {
        // Networks move to the middle of their containers.
        let mut seats: HashMap<&str, Vec<f32>> = HashMap::new();
        for (pos, &i) in order.iter().enumerate() {
            for net in &items[i].networks {
                seats.entry(net.as_str()).or_default().push(pos as f32);
            }
        }
        // Ties are broken by name so the result is stable; then ranks become 0, 1, 2…
        let mut nets: Vec<(&str, f32)> = seats.iter().map(|(n, v)| (*n, mean(v))).collect();
        nets.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0)));
        rank = nets
            .iter()
            .enumerate()
            .map(|(ix, (name, _))| (name.to_string(), ix as f32))
            .collect();
        // Containers move towards their networks, as whole projects.
        let scale = items.len().max(1) as f32 / rank.len().max(1) as f32;
        let mut own = vec![0f32; items.len()];
        for (pos, &i) in order.iter().enumerate() {
            let ranks: Vec<f32> = items[i]
                .networks
                .iter()
                .filter_map(|n| rank.get(n).map(|r| r * scale))
                .collect();
            own[i] = if ranks.is_empty() {
                pos as f32
            } else {
                mean(&ranks)
            };
        }
        let mut by_project: HashMap<&str, Vec<f32>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            if let Some(project) = &item.project {
                by_project.entry(project.as_str()).or_default().push(own[i]);
            }
        }
        let group = |i: usize| match &items[i].project {
            Some(project) => mean(&by_project[project.as_str()]),
            None => own[i],
        };
        let before = order.clone();
        order.sort_by(|&a, &b| {
            group(a)
                .total_cmp(&group(b))
                .then_with(|| items[a].project.cmp(&items[b].project))
                .then_with(|| own[a].total_cmp(&own[b]))
                .then_with(|| {
                    items[a]
                        .name
                        .to_lowercase()
                        .cmp(&items[b].name.to_lowercase())
                })
        });
        if order == before {
            break;
        }
    }
    (order, rank)
}

/// Vertical centres for a column whose nodes each want to sit at `wanted` (level
/// with what they connect to). Nodes are kept a full row apart: where several
/// want the same height they are spread evenly around it, moving each as little
/// as possible, and nothing goes above the column heading.
fn level(wanted: &[f32]) -> Vec<f32> {
    let step = NODE_H + GAP;
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by(|&a, &b| wanted[a].total_cmp(&wanted[b]).then(a.cmp(&b)));
    // With row k shifted up by k rows, "a row apart" becomes "not decreasing",
    // which pooling neighbours that are out of order solves exactly.
    let mut pools: Vec<(f32, usize)> = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        pools.push((wanted[i] - k as f32 * step, 1));
        while pools.len() > 1 {
            let (b, a) = (pools[pools.len() - 1], pools[pools.len() - 2]);
            if a.0 / a.1 as f32 <= b.0 / b.1 as f32 {
                break;
            }
            pools.pop();
            *pools.last_mut().unwrap() = (a.0 + b.0, a.1 + b.1);
        }
    }
    let mut out = vec![0f32; wanted.len()];
    let mut k = 0;
    for (sum, n) in pools {
        for _ in 0..n {
            out[order[k]] = sum / n as f32 + k as f32 * step;
            k += 1;
        }
    }
    let top = HEAD_H + NODE_H / 2.;
    if let Some(first) = order.first().map(|&i| out[i]).filter(|y| *y < top) {
        out.iter_mut().for_each(|y| *y += top - first);
    }
    out
}

/// How far a line runs sideways before turning. Never too little, so lines stay
/// smooth when a node has been dragged past the one it connects to.
fn bend(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((b.0 - a.0).abs() / 2.).max(40.)
}

/// A point on the curve from `a` to `b` that leaves and arrives horizontally.
fn curve_point(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    let bend = bend(a, b);
    let (c1, c2) = ((a.0 + bend, a.1), (b.0 - bend, b.1));
    let u = 1. - t;
    let mix = |p0: f32, p1: f32, p2: f32, p3: f32| {
        u * u * u * p0 + 3. * u * u * t * p1 + 3. * u * t * t * p2 + t * t * t * p3
    };
    (mix(a.0, c1.0, c2.0, b.0), mix(a.1, c1.1, c2.1, b.1))
}

#[derive(Clone)]
struct PortNode {
    key: String,
    host: u16,
    target: String,
    container: usize,
    conflict: bool,
}

/// A node on the canvas, by column and index within it.
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Port(usize),
    Network(usize),
    Container(usize),
    Volume(usize),
}

/// A line from the right edge of `from` to the left edge of `to`.
#[derive(Clone)]
struct Edge {
    from: Slot,
    to: Slot,
    a: String,
    b: String,
    /// For a port drawn into a network: the container it ends up at.
    via: Option<String>,
    live: bool,
}

impl Portreeve {
    /// Shows or hides one of the topology's layers: ports, volumes or networks.
    fn toggle_layer(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_cfg(
            |c| {
                let hidden = &mut c.topology.hidden;
                match hidden.iter().position(|h| h == key) {
                    Some(at) => {
                        hidden.remove(at);
                    }
                    None => hidden.push(key.to_string()),
                }
            },
            window,
            cx,
        )
    }

    pub fn topology_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.pal;
        let snap = self.snap.clone();
        let q = self.query(cx);
        // Nodes take what the window allows, so long names are not cut short.
        let side_w = (self.main_w * 0.17).clamp(150., 240.);
        let mid_w = (self.main_w * 0.26).clamp(220., 360.);

        // Containers, in the order they are stacked in the middle column.
        let mut containers: Vec<usize> = snap
            .containers
            .iter()
            .enumerate()
            .filter(|(_, c)| c.k8s.is_none())
            .filter(|(_, c)| match self.c_filter {
                CFilter::All => true,
                CFilter::Running => c.state.is_active(),
                CFilter::Stopped => !c.state.is_active(),
            })
            .filter(|(_, c)| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.image.to_lowercase().contains(&q)
                    || c.networks.iter().any(|n| n.to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect();
        // Stack them so that lines to the networks cross as little as possible.
        let items: Vec<Item> = containers
            .iter()
            .map(|&i| {
                let c = &snap.containers[i];
                Item {
                    project: c.project.clone(),
                    name: c.name.clone(),
                    networks: c.networks.clone(),
                }
            })
            .collect();
        let (order, net_rank) = arrange(&items);
        containers = order.into_iter().map(|i| containers[i]).collect();

        // Published ports, one node per container and host port.
        let mut owners: BTreeMap<u16, HashSet<&str>> = BTreeMap::new();
        for c in snap.plain() {
            for pm in &c.ports {
                if let Some(h) = pm.host {
                    owners.entry(h).or_default().insert(c.id.as_str());
                }
            }
        }
        let mut ports: Vec<PortNode> = Vec::new();
        for (pos, &i) in containers.iter().enumerate() {
            let c = &snap.containers[i];
            let mut seen = HashSet::new();
            for pm in &c.ports {
                let Some(host) = pm.host else { continue };
                if !seen.insert(host) {
                    continue;
                }
                ports.push(PortNode {
                    key: format!("port:{}:{host}", c.id),
                    host,
                    target: format!("{}/{}", pm.container, pm.proto),
                    container: pos,
                    conflict: owners.get(&host).is_some_and(|o| o.len() > 1),
                });
            }
        }

        let hidden: HashSet<&str> = self
            .cfg
            .topology
            .hidden
            .iter()
            .map(String::as_str)
            .collect();
        let (show_ports, show_volumes, show_networks) = (
            !hidden.contains("ports"),
            !hidden.contains("volumes"),
            !hidden.contains("networks"),
        );
        if !show_ports {
            ports.clear();
        }

        // Named volumes mounted by the shown containers, each level with its containers.
        let mut volumes: Vec<(String, f32)> = Vec::new();
        if show_volumes {
            let mut seats: BTreeMap<&str, Vec<f32>> = BTreeMap::new();
            for (pos, &i) in containers.iter().enumerate() {
                for v in &snap.containers[i].volumes {
                    seats.entry(v.as_str()).or_default().push(pos as f32);
                }
            }
            volumes = seats
                .into_iter()
                .map(|(name, at)| (name.to_string(), at.iter().sum::<f32>() / at.len() as f32))
                .collect();
            volumes.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        }

        // Networks that the shown containers use, plus unused user-defined ones.
        let mut networks: Vec<(String, usize, bool)> = Vec::new(); // name, members shown, builtin
        for n in &snap.networks {
            let members = containers
                .iter()
                .filter(|&&i| snap.containers[i].networks.contains(&n.name))
                .count();
            if members > 0 || (!n.builtin && q.is_empty() && n.in_use == 0) {
                networks.push((n.name.clone(), members, n.builtin));
            }
        }
        // Used networks in the order that matches the containers; unused ones last.
        let rank = |name: &String| net_rank.get(name).copied().unwrap_or(f32::MAX);
        networks.sort_by(|a, b| {
            (a.1 == 0)
                .cmp(&(b.1 == 0))
                .then(rank(&a.0).total_cmp(&rank(&b.0)))
                .then(a.0.cmp(&b.0))
        });

        if !show_networks {
            networks.clear();
        }

        // A published port reaches its container through one network: Docker uses
        // the first by name of the networks the container is attached to.
        let gateway = |pos: usize| {
            snap.containers[containers[pos]]
                .networks
                .iter()
                .filter(|n| !matches!(n.as_str(), "none" | "host"))
                .min()
                .and_then(|net| networks.iter().position(|n| &n.0 == net))
        };
        // Ports line up with the networks they enter, then with their containers.
        ports.sort_by_key(|port| {
            (
                gateway(port.container).unwrap_or(usize::MAX),
                port.container,
                port.host,
            )
        });

        let mut edges: Vec<Edge> = Vec::new();
        for (ix, port) in ports.iter().enumerate() {
            let c = &snap.containers[containers[port.container]];
            let live = c.state == CState::Running;
            let ckey = format!("c:{}", c.id);
            match gateway(port.container) {
                Some(nix) => edges.push(Edge {
                    from: Slot::Port(ix),
                    to: Slot::Network(nix),
                    a: port.key.clone(),
                    b: format!("n:{}", networks[nix].0),
                    via: Some(ckey),
                    live,
                }),
                // No network to show (hidden, or host networking): straight to the container.
                None => edges.push(Edge {
                    from: Slot::Port(ix),
                    to: Slot::Container(port.container),
                    a: port.key.clone(),
                    b: ckey,
                    via: None,
                    live,
                }),
            }
        }
        for (pos, &i) in containers.iter().enumerate() {
            let c = &snap.containers[i];
            let live = c.state == CState::Running;
            for net in &c.networks {
                if let Some(nix) = networks.iter().position(|n| &n.0 == net) {
                    edges.push(Edge {
                        from: Slot::Network(nix),
                        to: Slot::Container(pos),
                        a: format!("n:{net}"),
                        b: format!("c:{}", c.id),
                        via: None,
                        live,
                    });
                }
            }
            let mut seen = HashSet::new();
            for v in &c.volumes {
                if !seen.insert(v) {
                    continue;
                }
                if let Some(vix) = volumes.iter().position(|(name, _)| name == v) {
                    edges.push(Edge {
                        from: Slot::Container(pos),
                        to: Slot::Volume(vix),
                        a: format!("c:{}", c.id),
                        b: format!("v:{v}"),
                        via: None,
                        live,
                    });
                }
            }
        }

        // Things worth a second look.
        let mut issues: Vec<(Hsla, String)> = Vec::new();
        for (host, ids) in &owners {
            if ids.len() > 1 {
                let mut names: Vec<&str> = snap
                    .plain()
                    .filter(|c| ids.contains(c.id.as_str()))
                    .map(|c| c.name.as_str())
                    .collect();
                names.sort_unstable();
                issues.push((
                    p.amber,
                    format!("Port {host} is published by {}", names.join(" and ")),
                ));
            }
        }
        for c in snap.plain().filter(|c| c.state == CState::Running) {
            if c.networks.iter().all(|n| n == "none") {
                issues.push((p.amber, format!("{} is not attached to a network", c.name)));
            }
        }
        let unused = snap
            .networks
            .iter()
            .filter(|n| !n.builtin && n.in_use == 0)
            .count();
        if unused > 0 {
            issues.push((
                p.faint,
                format!(
                    "{unused} network{} with no containers",
                    if unused == 1 { "" } else { "s" }
                ),
            ));
        }

        // A selected node keeps its own connections bright and dims the rest.
        let focus = self
            .topo_focus
            .clone()
            .filter(|f| edges.iter().any(|e| &e.a == f || &e.b == f));
        let related: HashSet<String> = match &focus {
            None => HashSet::new(),
            Some(f) => {
                let mut set: HashSet<String> = HashSet::from([f.clone()]);
                // Two passes reach across a container: port → container → network.
                for _ in 0..2 {
                    for e in &edges {
                        let through_container = |k: &String| k.starts_with("c:") || k == f;
                        if set.contains(&e.a) && through_container(&e.a) {
                            set.insert(e.b.clone());
                        }
                        if set.contains(&e.b) && through_container(&e.b) {
                            set.insert(e.a.clone());
                        }
                        // A port and its container belong together, though the
                        // line between them runs through a network.
                        if let Some(container) = &e.via {
                            if &e.a == f {
                                set.insert(container.clone());
                            }
                            if set.contains(container) && set.contains(&e.b) && container == f {
                                set.insert(e.a.clone());
                            }
                        }
                    }
                }
                set
            }
        };
        let dim = |key: &str| focus.is_some() && !related.contains(key);

        // Containers of one Compose project sit in a labelled frame, so the middle
        // column is laid out by hand: `blocks` are the frames (or lone containers)
        // and `cy` the vertical centre of each container, for the lines to meet.
        let mut blocks: Vec<(Option<String>, Vec<usize>)> = Vec::new();
        for (pos, &i) in containers.iter().enumerate() {
            let project = snap.containers[i].project.clone();
            match blocks.last_mut() {
                Some((p, members)) if project.is_some() && *p == project => members.push(pos),
                _ => blocks.push((project, vec![pos])),
            }
        }
        let align = self.cfg.topology.align;
        // When aligning, a container with several volumes of its own is given
        // the height they need, so they can all sit beside it.
        let mut rows = vec![1usize; containers.len()];
        if align {
            let mut users = vec![0usize; volumes.len()];
            for e in &edges {
                if let Slot::Volume(v) = e.to {
                    users[v] += 1;
                }
            }
            let mut own = vec![0usize; containers.len()];
            for e in &edges {
                if let (Slot::Container(c), Slot::Volume(v)) = (e.from, e.to) {
                    if users[v] == 1 {
                        own[c] += 1;
                    }
                }
            }
            rows = own.into_iter().map(|n| n.max(1)).collect();
        }
        let mut cy = vec![0f32; containers.len()];
        let mut cursor = HEAD_H;
        for (project, members) in &blocks {
            if project.is_some() {
                cursor += FRAME_PAD + FRAME_LABEL + GAP;
            }
            for &pos in members {
                let tall = rows[pos] as f32 * (NODE_H + GAP) - GAP;
                cy[pos] = cursor + tall / 2.;
                cursor += tall + GAP;
            }
            if project.is_some() {
                cursor += FRAME_PAD;
            }
        }

        // Where each node sits on the canvas: where the user dragged it, or else
        // its place in the three columns.
        let pan = self.topo_pan;
        let spacing = self.cfg.topology.spacing.clamp(50, 300);
        let moved = &self.topo_pos;
        let place = |key: &str, x: f32, y: f32| moved.get(key).copied().unwrap_or((x, y));
        let cont_key = |pos: usize| format!("c:{}", snap.containers[containers[pos]].id);
        // Vertical centre of every side node: stacked from the top, or level
        // with what it connects to.
        let mean = |ys: &[f32]| (!ys.is_empty()).then(|| ys.iter().sum::<f32>() / ys.len() as f32);
        let stacked = |n: usize| (0..n).map(node_y).collect::<Vec<f32>>();
        let (mut port_c, mut net_c, mut vol_c) = (
            stacked(ports.len()),
            stacked(networks.len()),
            stacked(volumes.len()),
        );
        if align {
            // Nodes with nothing to line up with go below the rest.
            let settle = |wanted: Vec<Option<f32>>| {
                let below = wanted
                    .iter()
                    .flatten()
                    .copied()
                    .fold(HEAD_H - NODE_H / 2. - GAP, f32::max);
                let mut spare = 0.;
                let wanted: Vec<f32> = wanted
                    .into_iter()
                    .map(|w| {
                        w.unwrap_or_else(|| {
                            spare += NODE_H + GAP;
                            below + spare
                        })
                    })
                    .collect();
                level(&wanted)
            };
            let joined = |slot: Slot, centre: &dyn Fn(Slot) -> Option<f32>| {
                let ys: Vec<f32> = edges
                    .iter()
                    .filter_map(|e| {
                        if e.from == slot {
                            centre(e.to)
                        } else if e.to == slot {
                            centre(e.from)
                        } else {
                            None
                        }
                    })
                    .collect();
                mean(&ys)
            };
            let at_container = |slot: Slot| match slot {
                Slot::Container(c) => Some(cy[c]),
                _ => None,
            };
            net_c = settle(
                (0..networks.len())
                    .map(|i| joined(Slot::Network(i), &at_container))
                    .collect(),
            );
            vol_c = settle(
                (0..volumes.len())
                    .map(|i| joined(Slot::Volume(i), &at_container))
                    .collect(),
            );
            let at_any = |slot: Slot| match slot {
                Slot::Container(c) => Some(cy[c]),
                Slot::Network(n) => Some(net_c[n]),
                _ => None,
            };
            port_c = settle(
                (0..ports.len())
                    .map(|i| joined(Slot::Port(i), &at_any))
                    .collect(),
            );
        }

        // Zoom: by default the whole graph is shrunk to fit the window (never
        // enlarged); the user can override it.
        let bottom = [&cy, &port_c, &net_c, &vol_c]
            .iter()
            .flat_map(|col| col.iter().copied())
            .fold(cursor, |a, c| a.max(c + NODE_H / 2.))
            + FRAME_PAD
            + PAD;
        let view_h = (self.main_h - if issues.is_empty() { 0. } else { 36. }).max(200.);
        let min_w = PAD * 2. + side_w * 3. + mid_w + 3. * 70.;
        let wanted = self
            .topo_zoom
            .unwrap_or((view_h / bottom).min(1.))
            .clamp(0.4, 1.6);
        // A zoomed-out canvas has more room sideways; the columns spread to use it.
        let world_w = (self.main_w / wanted).max(min_w);
        let z = if self.topo_zoom.is_none() {
            wanted.min(self.main_w / world_w).max(0.4)
        } else {
            wanted
        };
        let gap_x = (world_w - PAD * 2. - side_w * 3. - mid_w) / 3. * spacing as f32 / 100.;
        // Left to right, the way data flows: volume → container → network → port.
        let vol_x = PAD;
        let cont_x = vol_x + side_w + gap_x;
        let net_x = cont_x + mid_w + gap_x;
        let port_x = net_x + side_w + gap_x;

        let port_at: Vec<(f32, f32)> = ports
            .iter()
            .enumerate()
            .map(|(ix, port)| place(&port.key, port_x, port_c[ix] - NODE_H / 2.))
            .collect();
        let cont_at: Vec<(f32, f32)> = (0..containers.len())
            .map(|pos| place(&cont_key(pos), cont_x, cy[pos] - NODE_H / 2.))
            .collect();
        let vol_at: Vec<(f32, f32)> = volumes
            .iter()
            .enumerate()
            .map(|(ix, v)| place(&format!("v:{}", v.0), vol_x, vol_c[ix] - NODE_H / 2.))
            .collect();
        let net_at: Vec<(f32, f32)> = networks
            .iter()
            .enumerate()
            .map(|(ix, n)| place(&format!("n:{}", n.0), net_x, net_c[ix] - NODE_H / 2.))
            .collect();

        let pulse_on = self.cfg.topology.pulse;
        let line_w = self.cfg.topology.line_width.clamp(1., 4.);
        let draw: Vec<((f32, f32), (f32, f32), Hsla, f32, Option<u8>)> = edges
            .iter()
            .map(|e| {
                let lit = focus.is_none() || (related.contains(&e.a) && related.contains(&e.b));
                let color = if !lit {
                    p.border.opacity(0.5)
                } else if e.live {
                    p.accent.opacity(if focus.is_some() { 1.0 } else { 0.75 })
                } else {
                    p.faint.opacity(0.6)
                };
                let width = if lit && focus.is_some() {
                    line_w + 0.7
                } else {
                    line_w
                };
                // From the right edge of one node to the left edge of the next.
                let spot = |slot: Slot| match slot {
                    Slot::Port(i) => (port_at[i], side_w),
                    Slot::Network(i) => (net_at[i], side_w),
                    Slot::Container(i) => (cont_at[i], mid_w),
                    Slot::Volume(i) => (vol_at[i], side_w),
                };
                // Edges are recorded port-first; on screen they run the other way.
                let ((from, from_w), (to, _)) = (spot(e.to), spot(e.from));
                (
                    (from.0 + from_w, from.1 + NODE_H / 2.),
                    (to.0, to.1 + NODE_H / 2.),
                    color,
                    width,
                    // Which leg of the journey this line is: out of a volume,
                    // into a network, or out to a port.
                    (lit && e.live && pulse_on).then_some(match (e.from, e.to) {
                        (_, Slot::Volume(_)) => 0,
                        (Slot::Network(_), _) => 1,
                        _ => 2,
                    }),
                )
            })
            .collect();
        // A light, clearly "working" green, or blue; tuned per light and dark mode.
        let blue = self.cfg.topology.pulse_color.eq_ignore_ascii_case("blue");
        let dot = self.cfg.topology.pulse_shape.eq_ignore_ascii_case("dot");
        let on_dark = p.text.l > 0.5;
        let pulse: Hsla = rgb(match (blue, on_dark) {
            (false, true) => 0x4ade80,
            (false, false) => 0x22c55e,
            (true, true) => 0x60a5fa,
            (true, false) => 0x3b82f6,
        })
        .into();
        let dots = p.text.opacity(0.11);
        let lines = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                static START: OnceLock<Instant> = OnceLock::new();
                let clock = START.get_or_init(Instant::now).elapsed().as_secs_f32() / PULSE_SECS;
                let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                // The dotted grid moves with the canvas.
                let mut y = pan.1.rem_euclid(GRID);
                while y < h {
                    let mut x = pan.0.rem_euclid(GRID);
                    while x < w {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + x - 1.), px(oy + y - 1.)),
                                size(px(2.), px(2.)),
                            ),
                            dots,
                        ));
                        x += GRID;
                    }
                    y += GRID;
                }
                let at = |x: f32, y: f32| point(px(ox + pan.0 + x * z), px(oy + pan.1 + y * z));
                let mut animated = false;
                for (a, b, color, width, live) in draw {
                    let bend = bend(a, b);
                    let mut path = PathBuilder::stroke(px(width));
                    path.move_to(at(a.0, a.1));
                    path.cubic_bezier_to(at(b.0, b.1), at(a.0 + bend, a.1), at(b.0 - bend, b.1));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                    let Some(leg) = live else { continue };
                    // One wave runs the whole way, the way data flows: out of the
                    // volumes, through the containers and networks, out to the ports.
                    // Each line carries it only during its own leg, and every line
                    // shares one clock, so the pulses move in step.
                    animated = true;
                    let at_leg = clock % (3. + PULSE_REST);
                    if at_leg.floor() != leg as f32 {
                        continue;
                    }
                    let raw = at_leg.fract();
                    // Ease in and out, so a pulse leaves one node and settles into the next.
                    let t = raw * raw * (3. - 2. * raw);
                    if dot {
                        // A small circle with a short fading tail; it grows out of
                        // the node it leaves and shrinks into the one it reaches.
                        let grow = (raw / 0.18).min(1.).min((1. - raw) / 0.18);
                        let r = (width * 2.).max(3.6) * z.max(0.6);
                        for (back, scale, alpha) in
                            [(0.09, 0.5, 0.25), (0.045, 0.75, 0.5), (0., 1., 1.)]
                        {
                            let (x, y) = curve_point(a, b, (t - back).max(0.));
                            let r = r * scale * (0.35 + 0.65 * grow);
                            window.paint_quad(
                                fill(
                                    Bounds::new(at(x - r, y - r), size(px(r * 2.), px(r * 2.))),
                                    pulse.opacity(alpha * grow),
                                )
                                .corner_radii(px(r)),
                            );
                        }
                        continue;
                    }
                    let (head, tail) = (t, (t * 1.3 - 0.3).max(0.));
                    if head <= tail {
                        continue;
                    }
                    let mut stretch = PathBuilder::stroke(px(width + 0.8));
                    let start = curve_point(a, b, tail);
                    stretch.move_to(at(start.0, start.1));
                    for step in 1..=10 {
                        let t = tail + (head - tail) * step as f32 / 10.;
                        let pt = curve_point(a, b, t);
                        stretch.line_to(at(pt.0, pt.1));
                    }
                    if let Ok(stretch) = stretch.build() {
                        window.paint_path(stretch, pulse);
                    }
                }
                if animated {
                    window.request_animation_frame();
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let node = |key: String, at: (f32, f32), width: f32, cx: &mut Context<Self>| {
            let selected = focus.as_deref() == Some(key.as_str());
            let faded = dim(&key);
            let select = key.clone();
            let grab = key.clone();
            h_flex()
                .id(ElementId::Name(key.into()))
                .absolute()
                .left(px(at.0 * z + pan.0))
                .top(px(at.1 * z + pan.1))
                .w(px(width * z))
                .h(px(NODE_H * z))
                .px(px(12. * z))
                .gap(px(10. * z))
                .rounded(px(10. * z))
                .text_size(px(13. * z))
                .border_1()
                .border_color(if selected { p.accent } else { p.border })
                .bg(p.card)
                .cursor_pointer()
                .when(faded, |d| d.opacity(0.4))
                .hover(|s| s.border_color(p.accent.opacity(0.6)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.topo_moved = false;
                        this.topo_drag = Some(TopoDrag::Nodes {
                            from: e.position,
                            starts: vec![(grab.clone(), at)],
                        });
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.topo_moved {
                        return;
                    }
                    this.topo_focus = if this.topo_focus.as_deref() == Some(select.as_str()) {
                        None
                    } else {
                        Some(select.clone())
                    };
                    cx.notify();
                }))
        };
        let label = |title: String, sub: String| {
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11. * z))
                        .text_color(p.faint)
                        .child(sub),
                )
        };
        let column_head = |title: &'static str, count: usize, x: f32, y: f32| {
            h_flex()
                .absolute()
                .left(px(x * z + pan.0))
                .top(px(y * z + pan.1))
                .h(px((HEAD_H - GAP) * z))
                .gap(px(6.))
                .text_size(px(11. * z))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.faint)
                .child(title)
                .child(count.to_string())
        };

        // Everything on the canvas, back to front: headings, project frames, nodes.
        let mut items: Vec<AnyElement> =
            vec![column_head("CONTAINERS", containers.len(), cont_x, 0.).into_any_element()];
        if show_ports {
            items.push(column_head("PUBLISHED PORTS", ports.len(), port_x, 0.).into_any_element());
        }
        if show_volumes {
            items.push(column_head("VOLUMES", volumes.len(), vol_x, 0.).into_any_element());
        }
        if show_networks {
            items.push(column_head("NETWORKS", networks.len(), net_x, 0.).into_any_element());
        }

        for (ix, (project, members)) in blocks.iter().enumerate() {
            let Some(project) = project else { continue };
            let running = members
                .iter()
                .filter(|&&pos| snap.containers[containers[pos]].state == CState::Running)
                .count();
            // A frame is as bright as its brightest member when tracing a selection.
            let faded = members.iter().all(|&pos| dim(&cont_key(pos)));
            // The frame wraps its containers wherever they have been dragged.
            let fold = |f: fn(f32, f32) -> f32, pick: fn(&(f32, f32)) -> f32, init: f32| {
                members.iter().map(|&pos| pick(&cont_at[pos])).fold(init, f)
            };
            let (x0, y0) = (
                fold(f32::min, |a| a.0, f32::MAX),
                fold(f32::min, |a| a.1, f32::MAX),
            );
            let (x1, y1) = (
                fold(f32::max, |a| a.0, f32::MIN),
                fold(f32::max, |a| a.1, f32::MIN),
            );
            let head = FRAME_PAD + FRAME_LABEL + GAP;
            let starts: Vec<(String, (f32, f32))> = members
                .iter()
                .map(|&pos| (cont_key(pos), cont_at[pos]))
                .collect();
            items.push(
                div()
                    .absolute()
                    .left(px((x0 - FRAME_PAD) * z + pan.0))
                    .top(px((y0 - head) * z + pan.1))
                    .w(px((x1 - x0 + mid_w + FRAME_PAD * 2.) * z))
                    .h(px((y1 - y0 + NODE_H + head + FRAME_PAD) * z))
                    .rounded(px(14. * z))
                    .text_size(px(13. * z))
                    .border_1()
                    // A project with nothing running is grey rather than accent-tinted.
                    .map(|d| {
                        if running == 0 {
                            d.border_color(p.faint.opacity(if faded { 0.12 } else { 0.3 }))
                                .bg(p.faint.opacity(if faded { 0.02 } else { 0.05 }))
                        } else {
                            d.border_color(p.accent.opacity(if faded { 0.15 } else { 0.45 }))
                                .bg(p.accent.opacity(if faded { 0.03 } else { 0.08 }))
                        }
                    })
                    .child(
                        h_flex()
                            .id(("topo-frame", ix))
                            .h(px(FRAME_LABEL * z))
                            .m(px((FRAME_PAD - 1.) * z))
                            .px(px(4. * z))
                            .gap(px(7. * z))
                            .cursor(CursorStyle::OpenHand)
                            .when(faded, |d| d.opacity(0.4))
                            // Dragging the label moves the whole project.
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.topo_moved = false;
                                    this.topo_drag = Some(TopoDrag::Nodes {
                                        from: e.position,
                                        starts: starts.clone(),
                                    });
                                }),
                            )
                            .child(icon(
                                IconName::Layers,
                                14. * z,
                                if running == 0 { p.faint } else { p.accent },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when(running == 0, |d| d.text_color(p.muted))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(project.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11. * z))
                                    .text_color(if running > 0 { p.green } else { p.faint })
                                    .child(format!("{running}/{} running", members.len())),
                            ),
                    )
                    .into_any_element(),
            );
        }

        for (ix, port) in ports.iter().enumerate() {
            let host = port.host;
            items.push(
                node(port.key.clone(), port_at[ix], side_w, cx)
                    .child(icon(
                        if port.conflict {
                            IconName::TriangleAlert
                        } else {
                            IconName::Plug
                        },
                        15. * z,
                        if port.conflict { p.amber } else { p.muted },
                    ))
                    .child(label(
                        format!("localhost:{host}"),
                        format!("→ {}", port.target),
                    ))
                    .child(
                        icon_button(
                            ("topo-open", host as usize),
                            IconName::ExternalLink,
                            "Open in browser",
                        )
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.open_url(&format!("http://localhost:{host}"))
                        }),
                    )
                    .into_any_element(),
            );
        }

        for (ix, (name, _)) in volumes.iter().enumerate() {
            let users = snap
                .volumes
                .iter()
                .find(|v| &v.name == name)
                .map_or(0, |v| v.in_use);
            items.push(
                node(format!("v:{name}"), vol_at[ix], side_w, cx)
                    .child(icon(IconName::HardDrive, 15. * z, p.muted))
                    .child(label(
                        name.clone(),
                        format!(
                            "volume · {users} container{}",
                            if users == 1 { "" } else { "s" }
                        ),
                    ))
                    .into_any_element(),
            );
        }

        for pos in 0..containers.len() {
            let c = &snap.containers[containers[pos]];
            let id = c.id.clone();
            items.push(
                node(cont_key(pos), cont_at[pos], mid_w, cx)
                    .child(
                        div()
                            .flex_none()
                            .size(px(8. * z))
                            .rounded_full()
                            .bg(state_color(c.state, &p)),
                    )
                    .child(label(c.name.clone(), c.image.clone()))
                    .child(
                        icon_button(
                            ElementId::Name(format!("topo-detail-{}", c.id).into()),
                            IconName::ChevronRight,
                            "Open container",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_detail(id.clone(), DetailTab::Overview, window, cx)
                            },
                        )),
                    )
                    .into_any_element(),
            );
        }

        for (ix, (name, members, builtin)) in networks.iter().enumerate() {
            let net = snap.networks.iter().find(|n| &n.name == name);
            let sub = match net {
                Some(n) if !n.subnet.is_empty() => format!("{} · {}", n.driver, n.subnet),
                Some(n) => n.driver.clone(),
                None => String::new(),
            };
            items.push(
                node(format!("n:{name}"), net_at[ix], side_w, cx)
                    .child(icon(
                        IconName::Network,
                        15. * z,
                        if *members == 0 { p.faint } else { p.accent },
                    ))
                    .child(label(name.clone(), sub))
                    .when(*builtin, |d| d.child(tag("built-in", &p)))
                    .when(*members == 0, |d| d.child(tag("unused", &p)))
                    .into_any_element(),
            );
        }
        let arranged =
            !self.topo_pos.is_empty() || self.topo_pan != (0., 0.) || self.topo_zoom.is_some();

        // The options walk-through: shown on the first visit, and from "Options".
        let tour: Option<AnyElement> = (!self.cfg.topology.intro_done || self.topo_tour_open).then(|| {
            let step = self.topo_tour.min(3);
            let choice = |id: &'static str, title: &'static str, about: &'static str, on: bool| {
                v_flex()
                    .id(id)
                    .flex_1()
                    .min_w_0()
                    .p(px(10.))
                    .gap(px(3.))
                    .rounded(px(10.))
                    .border_1()
                    .cursor_pointer()
                    .border_color(if on { p.accent } else { p.border })
                    .when(on, |d| d.bg(p.accent_soft))
                    .hover(|s| s.border_color(p.accent.opacity(0.6)))
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .child(icon(
                                if on { IconName::CircleCheck } else { IconName::Circle },
                                14.,
                                if on { p.accent } else { p.faint },
                            ))
                            .child(div().font_weight(FontWeight::MEDIUM).child(title)),
                    )
                    .when(!about.is_empty(), |d| {
                        d.child(div().text_size(px(11.5)).text_color(p.muted).child(about))
                    })
            };
            let set_align = |v: bool| {
                cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    // Hand-placed nodes would hide the difference.
                    this.topo_pos.clear();
                    this.set_cfg(|c| c.topology.align = v, window, cx)
                })
            };
            let set_pulse = |edit: fn(&mut crate::config::Topology)| {
                cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    this.set_cfg(|c| edit(&mut c.topology), window, cx)
                })
            };
            let layer = |key: &'static str| {
                cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| this.toggle_layer(key, window, cx))
            };
            let (title, about, choices) = match step {
                0 => (
                    "Alignment",
                    "How should ports, networks and volumes be placed? The graph behind shows your choice.",
                    h_flex()
                        .gap(px(8.))
                        .child(
                            choice("tour-align", "Aligned", "Level with what they connect to.", align)
                                .on_click(set_align(true)),
                        )
                        .child(
                            choice("tour-stack", "Stacked", "Compact lists from the top.", !align)
                                .on_click(set_align(false)),
                        ),
                ),
                1 => (
                    "Layers",
                    "Pick what to draw around your containers. You can change this any time in the toolbar.",
                    h_flex()
                        .gap(px(8.))
                        .child(choice("tour-ports", "Ports", "Published on the host.", show_ports).on_click(layer("ports")))
                        .child(
                            choice("tour-nets", "Networks", "What can reach what.", show_networks)
                                .on_click(layer("networks")),
                        )
                        .child(
                            choice("tour-vols", "Volumes", "Where data is kept.", show_volumes)
                                .on_click(layer("volumes")),
                        ),
                ),
                2 => {
                    let row = |name: &'static str| {
                        h_flex()
                            .items_stretch()
                            .gap(px(8.))
                            .child(
                                h_flex()
                                    .flex_none()
                                    .w(px(52.))
                                    .text_size(px(12.))
                                    .text_color(p.muted)
                                    .child(name),
                            )
                    };
                    (
                        "Motion",
                        "A pulse can travel along the connections of running containers.",
                        v_flex()
                            .gap(px(8.))
                            .child(
                                row("Pulse")
                                    .child(choice("tour-pulse", "On", "", pulse_on).on_click(set_pulse(|t| t.pulse = true)))
                                    .child(
                                        choice("tour-still", "Off", "", !pulse_on)
                                            .on_click(set_pulse(|t| t.pulse = false)),
                                    ),
                            )
                            .child(
                                row("Shape")
                                    .child(
                                        choice("tour-line", "Line", "", !dot)
                                            .on_click(set_pulse(|t| t.pulse_shape = "line".into())),
                                    )
                                    .child(
                                        choice("tour-dot", "Circle", "", dot)
                                            .on_click(set_pulse(|t| t.pulse_shape = "dot".into())),
                                    ),
                            )
                            .child(
                                row("Colour")
                                    .child(
                                        choice("tour-green", "Green", "", !blue)
                                            .on_click(set_pulse(|t| t.pulse_color = "green".into())),
                                    )
                                    .child(
                                        choice("tour-blue", "Blue", "", blue)
                                            .on_click(set_pulse(|t| t.pulse_color = "blue".into())),
                                    ),
                            ),
                    )
                }
                _ => {
                    let stepper = |name: &'static str,
                                   value: String,
                                   ids: (&'static str, &'static str),
                                   less: fn(&mut crate::config::Topology),
                                   more: fn(&mut crate::config::Topology)| {
                        let nudge = |id: &'static str, sign: &'static str| {
                            h_flex()
                                .id(id)
                                .size(px(28.))
                                .justify_center()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.border)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover))
                                .child(sign)
                        };
                        h_flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(name))
                            .child(nudge(ids.0, "−").on_click(set_pulse(less)))
                            .child(h_flex().w(px(56.)).justify_center().child(value))
                            .child(nudge(ids.1, "+").on_click(set_pulse(more)))
                    };
                    (
                        "Layout",
                        "Adjust how far apart the columns sit and how heavy the lines are.",
                        v_flex()
                            .gap(px(8.))
                            .child(stepper(
                                "Column spacing",
                                format!("{spacing}%"),
                                ("tour-gap-less", "tour-gap-more"),
                                |t| t.spacing = t.spacing.clamp(50, 300).saturating_sub(10).max(50),
                                |t| t.spacing = (t.spacing.clamp(50, 300) + 10).min(300),
                            ))
                            .child(stepper(
                                "Line width",
                                format!("{line_w:.1} px"),
                                ("tour-line-less", "tour-line-more"),
                                |t| t.line_width = (t.line_width.clamp(1., 4.) - 0.5).max(1.),
                                |t| t.line_width = (t.line_width.clamp(1., 4.) + 0.5).min(4.),
                            )),
                    )
                }
            };
            let button = |id: &'static str, text: &'static str, primary: bool| {
                h_flex()
                    .id(id)
                    .h(px(28.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .map(|d| {
                        if primary {
                            d.bg(p.accent).text_color(gpui_kit::white())
                        } else {
                            d.text_color(p.muted).hover(|s| s.bg(p.hover).text_color(p.text))
                        }
                    })
                    .child(text)
            };
            let finish = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
                this.topo_tour = 0;
                this.topo_tour_open = false;
                this.set_cfg(|c| c.topology.intro_done = true, window, cx)
            });
            let panel = v_flex()
                .id("topo-tour")
                .w(px(460.))
                .p(px(14.))
                .gap(px(10.))
                .rounded(px(14.))
                .border_1()
                .border_color(p.border)
                .bg(gpui_kit::component::ActiveTheme::theme(&**cx).popover)
                .shadow_lg()
                .occlude()
                // Presses here must not pan the canvas underneath.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.faint)
                                .child(format!("Topology options · {} of 4", step + 1)),
                        ),
                )
                .child(div().text_size(px(12.)).text_color(p.muted).child(about))
                // Stretch, so every choice is as tall as the tallest.
                .child(choices.items_stretch())
                .child(
                    h_flex()
                        .gap(px(6.))
                        .child(button("tour-skip", "Close", false).on_click(finish))
                        .child(div().flex_1())
                        .when(step > 0, |d| {
                            d.child(button("tour-back", "Back", false).on_click(cx.listener(
                                |this: &mut Self, _: &ClickEvent, _, cx| {
                                    this.topo_tour = this.topo_tour.saturating_sub(1);
                                    cx.notify();
                                },
                            )))
                        })
                        .map(|d| {
                            if step < 3 {
                                d.child(button("tour-next", "Next", true).on_click(cx.listener(
                                    |this: &mut Self, _: &ClickEvent, _, cx| {
                                        this.topo_tour += 1;
                                        cx.notify();
                                    },
                                )))
                            } else {
                                d.child(button("tour-done", "Done", true).on_click(cx.listener(
                                    |this: &mut Self, _: &ClickEvent, window, cx| {
                                        this.topo_tour = 0;
                                        this.topo_tour_open = false;
                                        this.set_cfg(|c| c.topology.intro_done = true, window, cx)
                                    },
                                )))
                            }
                        }),
                );
            h_flex()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(18.))
                .justify_center()
                .child(panel)
                .into_any_element()
        });

        let filter_chip = |id: &'static str,
                           text: &'static str,
                           f: CFilter,
                           this: &Self,
                           cx: &mut Context<Self>| {
            let active = this.c_filter == f;
            h_flex()
                .id(id)
                .h(px(28.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .border_1()
                .map(|d| {
                    if active {
                        d.bg(p.accent_soft)
                            .border_color(p.accent.opacity(0.4))
                            .text_color(p.text)
                    } else {
                        d.border_color(p.border)
                            .text_color(p.muted)
                            .hover(|s| s.bg(p.hover).text_color(p.text))
                    }
                })
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.c_filter = f;
                    cx.notify();
                }))
        };

        let layer_chip =
            |key: &'static str, text: &'static str, shown: bool, cx: &mut Context<Self>| {
                h_flex()
                    .id(key)
                    .h(px(28.))
                    .px(px(10.))
                    .gap(px(6.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(p.border)
                    .text_color(if shown { p.text } else { p.faint })
                    .hover(|s| s.bg(p.hover))
                    .child(icon(
                        if shown {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        },
                        13.,
                        if shown { p.accent } else { p.faint },
                    ))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_cfg(
                            |c| {
                                let hidden = &mut c.topology.hidden;
                                match hidden.iter().position(|h| h == key) {
                                    Some(at) => {
                                        hidden.remove(at);
                                    }
                                    None => hidden.push(key.to_string()),
                                }
                            },
                            window,
                            cx,
                        )
                    }))
            };

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .px(px(20.))
                    .gap(px(8.))
                    .child(filter_chip("t-all", "All", CFilter::All, self, cx))
                    .child(filter_chip("t-run", "Running", CFilter::Running, self, cx))
                    .child(filter_chip("t-stop", "Stopped", CFilter::Stopped, self, cx))
                    .child(
                        div()
                            .flex_none()
                            .mx(px(4.))
                            .w(px(1.))
                            .h(px(18.))
                            .bg(p.border),
                    )
                    .child(layer_chip("ports", "Ports", show_ports, cx))
                    .child(layer_chip("volumes", "Volumes", show_volumes, cx))
                    .child(layer_chip("networks", "Networks", show_networks, cx))
                    .child(div().flex_1())
                    .child(div().text_size(px(12.)).text_color(p.faint).child(
                        if cfg!(target_os = "macos") {
                            "Drag to arrange · click to trace · ⌘-scroll to zoom"
                        } else {
                            "Drag to arrange · click to trace · Ctrl-scroll to zoom"
                        },
                    ))
                    .child({
                        let nudge = |id: &'static str, sign: &'static str, by: f32| {
                            h_flex()
                                .id(id)
                                .size(px(28.))
                                .justify_center()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.border)
                                .text_color(p.muted)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover).text_color(p.text))
                                .child(sign)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.topo_zoom = Some((z + by).clamp(0.4, 1.6));
                                    cx.notify();
                                }))
                        };
                        h_flex()
                            .gap(px(4.))
                            .child(nudge("t-zoom-out", "−", -0.1))
                            .child(
                                h_flex()
                                    .id("t-zoom-fit")
                                    .h(px(28.))
                                    .w(px(52.))
                                    .justify_center()
                                    .rounded(px(8.))
                                    .text_size(px(12.))
                                    .text_color(p.muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.hover).text_color(p.text))
                                    .child(format!("{:.0}%", z * 100.))
                                    // Clicking the percentage goes back to fitting the window.
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.topo_zoom = None;
                                        this.topo_pan = (0., 0.);
                                        cx.notify();
                                    })),
                            )
                            .child(nudge("t-zoom-in", "+", 0.1))
                    })
                    .child(
                        h_flex()
                            .id("t-options")
                            .h(px(28.))
                            .px(px(10.))
                            .gap(px(6.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.border)
                            .text_color(p.muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover).text_color(p.text))
                            .child(icon(IconName::Settings2, 13., p.muted))
                            .child("Options")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.topo_tour = 0;
                                this.topo_tour_open = !this.topo_tour_open;
                                cx.notify();
                            })),
                    )
                    .when(arranged, |d| {
                        d.child(
                            h_flex()
                                .id("t-reset")
                                .h(px(28.))
                                .px(px(10.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.border)
                                .text_color(p.muted)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover).text_color(p.text))
                                .child("Reset layout")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.topo_pos.clear();
                                    this.topo_pan = (0., 0.);
                                    this.topo_zoom = None;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!issues.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_none()
                        .flex_wrap()
                        .px(px(20.))
                        .pb(px(10.))
                        .gap(px(8.))
                        .children(issues.into_iter().map(|(color, text)| {
                            h_flex()
                                .h(px(26.))
                                .px(px(10.))
                                .gap(px(7.))
                                .rounded(px(8.))
                                .bg(color.opacity(0.13))
                                .text_size(px(12.))
                                .child(icon(IconName::TriangleAlert, 13., color))
                                .child(text)
                        })),
                )
            })
            .map(|d| {
                if containers.is_empty() {
                    d.child(empty_state(
                        &p,
                        IconName::Waypoints,
                        "Nothing to draw",
                        "No containers match the current filter.",
                    ))
                } else {
                    d.child(
                        div()
                            .id("topology")
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, e: &MouseDownEvent, _, _| {
                                    this.topo_moved = false;
                                    this.topo_drag = Some(TopoDrag::Pan {
                                        from: e.position,
                                        start: this.topo_pan,
                                    });
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                                if e.pressed_button != Some(MouseButton::Left) {
                                    this.topo_drag = None;
                                    return;
                                }
                                let Some(drag) = &this.topo_drag else { return };
                                let delta = |from: &Point<Pixels>| {
                                    (
                                        f32::from(e.position.x - from.x),
                                        f32::from(e.position.y - from.y),
                                    )
                                };
                                match drag {
                                    TopoDrag::Pan { from, start } => {
                                        let (dx, dy) = delta(from);
                                        this.topo_moved |= dx.abs() + dy.abs() > 3.;
                                        this.topo_pan = (start.0 + dx, start.1 + dy);
                                    }
                                    TopoDrag::Nodes { from, starts } => {
                                        let (dx, dy) = delta(from);
                                        // A few pixels of slack, so a click is still a click.
                                        this.topo_moved |= dx.abs() + dy.abs() > 3.;
                                        if this.topo_moved {
                                            for (key, at) in starts.clone() {
                                                // Screen distance to canvas distance.
                                                this.topo_pos
                                                    .insert(key, (at.0 + dx / z, at.1 + dy / z));
                                            }
                                        }
                                    }
                                }
                                cx.notify();
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.topo_drag = None),
                            )
                            .on_scroll_wheel(cx.listener(
                                move |this, e: &ScrollWheelEvent, _, cx| {
                                    let d = e.delta.pixel_delta(px(20.));
                                    // Scrolling pans; with Cmd (Ctrl on Linux) held it zooms.
                                    if e.modifiers.secondary(&**cx) {
                                        let to =
                                            (z * (1. + f32::from(d.y) * 0.004)).clamp(0.4, 1.6);
                                        this.topo_zoom = Some(to);
                                        cx.notify();
                                        return;
                                    }
                                    this.topo_pan.0 += f32::from(d.x);
                                    this.topo_pan.1 += f32::from(d.y);
                                    cx.notify();
                                },
                            ))
                            .child(lines)
                            .children(items)
                            .children(tour),
                    )
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, HEAD_H, Item, NODE_H, arrange, curve_point, level};
    use std::collections::HashMap;

    fn item(project: Option<&str>, name: &str, nets: &[&str]) -> Item {
        Item {
            project: project.map(str::to_string),
            name: name.to_string(),
            networks: nets.iter().map(|n| n.to_string()).collect(),
        }
    }

    fn crossings(items: &[Item], order: &[usize], rank: &HashMap<String, f32>) -> usize {
        let mut lines = Vec::new();
        for (pos, &i) in order.iter().enumerate() {
            for n in &items[i].networks {
                lines.push((pos as f32, rank[n]));
            }
        }
        let mut count = 0;
        for (x, a) in lines.iter().enumerate() {
            for b in &lines[x + 1..] {
                if (a.0 - b.0) * (a.1 - b.1) < 0. {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn networks_follow_their_containers() {
        // Alphabetically "bridge" would come first, above the project networks,
        // while its containers (no project) sit at the bottom.
        let items = [
            item(Some("shop"), "shop-db", &["shop_default"]),
            item(Some("shop"), "shop-web", &["shop_default"]),
            item(Some("mail"), "mail-1", &["mail_default"]),
            item(None, "loose-a", &["bridge"]),
            item(None, "loose-b", &["bridge"]),
        ];
        let (order, rank) = arrange(&items);
        assert_eq!(crossings(&items, &order, &rank), 0);
        // Projects stay contiguous.
        let shop: Vec<usize> = order
            .iter()
            .position(|&i| i == 0)
            .into_iter()
            .chain(order.iter().position(|&i| i == 1))
            .collect();
        assert_eq!(shop[0].abs_diff(shop[1]), 1);
    }

    #[test]
    fn levelled_nodes_keep_their_height_and_never_overlap() {
        let step = NODE_H + GAP;
        // Far apart: each stays exactly where it wants to be.
        assert_eq!(level(&[100., 400., 250.]), vec![100., 400., 250.]);
        // Three wanting the same height are spread evenly around it.
        assert_eq!(
            level(&[300., 300., 300.]),
            vec![300. - step, 300., 300. + step]
        );
        // Always a full row apart, and never above the heading.
        let out = level(&[10., 12., 300., 301.]);
        let mut sorted = out.clone();
        sorted.sort_by(f32::total_cmp);
        assert!(
            sorted.windows(2).all(|w| w[1] - w[0] >= step - 0.01),
            "{out:?}"
        );
        assert!(sorted[0] >= HEAD_H + NODE_H / 2. - 0.01, "{out:?}");
    }

    #[test]
    fn pulse_curve_starts_and_ends_at_the_nodes() {
        assert_eq!(curve_point((0., 10.), (100., 50.), 0.), (0., 10.));
        assert_eq!(curve_point((0., 10.), (100., 50.), 1.), (100., 50.));
    }
}
