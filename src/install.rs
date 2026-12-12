//! Setting up Colima, which runs Docker Engine inside a small Linux VM.
//!
//! macOS: installed through Homebrew.
//! Linux: through Homebrew when present; otherwise the official release
//! binaries of Colima and Lima are placed in `~/.local`, with no root needed.
//! QEMU, which Colima needs on Linux, must come from the distribution.
//! Windows: Colima does not run there, and the app does not offer any of this.

use anyhow::{Result, bail};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

const LINUX: bool = cfg!(target_os = "linux");

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

/// Where tools may live. Apps started from a launcher get a bare PATH.
fn bin_dirs() -> Vec<PathBuf> {
    let h = home();
    let mut dirs: Vec<PathBuf> = vec![
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/home/linuxbrew/.linuxbrew/bin".into(),
        h.join(".linuxbrew/bin"),
        h.join(".local/bin"),
        h.join(".rd/bin"),
        h.join(".docker/bin"),
        "/usr/bin".into(),
        "/bin".into(),
        "/usr/sbin".into(),
        "/sbin".into(),
    ];
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

pub(crate) fn find(name: &str) -> Option<PathBuf> {
    bin_dirs()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.exists())
}

pub(crate) fn path_env() -> String {
    std::env::join_paths(bin_dirs())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Colima's and Lima's names for this machine's CPU.
fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "aarch64",
        _ => "x86_64",
    }
}

fn qemu() -> String {
    format!("qemu-system-{}", arch())
}

/// The command that installs QEMU on this distribution, for the user to run.
fn qemu_hint() -> String {
    let package = if find("apt-get").is_some() {
        "sudo apt install qemu-system"
    } else if find("dnf").is_some() {
        "sudo dnf install qemu-system-x86 qemu-system-aarch64 qemu-img"
    } else if find("pacman").is_some() {
        "sudo pacman -S qemu-full"
    } else if find("zypper").is_some() {
        "sudo zypper install qemu"
    } else {
        "install QEMU with your package manager"
    };
    package.to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Install Colima with Homebrew, then start it.
    Install,
    /// Linux without Homebrew: download the release binaries into ~/.local, then start.
    InstallBinaries,
    /// Colima is installed; it only needs starting.
    Start,
    /// macOS without Homebrew: nothing can be installed automatically.
    NeedsHomebrew,
    /// Linux without QEMU: the user has to install it first (needs root).
    NeedsQemu,
}

pub fn plan() -> Plan {
    if find("colima").is_some() {
        Plan::Start
    } else if find("brew").is_some() {
        Plan::Install
    } else if !LINUX {
        Plan::NeedsHomebrew
    } else if find(&qemu()).is_none() {
        Plan::NeedsQemu
    } else {
        Plan::InstallBinaries
    }
}

/// What the user has to do themselves before `plan` can proceed, if anything.
pub fn blocker(plan: Plan) -> Option<String> {
    match plan {
        Plan::NeedsHomebrew => {
            Some("Homebrew is required — install it from https://brew.sh".into())
        }
        Plan::NeedsQemu => Some(format!(
            "Colima needs QEMU, which requires administrator rights to install. Run: {}",
            qemu_hint()
        )),
        _ => None,
    }
}

const COLIMA_START: &[&str] = &["start", "--activate=false"];

/// Shell script that fetches Colima and Lima into ~/.local without root.
fn binaries_script() -> String {
    let arch = arch();
    format!(
        r#"set -eu
mkdir -p "$HOME/.local/bin"
echo "Downloading Colima…"
curl -fsSL -o "$HOME/.local/bin/colima" "https://github.com/abiosoft/colima/releases/latest/download/colima-Linux-{arch}"
chmod +x "$HOME/.local/bin/colima"
if ! command -v limactl >/dev/null 2>&1; then
  echo "Looking up the latest Lima release…"
  version=$(curl -fsSL https://api.github.com/repos/lima-vm/lima/releases/latest | sed -n 's/.*"tag_name": *"v\([^"]*\)".*/\1/p' | head -n 1)
  [ -n "$version" ] || {{ echo "could not determine the latest Lima version" >&2; exit 1; }}
  echo "Downloading Lima $version…"
  curl -fsSL "https://github.com/lima-vm/lima/releases/download/v$version/lima-$version-Linux-{arch}.tar.gz" | tar -xz -C "$HOME/.local"
fi
echo "Installed into $HOME/.local/bin"
"#
    )
}

/// The commands `run` will execute, for showing to the user beforehand.
pub fn commands(plan: Plan) -> Vec<String> {
    let start = format!("colima {}", COLIMA_START.join(" "));
    match plan {
        Plan::Install => vec![
            if find("docker").is_some() {
                "brew install colima".to_string()
            } else {
                "brew install colima docker".to_string()
            },
            start,
        ],
        Plan::InstallBinaries => vec![
            "download colima and lima from their GitHub releases into ~/.local".to_string(),
            start,
        ],
        Plan::Start => vec![start],
        Plan::NeedsHomebrew | Plan::NeedsQemu => Vec::new(),
    }
}

async fn step(
    program: PathBuf,
    args: &[&str],
    shown: &str,
    out: &async_channel::Sender<String>,
) -> Result<()> {
    let _ = out.send(format!("$ {shown}")).await;
    let mut child = Command::new(&program)
        .args(args)
        .env("PATH", path_env())
        .env("NONINTERACTIVE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = BufReader::new(child.stdout.take().expect("piped")).lines();
    let stderr = BufReader::new(child.stderr.take().expect("piped")).lines();
    let pump_out = {
        let out = out.clone();
        let mut lines = stdout;
        async move {
            while let Ok(Some(line)) = lines.next_line().await {
                let line = crate::util::clean_line(&line);
                if !line.trim().is_empty() {
                    let _ = out.send(line).await;
                }
            }
        }
    };
    let pump_err = {
        let out = out.clone();
        let mut lines = stderr;
        async move {
            while let Ok(Some(line)) = lines.next_line().await {
                let line = crate::util::clean_line(&line);
                if !line.trim().is_empty() {
                    let _ = out.send(line).await;
                }
            }
        }
    };
    let (_, _, status) = tokio::join!(pump_out, pump_err, child.wait());
    let status = status?;
    if !status.success() {
        bail!("`{shown}` failed ({status})");
    }
    Ok(())
}

/// Installs (if needed) and starts Colima, streaming output to `out`.
pub async fn run(plan: Plan, out: async_channel::Sender<String>) -> Result<()> {
    if let Some(reason) = blocker(plan) {
        bail!(reason);
    }
    match plan {
        Plan::Install => {
            let Some(brew) = find("brew") else {
                bail!("Homebrew not found");
            };
            let mut args = vec!["install", "colima"];
            if find("docker").is_none() {
                args.push("docker");
            }
            let shown = format!("brew {}", args.join(" "));
            step(brew, &args, &shown, &out).await?;
        }
        Plan::InstallBinaries => {
            for tool in ["curl", "tar"] {
                if find(tool).is_none() {
                    bail!("`{tool}` is needed to download Colima");
                }
            }
            let script = binaries_script();
            step(
                "/bin/sh".into(),
                &["-c", &script],
                "download colima and lima into ~/.local",
                &out,
            )
            .await?;
        }
        _ => {}
    }
    let Some(colima) = find("colima") else {
        bail!("colima was not found after installing");
    };
    // --activate=false leaves the user's current `docker` CLI context alone.
    let shown = format!("colima {}", COLIMA_START.join(" "));
    step(colima, COLIMA_START, &shown, &out).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn binaries_script_is_valid_shell() {
        let script = binaries_script();
        let ok = std::process::Command::new("/bin/sh")
            .args(["-n", "-c", &script])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "script does not parse:\n{script}");
        assert!(script.contains(&format!("colima-Linux-{}", arch())));
    }
}
