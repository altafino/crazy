//! The real Godot test: create a Godot game from the bundled template, build it with the real
//! Godot and its export templates into an AppImage, test-launch it, install and uninstall it,
//! and export it for Linux and Windows.
//!
//! It only runs with `STUDIO_GODOT_E2E=1`, because it needs Godot 4.3+, its export templates
//! (Linux and Windows) and squashfs-tools. Like the real Tauri build test, every Studio path is
//! under one `TempDir` and `gio launch` is never called.
use std::fs;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::export::ExportTarget;
use super::*;
use crate::domain::{NewProjectRequest, ProjectKind};
use crate::persistence::{Db, Smoke};
use crate::services::agents::claude::ClaudeAdapter;
use crate::services::diagnostics::{DiagnosticsService, DoctorReport};
use crate::services::git::GitRunner;
use crate::services::install::{InstallState, Installer, XdgLauncher};
use crate::services::jobs::JobSupervisor;
use crate::services::projects::{GitCmd, ProjectService};

const TIMEOUT: Duration = Duration::from_secs(15 * 60);

struct RealToolchain(Arc<DiagnosticsService>);

impl Toolchain for RealToolchain {
    fn doctor_report(
        &self,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = DoctorReport> + Send + '_>> {
        Box::pin(async move { self.0.run(&HashMap::new(), force).await })
    }

    fn spawn_env(&self) -> Vec<(String, String)> {
        self.0.spawn_env()
    }

    fn resolve_binary(&self, tool: &str) -> Option<std::path::PathBuf> {
        self.0.resolve_binary(tool, None)
    }
}

fn log_tail(svc: &BuildService, project_id: &str) -> String {
    let lines = svc
        .log_tail(project_id, None)
        .ok()
        .flatten()
        .map(|t| t.lines)
        .unwrap_or_default();
    let from = lines.len().saturating_sub(60);
    lines[from..].join("\n")
}

async fn finished(svc: &BuildService, project_id: &str) -> BuildStatus {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Ok(Some(s)) = svc.status(project_id)
            && !s.live
        {
            return s;
        }
        assert!(
            Instant::now() < deadline,
            "still running after {TIMEOUT:?}\n{}",
            log_tail(svc, project_id)
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_godot_create_build_install_export() {
    if std::env::var("STUDIO_GODOT_E2E").as_deref() != Ok("1") {
        eprintln!("real Godot test skipped (set STUDIO_GODOT_E2E=1)");
        return;
    }
    let t0 = Instant::now();
    let tmp = TempDir::new().unwrap();
    let paths = StudioPaths {
        data_dir: tmp.path().join("data"),
        config_dir: tmp.path().join("config"),
        cache_dir: tmp.path().join("cache"),
        default_projects_dir: tmp.path().join("projects"),
        applications_dir: tmp.path().join("applications"),
    };
    let db = Arc::new(Db::open_in_memory().unwrap());
    let doctor = Arc::new(DiagnosticsService::new());

    // 1. Create, the way the app does.
    let parent = tmp.path().join("projects");
    fs::create_dir_all(&parent).unwrap();
    let projects = ProjectService::new(
        db.clone(),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../templates/tauri-vue"),
        paths.data_dir.clone(),
        GitCmd {
            program: "git".into(),
            env: crate::platform::process_env(),
        },
    );
    let summary = projects
        .create(&NewProjectRequest {
            name: "Real \"Godot\" Game".into(),
            slug: Some("real-godot-game".into()),
            parent_dir: parent.canonicalize().unwrap().display().to_string(),
            identifier: None,
            init_git: true,
            kind: ProjectKind::GodotGame,
            database: false,
            create_github: None,
            icon: None,
        })
        .unwrap();
    let project = db.get_project(&summary.id).unwrap().unwrap();
    let dir = Path::new(&project.workspace_path).to_owned();
    assert!(dir.join("project.godot").is_file());

    let tool_env = doctor.spawn_env();
    let program = doctor
        .resolve_binary("git", None)
        .unwrap_or_else(|| "git".into());
    let checkpoints = Arc::new(CheckpointStore {
        program: program.clone(),
        env: tool_env.clone(),
    });
    let snapshots = Arc::new(SnapshotStore::new(
        &paths.data_dir,
        GitRunner {
            program,
            env: tool_env,
        },
    ));
    let sup = JobSupervisor::new(
        db.clone(),
        snapshots.clone(),
        checkpoints.clone(),
        ClaudeAdapter::default(),
        paths.data_dir.clone(),
    );
    let svc = BuildService::new(BuildDeps {
        db: db.clone(),
        slots: sup.slots(),
        toolchain: Arc::new(RealToolchain(doctor.clone())),
        adapter: Arc::new(ByTemplate {
            tauri: TauriAppImageAdapter,
            godot: GodotAppImageAdapter,
        }),
        snapshots,
        checkpoints,
        paths: paths.clone(),
        smoke_after: SMOKE_AFTER,
    });

    // 2. Build: import, Linux export, AppImage, test launch.
    svc.start(&project, "1.0.0".into(), None, None).unwrap();
    let status = finished(&svc, &project.id).await;
    assert_eq!(
        status.state,
        JobState::Succeeded,
        "{:?} {:?}\n{}",
        status.error_kind,
        status.error_message,
        log_tail(&svc, &project.id)
    );
    let release_id = status.release_id.clone().unwrap();
    let release = db.get_release(&release_id).unwrap().unwrap();
    assert_eq!(release.product_name, "Real \"Godot\" Game");
    assert_eq!(release.main_binary_name, "real-godot-game");
    assert!(
        matches!(release.smoke, Smoke::Passed | Smoke::Unverified),
        "{:?} {:?}\n{}",
        release.smoke,
        release.smoke_detail,
        log_tail(&svc, &project.id)
    );
    let layout = AppLayout::new(&paths, &project.id);
    let app = layout.release_appimage("1.0.0");
    let out = Command::new(&app)
        .arg("--appimage-offset")
        .output()
        .expect("the AppImage runs");
    assert!(
        out.status.success(),
        "the runtime answers --appimage-offset"
    );

    // 3. Install and uninstall into the temp data home.
    let desktop = layout.desktop_file().to_owned();
    assert!(desktop.starts_with(tmp.path()) && layout.root().starts_with(tmp.path()));
    let gio = doctor
        .resolve_binary("gio", None)
        .unwrap_or_else(|| "gio".into());
    let installer = Installer::new(paths.clone(), db.clone(), Arc::new(XdgLauncher::new(gio)));
    let act = installer.activate(&project.id, &release_id).await.unwrap();
    assert!(matches!(act.state, InstallState::Installed { .. }));
    let validate = Command::new("desktop-file-validate")
        .arg(&desktop)
        .output()
        .expect("desktop-file-validate");
    assert!(
        validate.status.success(),
        "{}",
        String::from_utf8_lossy(&validate.stdout)
    );
    installer.uninstall(&project.id).await.unwrap();
    assert!(!desktop.exists());

    // 4. Export for both systems, on the host.
    svc.start_export(
        &project,
        &release_id,
        vec![ExportTarget::Linux, ExportTarget::Windows],
        false,
    )
    .await
    .unwrap();
    let exported = finished(&svc, &project.id).await;
    assert_eq!(
        exported.state,
        JobState::Succeeded,
        "{:?}\n{}",
        exported.error_message,
        log_tail(&svc, &project.id)
    );
    let exports = layout.release_dir("1.0.0").join("exports");
    let exe = exports.join("windows/real-godot-game-1.0.0-windows-x86_64.exe");
    assert!(fs::read(&exe).unwrap().starts_with(b"MZ"));
    assert!(
        fs::read_dir(exports.join("linux"))
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".AppImage"))
    );
    eprintln!("real Godot test: {:?}", t0.elapsed());
}
