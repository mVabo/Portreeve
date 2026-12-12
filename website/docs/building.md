# Building from source

## What you need

- Rust 1.100 or newer (`rustup update stable`).
- On Debian or Ubuntu, `./scripts/linux-deps.sh` installs the system libraries.
- On Windows, the Visual Studio Build Tools with the Windows SDK.
- A container engine to talk to: Docker Engine, Rancher Desktop or Colima.

## Build and run

```sh
git clone https://github.com/mVabo/Portreeve.git
cd Portreeve

cargo run --release              # the app
cargo run --release -- --probe   # print what each engine reports, no window
cargo test
```

## macOS app bundle

```sh
./scripts/bundle.sh --install    # build Portreeve.app and copy it to /Applications
```

The app bundle is signed ad hoc, so a copy built on another Mac may need to be allowed in
System Settings → Privacy & Security on first launch.

## Contributing

Bug reports, ideas and pull requests are welcome. See
[CONTRIBUTING.md](https://github.com/mVabo/Portreeve/blob/main/CONTRIBUTING.md) for where things
live in the source and what a pull request should include. Security problems should be reported
privately, as described in
[SECURITY.md](https://github.com/mVabo/Portreeve/blob/main/SECURITY.md).
