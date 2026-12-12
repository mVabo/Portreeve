# Contributing to Portreeve

Thanks for your interest. Bug reports, ideas and pull requests are all welcome.

## Reporting bugs and suggesting features

Open an issue using one of the templates. For bugs, the output of `portreeve --probe` and a
screenshot or recording make it much easier to help.

Please report security problems privately; see [SECURITY.md](SECURITY.md).

## Building

You need Rust 1.100 or newer (`rustup update stable`) and a container engine to talk to
(Docker Engine, Rancher Desktop or Colima).

    cargo run --release              # the app
    cargo run --release -- --probe   # print what each engine reports, no window
    cargo test
    ./scripts/bundle.sh --install    # macOS: build Portreeve.app and copy it to /Applications

## Where things live

| File | What it holds |
| --- | --- |
| `src/engine.rs` | Everything that talks to the Engine API: discovery, snapshots, operations, streams |
| `src/app.rs` | Application state, theme, connecting, actions |
| `src/shell.rs` | Window frame: sidebar, top bar, shared widgets |
| `src/pages.rs` | Dashboard, Containers, Kubernetes, Images, Volumes, Networks, Settings |
| `src/topology.rs` | The Topology canvas and its layout |
| `src/activity.rs` | Usage history, spike detection and explanations |
| `src/migrate.rs` | Importing one engine's contents into another |
| `src/install.rs` | Setting up Colima |
| `src/config.rs` | The configuration file |

## Pull requests

- Keep a pull request to one change; small ones get reviewed faster.
- Run `cargo fmt` and `cargo test` before pushing.
- Logic that can be tested without a window or an engine (parsing, layout, ordering) should come
  with a unit test.
- For anything visible, attach a screenshot or recording, and say which OS and engine you tried it on.
- New options belong in `src/config.rs` with a default that keeps current behaviour.

By contributing you agree that your contribution is licensed under the
[Apache License 2.0](LICENSE), the same licence as the project.

## Releasing

Set the version in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, commit, then push a
tag of the same number:

    git tag v0.2.0 && git push origin v0.2.0

The Release workflow builds the macOS app (universal), the Linux archives (x86_64 and
aarch64) and the Windows archive (x86_64), and publishes them with their checksums.
`scripts/install.sh` and `scripts/install.ps1` always fetch the latest release.
