# Engines

Portreeve talks to Docker Engine, Moby (Rancher Desktop), Colima and remote engines over the
Docker Engine API, and can run several of them side by side.

## How engines are found

Portreeve looks for each engine's socket in its usual places. Colima is the default; if it is
not running, the next engine that is gets used.

Switch engines from the card at the bottom of the sidebar. Add more in Settings → Engines or in
the [config file](/docs/configuration).

<Screenshot name="settings" alt="Settings: engines and appearance" />

## Adding engines in the config file

Each engine is an `[[engine]]` table with a name and a kind. Leave `host` out to let Portreeve
find the socket itself.

```toml
[[engine]]
name = "Docker Engine"
kind = "docker"            # or "moby" / "colima" / "remote"
# host = "unix:///var/run/docker.sock"   # omit to auto-discover
```

## Remote engines

A remote engine is reached over SSH or TCP. For TLS, `cert_path` names a folder with `ca.pem`,
`cert.pem` and `key.pem`.

```toml
[[engine]]
name = "build01"
kind = "remote"
host = "ssh://deploy@build01"      # or tcp://build01:2376
# cert_path = "~/.docker/build01"  # ca.pem, cert.pem, key.pem for TLS
```

Remote engines are never used as an automatic fallback.

## Colima

If Colima is not installed, Settings → Engines offers to set it up:

- On macOS, and on Linux with Homebrew, that runs `brew install colima` (plus the `docker` CLI
  if missing).
- On Linux without Homebrew it downloads the Colima and Lima release binaries into `~/.local`.
  QEMU has to be installed from your distribution first.

It then runs `colima start --activate=false`, which leaves your current `docker` CLI context
untouched.

## Windows

Docker Desktop and Rancher Desktop both serve the named pipe
`npipe:////./pipe/docker_engine`, which the "Docker Engine" profile finds on its own.

Colima does not run on Windows, and remote engines can be reached over `tcp://` but not yet
`ssh://`.

## Importing from another engine

Settings → Engines → "Import from another engine" copies everything from another running engine
into the connected one. Existing items are kept, nothing is removed from the source, and
containers arrive stopped.

The same is available [without a window](/docs/command-line#import):

```sh
portreeve --import Moby Colima
```
