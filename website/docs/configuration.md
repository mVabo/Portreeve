# Configuration

Portreeve keeps its settings in one TOML file. The Settings page edits it; the file itself
holds a few extra options, such as the mono font and log buffer size.

## Where the file is

| System | Path |
| --- | --- |
| macOS and Linux | `~/.config/portreeve/config.toml` |
| Windows | `%APPDATA%\portreeve\config.toml` |

## Using another file

If the `PORTREEVE_CONFIG` environment variable is set, Portreeve uses the file it names instead:

```sh
PORTREEVE_CONFIG=/path/to/other.toml portreeve
```

This is how to point Portreeve at the [demo engine](/docs/demo-engine) without changing your
own settings.

## Engines

Engines are added as `[[engine]]` tables; see [Engines](/docs/engines) for the options and
examples.

```toml
[[engine]]
name = "Docker Engine"
kind = "docker"            # or "moby" / "colima" / "remote"
# host = "unix:///var/run/docker.sock"   # omit to auto-discover
```

## Appearance

Light, dark or follow the system; seven accent colours or any hex colour; compact rows; and an
optional translucent "liquid glass" look that lets your desktop through. Dashboard sections can
be reordered by dragging, or hidden.

The theme, accent colour, liquid glass and compact rows are on the Settings page. A hex colour
for the accent is set in the config file.
