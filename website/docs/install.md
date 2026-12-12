# Install

Portreeve runs on macOS, Linux and Windows. Each install command fetches the latest release;
the same files are on the [Releases](https://github.com/mVabo/Portreeve/releases/latest) page.

::: warning Tested on macOS
Developed and tested on macOS. Linux and Windows support is written but has not been tried on
a real machine yet; [reports](https://github.com/mVabo/Portreeve/issues) are welcome.
:::

## macOS

Apple silicon and Intel.

```sh
curl -fsSL https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.sh | sh
```

This installs `Portreeve.app` into `/Applications`. Run it again to update.

### Downloading the app instead

The macOS app is not notarised by Apple, so a copy downloaded in a browser has to be allowed
once. Either right-click the app and choose Open, or run:

```sh
xattr -dr com.apple.quarantine /Applications/Portreeve.app
```

The install command does not need this.

## Linux

x86_64 and aarch64.

```sh
curl -fsSL https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.sh | sh
```

This installs `~/.local/bin/portreeve` with a menu entry. Run it again to update.

Portreeve needs a desktop with Vulkan. The installer lists any system library that is missing,
which is usually `libxkbcommon-x11`.

## Windows

x86_64. In PowerShell:

```powershell
irm https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.ps1 | iex
```

This puts `portreeve.exe` in `%LOCALAPPDATA%\Programs\Portreeve` and adds it to the Start menu.

### Downloading the program instead

The Windows program is not signed, so a copy downloaded in a browser shows a SmartScreen
warning. Choose More info, then Run anyway.

Colima does not run on Windows, and remote engines can be reached over `tcp://` but not yet
`ssh://`. See [Engines](/docs/engines#windows).

## After installing

Portreeve looks for a running engine on its own; see [Engines](/docs/engines). To look around
without your own containers, start the [demo engine](/docs/demo-engine).
