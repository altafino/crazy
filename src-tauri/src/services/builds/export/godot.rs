//! Godot exports run on the host, with no Docker and no Windows license: Godot's own export
//! templates make both systems' files. Linux gets the same AppImage as a release build; Windows
//! gets a portable `.exe` with the game's data embedded (no installer).
//!
//! Like Tauri exports they build the release's saved source, never the live project folder, and
//! stamp the release's version into its `project.godot` first.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use tokio::sync::watch;

use super::job::{ExportReq, Stop, place_export};
use super::{ExportResult, ExportTarget};
use crate::platform::paths::AppLayout;
use crate::services::builds::adapter::{BuildCtx, BuildFailure};
use crate::services::builds::godot::{
    self, GodotApp, GodotAppImageAdapter, godot_app, godot_binary, prepare_build_dir,
};
use crate::services::builds::{BuildPhase, Inner, Run, RunOut};
use crate::services::projects::godot::{LINUX_PRESET, PROJECT_FILE, WINDOWS_PRESET, set_cfg_value};

/// The Windows file's name: `<bin>-<version>-windows-x86_64.exe` (not `-setup.exe`, which is an
/// installer).
pub(super) fn windows_exe_name(binary: &str, version: &str) -> String {
    format!("{binary}-{version}-windows-x86_64.exe")
}

/// Sets `config/version` in the saved source, so the files carry the release's version.
fn stamp_version(src: &Path, version: &str) -> std::io::Result<()> {
    let file = src.join(PROJECT_FILE);
    let text = fs::read_to_string(&file)?;
    fs::write(
        &file,
        set_cfg_value(&text, "application", "config/version", version),
    )
}

impl Inner {
    /// The export of a Godot game, from its extracted source in `src`. A target that fails goes
    /// into `results` and the next one still runs.
    pub(super) async fn godot_export_pipeline(
        self: &Arc<Self>,
        run: &Run,
        req: &ExportReq,
        src: &Path,
        cancel: &mut watch::Receiver<bool>,
        results: &mut Vec<ExportResult>,
    ) -> Result<(), Stop> {
        let d = &self.deps;
        let version = req.release.version.as_str();
        let app = godot_app(src).ok_or_else(|| {
            Stop::Failed("Could not read project.godot in the saved source".into())
        })?;
        stamp_version(src, version).map_err(|e| {
            Stop::Failed(format!("Could not set the version in project.godot: {e}"))
        })?;
        let godot = godot_binary(d.toolchain.as_ref());
        let env = d.toolchain.spawn_env();
        let out = RunOut { svc: self, run };

        self.set_phase(run, BuildPhase::Installing);
        if let Err(f) = godot::import(&godot, src, &env, &out, cancel).await {
            return Err(stop_of(f, "Importing the project failed"));
        }

        for &target in &req.targets {
            if *cancel.borrow() {
                return Err(Stop::Cancelled);
            }
            let built = match target {
                ExportTarget::Linux => {
                    self.set_phase(run, BuildPhase::ExportLinux);
                    self.godot_linux(&app, &godot, src, version, &env, &out, cancel)
                        .await
                }
                ExportTarget::Windows => {
                    self.set_phase(run, BuildPhase::ExportWindows);
                    godot_windows(&app, &godot, src, version, &env, &out, cancel).await
                }
            };
            let file = match built {
                Ok(f) => f,
                Err(f) if f.kind == crate::services::builds::adapter::FailureKind::Cancelled => {
                    return Err(Stop::Cancelled);
                }
                Err(f) => {
                    results.push(ExportResult {
                        target,
                        ok: false,
                        message: Some(f.message),
                    });
                    continue;
                }
            };
            let (db, release, job_id) = (d.db.clone(), req.release.clone(), run.job_id.clone());
            let release_dir =
                AppLayout::new(&d.paths, &req.project.id).release_dir(&req.release.version);
            let placed = tokio::task::spawn_blocking(move || {
                place_export(&db, &release, &release_dir, &job_id, target, &[file])
            })
            .await;
            results.push(match placed {
                Ok(Ok(())) => ExportResult {
                    target,
                    ok: true,
                    message: None,
                },
                Ok(Err(m)) => ExportResult {
                    target,
                    ok: false,
                    message: Some(m),
                },
                Err(e) => ExportResult {
                    target,
                    ok: false,
                    message: Some(e.to_string()),
                },
            });
        }
        Ok(())
    }

    /// The Linux preset into an AppDir, packed into an AppImage (as a release build does).
    #[allow(clippy::too_many_arguments)]
    async fn godot_linux(
        &self,
        app: &GodotApp,
        godot: &Path,
        src: &Path,
        version: &str,
        env: &[(String, String)],
        out: &RunOut<'_>,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<std::path::PathBuf, BuildFailure> {
        let out_dir = prepare_build_dir(src, "linux").map_err(io_failure)?;
        let appdir = out_dir.join("AppDir");
        let exe = appdir.join("usr/bin").join(&app.binary);
        fs::create_dir_all(exe.parent().unwrap_or(&appdir)).map_err(io_failure)?;
        godot::export(godot, src, LINUX_PRESET, &exe, b"\x7fELF", env, out, cancel).await?;
        let mut ctx = BuildCtx {
            template: crate::domain::TemplateId::Godot,
            project_dir: src,
            version,
            toolchain: self.deps.toolchain.as_ref(),
            out,
            cancel,
        };
        GodotAppImageAdapter::package(&mut ctx, app, &appdir, &out_dir, version, env).await
    }
}

/// The Windows preset straight to a portable `.exe` (a PE file: `MZ`).
async fn godot_windows(
    app: &GodotApp,
    godot: &Path,
    src: &Path,
    version: &str,
    env: &[(String, String)],
    out: &RunOut<'_>,
    cancel: &mut watch::Receiver<bool>,
) -> Result<std::path::PathBuf, BuildFailure> {
    let out_dir = prepare_build_dir(src, "windows").map_err(io_failure)?;
    let exe = out_dir.join(windows_exe_name(&app.binary, version));
    godot::export(godot, src, WINDOWS_PRESET, &exe, b"MZ", env, out, cancel).await?;
    Ok(exe)
}

fn io_failure(e: std::io::Error) -> BuildFailure {
    BuildFailure::new(
        crate::services::builds::adapter::FailureKind::BuildFailed,
        format!("Could not prepare the export folder: {e}"),
    )
}

fn stop_of(f: BuildFailure, what: &str) -> Stop {
    if f.kind == crate::services::builds::adapter::FailureKind::Cancelled {
        Stop::Cancelled
    } else {
        Stop::Failed(format!("{what}: {}", f.message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_file_is_not_an_installer() {
        let name = windows_exe_name("space-game", "1.2.0");
        assert_eq!(name, "space-game-1.2.0-windows-x86_64.exe");
        assert!(!name.ends_with("-setup.exe"));
    }

    #[test]
    fn the_version_is_stamped_into_project_godot() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(
            dir.path().join(PROJECT_FILE),
            "[application]\n\nconfig/name=\"G\"\nconfig/version=\"0.1.0\"\n",
        )
        .unwrap();
        stamp_version(dir.path(), "2.0.1").unwrap();
        let cfg = crate::services::projects::godot::read_project_godot(dir.path()).unwrap();
        assert_eq!(cfg.version.as_deref(), Some("2.0.1"));
    }
}
