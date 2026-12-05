//! Tracked tools: resolution (override > shell PATH > GUI PATH) and probing.
use super::{
    ToolSource, ToolState, ToolStatus,
    spawn::{RunError, run_capped},
};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) enum Probe {
    /// Run `binary args...`; a non-zero exit is a misconfiguration.
    Command {
        binary: &'static str,
        args: &'static [&'static str],
    },
    /// Like `Command`, but a non-zero exit means "not installed" (pkg-config module lookup).
    Query {
        binary: &'static str,
        args: &'static [&'static str],
    },
    /// A shared library must exist in one of the system lib dirs.
    Library { file: &'static str },
}

pub(super) struct ToolSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    pub probe: Probe,
}

const fn cmd(binary: &'static str) -> Probe {
    Probe::Command {
        binary,
        args: &["--version"],
    }
}

const RUSTUP: &str = "Install Rust with rustup (https://rustup.rs)";

pub(super) const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        id: "git",
        name: "Git",
        hint: "sudo pacman -S git",
        probe: cmd("git"),
    },
    ToolSpec {
        id: "cargo",
        name: "Cargo",
        hint: RUSTUP,
        probe: cmd("cargo"),
    },
    ToolSpec {
        id: "rustc",
        name: "Rust compiler",
        hint: RUSTUP,
        probe: cmd("rustc"),
    },
    ToolSpec {
        id: "node",
        name: "Node.js",
        hint: "sudo pacman -S nodejs",
        probe: cmd("node"),
    },
    ToolSpec {
        id: "pnpm",
        name: "pnpm",
        hint: "sudo pacman -S pnpm",
        probe: cmd("pnpm"),
    },
    ToolSpec {
        id: "cargo-tauri",
        name: "Tauri CLI",
        hint: "cargo install tauri-cli (or sudo pacman -S tauri-cli)",
        probe: cmd("cargo-tauri"),
    },
    ToolSpec {
        id: "claude",
        name: "Claude Code",
        hint: "Install Claude Code (https://claude.com/claude-code)",
        probe: cmd("claude"),
    },
    ToolSpec {
        id: "gh",
        name: "GitHub CLI",
        hint: "sudo pacman -S github-cli",
        probe: cmd("gh"),
    },
    ToolSpec {
        // Optional: only needed to attach Word files to a chat prompt. Missing is not an error.
        id: "pandoc",
        name: "pandoc (optional, Word attachments)",
        hint: "sudo pacman -S pandoc (optional: lets you attach Word files)",
        probe: cmd("pandoc"),
    },
    ToolSpec {
        id: "webkit2gtk",
        name: "WebKitGTK 4.1",
        hint: "sudo pacman -S webkit2gtk-4.1",
        probe: Probe::Query {
            binary: "pkg-config",
            args: &["--modversion", "webkit2gtk-4.1"],
        },
    },
    ToolSpec {
        // Newer Tauri bundlers shell out to it while packaging an AppImage (M4).
        id: "xdg-open",
        name: "xdg-open",
        hint: "sudo pacman -S xdg-utils",
        probe: cmd("xdg-open"),
    },
    ToolSpec {
        id: "libfuse2",
        name: "libfuse2 (AppImage)",
        hint: "sudo pacman -S fuse2",
        probe: Probe::Library {
            file: "libfuse.so.2",
        },
    },
    ToolSpec {
        // Optional: only Godot games need it (preview, builds, exports).
        id: GODOT,
        name: "Godot 4 (optional, Godot games)",
        hint: "sudo pacman -S godot (optional: for Godot games; 4.3 or newer)",
        probe: cmd("godot"),
    },
    ToolSpec {
        // Optional: packs a Godot game's Linux export into an AppImage.
        id: "mksquashfs",
        name: "squashfs-tools (optional, Godot games)",
        hint: "sudo pacman -S squashfs-tools (optional: for Godot game releases)",
        probe: Probe::Command {
            binary: "mksquashfs",
            args: &["-version"],
        },
    },
];

pub(crate) const GODOT: &str = "godot";
/// The derived row for Godot's export templates (no binary to probe).
pub(crate) const GODOT_TEMPLATES: &str = "godot-templates";
const GODOT_TEMPLATES_NAME: &str = "Godot export templates (optional, Godot games)";
/// The template Studio's Linux release builds need, and the Windows export's.
pub(crate) const GODOT_LINUX_TEMPLATE: &str = "linux_release.x86_64";
pub(crate) const GODOT_WINDOWS_TEMPLATE: &str = "windows_release_x86_64.exe";

/// Godot names its export templates folder after its version without the build suffix:
/// `4.3.stable.arch_linux` -> `4.3.stable`, `4.3.1.stable.mono.official.x` -> `4.3.1.stable.mono`.
pub(crate) fn godot_templates_version(version_line: &str) -> Option<String> {
    let mut parts = version_line.trim().split('.');
    let mut out: Vec<&str> = Vec::new();
    for p in parts.by_ref() {
        if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
            out.push(p);
        } else {
            if out.len() < 2 || p.is_empty() {
                return None;
            }
            out.push(p);
            break;
        }
    }
    if out.len() < 3 {
        return None;
    }
    if parts.next() == Some("mono") {
        out.push("mono");
    }
    Some(out.join("."))
}

/// Folders Godot keeps export templates in: the data folder, and the Flatpak's.
pub(crate) fn godot_templates_roots(env: &[(String, String)]) -> Vec<PathBuf> {
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| PathBuf::from(v))
    };
    let home = get("HOME");
    let data = get("XDG_DATA_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
    let mut roots: Vec<PathBuf> = data
        .into_iter()
        .map(|d| d.join("godot/export_templates"))
        .collect();
    if let Some(h) = home {
        roots.push(h.join(".var/app/org.godotengine.Godot/data/godot/export_templates"));
    }
    roots
}

/// The export templates folder for this Godot, when it has the Linux template.
pub(crate) fn godot_templates_dir(
    godot_version: &str,
    env: &[(String, String)],
) -> Option<PathBuf> {
    let v = godot_templates_version(godot_version)?;
    godot_templates_roots(env)
        .into_iter()
        .map(|r| r.join(&v))
        .find(|d| d.join(GODOT_LINUX_TEMPLATE).is_file())
}

/// The `godot-templates` row, from the `godot` row: installed when the Linux template for this
/// Godot version is there (Windows exports check for theirs).
pub(super) fn godot_templates(godot: Option<&ToolStatus>, env: &[(String, String)]) -> ToolStatus {
    let row = |state| ToolStatus {
        id: GODOT_TEMPLATES.into(),
        name: GODOT_TEMPLATES_NAME.into(),
        state,
    };
    let version = match godot.map(|g| &g.state) {
        Some(ToolState::Installed { version, .. }) => version.clone(),
        _ => {
            return row(ToolState::Missing {
                hint: "Install Godot 4 first (optional: for Godot games)".into(),
            });
        }
    };
    let Some(v) = godot_templates_version(&version) else {
        return row(ToolState::Misconfigured {
            path: None,
            reason: format!("can't tell the export templates version from Godot's \"{version}\""),
        });
    };
    let get_hint = format!(
        "In the Godot editor: Editor > Manage Export Templates > Download and Install (templates {v})"
    );
    match godot_templates_dir(&version, env) {
        None => row(ToolState::Missing { hint: get_hint }),
        Some(dir) => {
            let windows = dir.join(GODOT_WINDOWS_TEMPLATE).is_file();
            row(ToolState::Installed {
                version: if windows {
                    v
                } else {
                    format!("{v} (Linux only)")
                },
                path: dir.display().to_string(),
                source: ToolSource::System,
            })
        }
    }
}

const LIB_DIRS: &[&str] = &["/usr/lib", "/usr/lib64"];

fn is_executable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(crate) fn find_in_path(name: &str, path: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

fn status(spec: &ToolSpec, state: ToolState) -> ToolStatus {
    ToolStatus {
        id: spec.id.into(),
        name: spec.name.into(),
        state,
    }
}

fn missing(spec: &ToolSpec) -> ToolStatus {
    status(
        spec,
        ToolState::Missing {
            hint: spec.hint.into(),
        },
    )
}

fn misconfigured(spec: &ToolSpec, path: &Path, reason: String) -> ToolStatus {
    status(
        spec,
        ToolState::Misconfigured {
            path: Some(path.display().to_string()),
            reason,
        },
    )
}

pub(super) async fn check(
    spec: &ToolSpec,
    override_path: Option<&str>,
    shell_path: Option<&str>,
    gui_path: &str,
    env: &[(String, String)],
    timeout: Duration,
) -> ToolStatus {
    let (binary, args, query) = match &spec.probe {
        Probe::Library { file } => {
            let found = LIB_DIRS
                .iter()
                .map(|d| Path::new(d).join(file))
                .find(|p| p.exists());
            return match found {
                Some(p) => status(
                    spec,
                    ToolState::Installed {
                        version: String::new(),
                        path: p.display().to_string(),
                        source: ToolSource::System,
                    },
                ),
                None => missing(spec),
            };
        }
        Probe::Command { binary, args } => (*binary, *args, false),
        Probe::Query { binary, args } => (*binary, *args, true),
    };

    let (path, source) = if let Some(o) = override_path {
        let p = PathBuf::from(o);
        if !is_executable(&p) {
            return misconfigured(
                spec,
                &p,
                "override path is missing or not executable".into(),
            );
        }
        (p, ToolSource::Override)
    } else if let Some(p) = shell_path.and_then(|sp| find_in_path(binary, sp)) {
        (p, ToolSource::ShellPath)
    } else if let Some(p) = find_in_path(binary, gui_path) {
        (p, ToolSource::GuiPath)
    } else {
        return missing(spec);
    };

    match run_capped(&path, args, env, timeout).await {
        Err(RunError::TimedOut(_)) => misconfigured(
            spec,
            &path,
            format!("probe timed out after {}s", timeout.as_secs_f32()),
        ),
        Err(e) => misconfigured(spec, &path, e.to_string()),
        Ok(out) if !out.status.success() && query => missing(spec),
        Ok(out) if !out.status.success() => {
            let detail = first_line(&out.stderr);
            misconfigured(spec, &path, format!("exited with {}: {detail}", out.status))
        }
        Ok(out) => {
            let version = Some(first_line(&out.stdout))
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| first_line(&out.stderr));
            status(
                spec,
                ToolState::Installed {
                    version,
                    path: path.display().to_string(),
                    source,
                },
            )
        }
    }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}
