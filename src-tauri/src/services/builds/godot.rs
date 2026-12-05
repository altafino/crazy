//! Godot games (template `godot`): Godot's Linux export packed into a type-2 AppImage, so a Godot
//! release is stored, test-launched, installed and rolled back like a Tauri one.
//!
//! The AppImage is the cached AppImage runtime (the one Tauri builds use, see
//! `adapter::runtime_cache`) followed by a squashfs of this AppDir:
//!
//! ```text
//! AppRun -> usr/bin/<bin>        the export, with the game's .pck embedded
//! <bin>.desktop, <bin>.png, .DirIcon
//! usr/share/icons/hicolor/256x256/apps/<bin>.png
//! ```

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use super::BuildPhase;
use super::adapter::{
    BuildAdapter, BuildCtx, BuildFailure, BuildFuture, BuildOutput, BuiltApp, FailureKind,
    runtime_cache,
};
use crate::domain::{ProjectMeta, TemplateId};
use crate::security;
use crate::services::diagnostics::tools::GODOT;
use crate::services::jobs::proc::{LineSink, ProcEnd, ProcSpec, run_proc};
use crate::services::preview::Toolchain;
use crate::services::preview::phase::clean_line;
use crate::services::projects::godot::{LINUX_PRESET, read_project_godot};

const STOP_GRACE: Duration = Duration::from_secs(3);
/// Where builds put their files, inside the project (ignored by git and by Godot).
pub(crate) const BUILD_DIR: &str = "build";
const RUNTIME_URL: &str = "https://github.com/AppImage/type2-runtime/releases/download/continuous";
pub(crate) const NO_TEMPLATES: &str = "Godot's export templates for this Godot version are missing. In the Godot editor: Editor > Manage Export Templates > Download and Install.";

/// What a release records about a Godot game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GodotApp {
    /// `config/name`, else the project's name.
    pub product_name: String,
    /// The executable's name (from the slug): the AppImage's, the window class's.
    pub binary: String,
    /// `config/version`.
    pub version: Option<String>,
}

/// `None` without a readable project.godot.
pub(crate) fn godot_app(dir: &Path) -> Option<GodotApp> {
    let cfg = read_project_godot(dir)?;
    let meta = ProjectMeta::read(dir).ok().flatten();
    let slug = meta.as_ref().map_or("game", |m| m.slug.as_str());
    let product_name = cfg
        .name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| meta.as_ref().map(|m| m.name.clone()))
        .unwrap_or_else(|| slug.to_owned());
    Some(GodotApp {
        product_name,
        binary: security::cargo_name(slug),
        version: cfg.version,
    })
}

/// Runs the Tauri adapter for Tauri projects and the Godot one for Godot games.
pub(crate) struct ByTemplate<T, G> {
    pub tauri: T,
    pub godot: G,
}

impl<T: BuildAdapter, G: BuildAdapter> BuildAdapter for ByTemplate<T, G> {
    fn build<'a>(&'a self, ctx: BuildCtx<'a>) -> BuildFuture<'a> {
        if ctx.template == TemplateId::Godot {
            self.godot.build(ctx)
        } else {
            self.tauri.build(ctx)
        }
    }
}

/// Forwards lines to the build output and remembers Godot's first error line.
struct GodotSink<'a> {
    out: &'a dyn BuildOutput,
    first_error: Mutex<Option<String>>,
    no_templates: Mutex<bool>,
}

impl<'a> GodotSink<'a> {
    fn new(out: &'a dyn BuildOutput) -> Self {
        Self {
            out,
            first_error: Mutex::new(None),
            no_templates: Mutex::new(false),
        }
    }

    fn first_error(&self) -> Option<String> {
        self.first_error.lock().ok()?.clone()
    }

    fn no_templates(&self) -> bool {
        self.no_templates.lock().is_ok_and(|b| *b)
    }
}

impl LineSink for GodotSink<'_> {
    fn line(&self, raw: &str) {
        self.out.line(raw);
        let line = clean_line(raw);
        if line.contains("No export template found")
            && let Ok(mut b) = self.no_templates.lock()
        {
            *b = true;
        }
        let is_error = ["ERROR: ", "SCRIPT ERROR: ", "Parse Error: ", "USER ERROR: "]
            .iter()
            .any(|p| line.starts_with(p));
        if is_error
            && let Ok(mut e) = self.first_error.lock()
            && e.is_none()
        {
            *e = Some(line);
        }
    }

    fn flush(&self) {
        self.out.flush();
    }
}

async fn run(
    program: &Path,
    args: &[String],
    env: &[(String, String)],
    cwd: &Path,
    sink: &impl LineSink,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
) -> ProcEnd {
    run_proc(
        ProcSpec {
            program,
            args,
            env,
            cwd,
        },
        sink,
        cancel,
        STOP_GRACE,
    )
    .await
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// `godot --headless --path <dir> --import`: imports assets so the export has them.
pub(crate) async fn import(
    godot: &Path,
    dir: &Path,
    env: &[(String, String)],
    out: &dyn BuildOutput,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<(), BuildFailure> {
    let sink = GodotSink::new(out);
    let path = dir.display().to_string();
    match run(
        godot,
        &args(&["--headless", "--path", &path, "--import"]),
        env,
        dir,
        &sink,
        cancel,
    )
    .await
    {
        ProcEnd::Cancelled => Err(BuildFailure::cancelled()),
        ProcEnd::Exited(st) if st.success() => Ok(()),
        ProcEnd::Exited(_) | ProcEnd::SpawnFailed(_) => Err(BuildFailure::new(
            FailureKind::InstallFailed,
            sink.first_error().unwrap_or_else(|| {
                "Godot couldn't import the project. It needs Godot 4.3 or newer.".into()
            }),
        )),
    }
}

/// `godot --headless --path <dir> --export-release <preset> <file>`. Godot can exit 0 after a
/// failed export, so the file must exist and start with `magic`.
#[allow(clippy::too_many_arguments)] // two call sites; a struct would only rename them
pub(crate) async fn export(
    godot: &Path,
    dir: &Path,
    preset: &str,
    file: &Path,
    magic: &[u8],
    env: &[(String, String)],
    out: &dyn BuildOutput,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<(), BuildFailure> {
    let sink = GodotSink::new(out);
    let path = dir.display().to_string();
    let target = file.display().to_string();
    let ended = run(
        godot,
        &args(&[
            "--headless",
            "--path",
            &path,
            "--export-release",
            preset,
            &target,
        ]),
        env,
        dir,
        &sink,
        cancel,
    )
    .await;
    let why = || {
        if sink.no_templates() {
            NO_TEMPLATES.to_owned()
        } else {
            sink.first_error()
                .unwrap_or_else(|| format!("Godot's \"{preset}\" export failed (see the log)."))
        }
    };
    match ended {
        ProcEnd::Cancelled => return Err(BuildFailure::cancelled()),
        ProcEnd::SpawnFailed(e) => {
            return Err(BuildFailure::new(
                FailureKind::BuildFailed,
                format!("Could not start Godot: {e}"),
            ));
        }
        ProcEnd::Exited(st) if !st.success() => {
            return Err(BuildFailure {
                kind: FailureKind::BuildFailed,
                message: why(),
                exit_code: st.code(),
            });
        }
        ProcEnd::Exited(_) => {}
    }
    if !starts_with(file, magic) {
        return Err(BuildFailure::new(FailureKind::NoArtifact, why()));
    }
    Ok(())
}

fn starts_with(file: &Path, magic: &[u8]) -> bool {
    let mut head = vec![0u8; magic.len()];
    fs::File::open(file)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && head == magic
}

/// The `.desktop` file inside the AppImage (AppImage tools read it; Studio's installer writes
/// the menu entry itself).
fn desktop_file(app: &GodotApp, version: &str) -> String {
    let name: String = app
        .product_name
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={bin}\nIcon={bin}\nCategories=Game;\nTerminal=false\nX-AppImage-Version={version}\n",
        bin = app.binary
    )
}

/// Everything but the executable, which the export already put in `usr/bin/`.
pub(crate) fn write_appdir(
    appdir: &Path,
    app: &GodotApp,
    version: &str,
    icon: Option<&Path>,
) -> std::io::Result<()> {
    let bin = &app.binary;
    let apprun = appdir.join("AppRun");
    let _ = fs::remove_file(&apprun);
    symlink(format!("usr/bin/{bin}"), &apprun)?;
    fs::write(
        appdir.join(format!("{bin}.desktop")),
        desktop_file(app, version),
    )?;
    if let Some(icon) = icon {
        let png = format!("{bin}.png");
        fs::copy(icon, appdir.join(&png))?;
        let hicolor = appdir.join("usr/share/icons/hicolor/256x256/apps");
        fs::create_dir_all(&hicolor)?;
        fs::copy(icon, hicolor.join(&png))?;
        let dir_icon = appdir.join(".DirIcon");
        let _ = fs::remove_file(&dir_icon);
        symlink(&png, dir_icon)?;
    }
    Ok(())
}

/// `out` = the runtime, then the squashfs; written beside `out` and renamed into place.
pub(crate) fn concat_appimage(runtime: &Path, squashfs: &Path, out: &Path) -> std::io::Result<()> {
    let part = out.with_extension("AppImage.part");
    {
        let mut f = fs::File::create(&part)?;
        f.write_all(&fs::read(runtime)?)?;
        std::io::copy(&mut fs::File::open(squashfs)?, &mut f)?;
        f.sync_all()?;
    }
    fs::set_permissions(&part, fs::Permissions::from_mode(0o755))?;
    fs::rename(&part, out)
}

/// The cached runtime, downloaded into the cache first when there is none.
async fn runtime(
    ctx: &mut BuildCtx<'_>,
    env: &[(String, String)],
) -> Result<PathBuf, BuildFailure> {
    let no_runtime = |why: String| {
        BuildFailure::new(
            FailureKind::NoArtifact,
            format!("Could not get the AppImage runtime: {why}"),
        )
    };
    let path = runtime_cache(env).ok_or_else(|| no_runtime("no cache folder".into()))?;
    if path.metadata().is_ok_and(|m| m.len() > 0) {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| no_runtime(e.to_string()))?;
    }
    let part = path.with_extension("part");
    let curl = ctx
        .toolchain
        .resolve_binary("curl")
        .unwrap_or_else(|| "curl".into());
    let url = format!("{RUNTIME_URL}/runtime-{}", std::env::consts::ARCH);
    let target = part.display().to_string();
    let sink = GodotSink::new(ctx.out);
    let ended = run(
        &curl,
        &args(&["-fsSL", "--max-time", "60", "-o", &target, &url]),
        env,
        ctx.project_dir,
        &sink,
        ctx.cancel,
    )
    .await;
    match ended {
        ProcEnd::Cancelled => Err(BuildFailure::cancelled()),
        ProcEnd::Exited(st) if st.success() && part.metadata().is_ok_and(|m| m.len() > 0) => {
            fs::rename(&part, &path).map_err(|e| no_runtime(e.to_string()))?;
            Ok(path)
        }
        _ => {
            let _ = fs::remove_file(&part);
            Err(no_runtime(format!(
                "downloading {url} failed (is GitHub reachable?)"
            )))
        }
    }
}

/// `mksquashfs <appdir> <out>`, owned by root, zstd (the type-2 runtime reads it).
pub(crate) async fn squash(
    mksquashfs: &Path,
    appdir: &Path,
    out: &Path,
    env: &[(String, String)],
    sink: &impl LineSink,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<(), BuildFailure> {
    let _ = fs::remove_file(out);
    let (from, to) = (appdir.display().to_string(), out.display().to_string());
    let a = args(&[
        &from,
        &to,
        "-all-root",
        "-noappend",
        "-comp",
        "zstd",
        "-quiet",
    ]);
    match run(mksquashfs, &a, env, appdir, sink, cancel).await {
        ProcEnd::Cancelled => Err(BuildFailure::cancelled()),
        ProcEnd::Exited(st) if st.success() && out.is_file() => Ok(()),
        ProcEnd::SpawnFailed(e) => Err(BuildFailure::new(
            FailureKind::NoArtifact,
            format!("Could not start mksquashfs: {e}"),
        )),
        ProcEnd::Exited(_) => Err(BuildFailure::new(
            FailureKind::NoArtifact,
            "mksquashfs could not pack the AppImage (see the log)",
        )),
    }
}

/// Godot's Linux export plus the AppImage packing, in `<project>/build/linux/`.
pub(crate) struct GodotAppImageAdapter;

impl GodotAppImageAdapter {
    /// Packs an exported Linux game into `<out_dir>/<bin>-<version>-<arch>.AppImage`.
    pub(crate) async fn package(
        ctx: &mut BuildCtx<'_>,
        app: &GodotApp,
        appdir: &Path,
        out_dir: &Path,
        version: &str,
        env: &[(String, String)],
    ) -> Result<PathBuf, BuildFailure> {
        let failed = |e: std::io::Error| {
            BuildFailure::new(
                FailureKind::NoArtifact,
                format!("Could not prepare the AppImage folder: {e}"),
            )
        };
        let icon = crate::services::builds::store::find_icon(ctx.project_dir);
        write_appdir(appdir, app, version, icon.as_deref()).map_err(failed)?;
        let runtime = runtime(ctx, env).await?;
        let mksquashfs = ctx
            .toolchain
            .resolve_binary("mksquashfs")
            .unwrap_or_else(|| "mksquashfs".into());
        let squashfs = out_dir.join("app.squashfs");
        let sink = GodotSink::new(ctx.out);
        squash(&mksquashfs, appdir, &squashfs, env, &sink, ctx.cancel).await?;
        let artifact = out_dir.join(format!(
            "{}-{version}-{}.AppImage",
            app.binary,
            std::env::consts::ARCH
        ));
        concat_appimage(&runtime, &squashfs, &artifact).map_err(|e| {
            BuildFailure::new(
                FailureKind::NoArtifact,
                format!("Could not write the AppImage: {e}"),
            )
        })?;
        let _ = fs::remove_file(&squashfs);
        Ok(artifact)
    }

    async fn build_inner(&self, mut ctx: BuildCtx<'_>) -> Result<BuiltApp, BuildFailure> {
        let dir = ctx.project_dir;
        let app = godot_app(dir).ok_or_else(|| {
            BuildFailure::new(FailureKind::BuildFailed, "Could not read project.godot")
        })?;
        let godot = ctx
            .toolchain
            .resolve_binary(GODOT)
            .unwrap_or_else(|| GODOT.into());
        let env = ctx.toolchain.spawn_env();

        ctx.out.phase(BuildPhase::Installing);
        import(&godot, dir, &env, ctx.out, ctx.cancel).await?;

        ctx.out.phase(BuildPhase::Compiling);
        let out_dir = prepare_build_dir(dir, "linux").map_err(|e| {
            BuildFailure::new(
                FailureKind::BuildFailed,
                format!("Could not prepare {BUILD_DIR}/linux: {e}"),
            )
        })?;
        let appdir = out_dir.join("AppDir");
        let exe = appdir.join("usr/bin").join(&app.binary);
        fs::create_dir_all(exe.parent().unwrap_or(&appdir))
            .map_err(|e| BuildFailure::new(FailureKind::BuildFailed, e.to_string()))?;
        let version = ctx.version.to_owned();
        export(
            &godot,
            dir,
            LINUX_PRESET,
            &exe,
            b"\x7fELF",
            &env,
            ctx.out,
            ctx.cancel,
        )
        .await?;
        ctx.out.phase(BuildPhase::Packaging);
        let artifact = Self::package(&mut ctx, &app, &appdir, &out_dir, &version, &env).await?;
        Ok(BuiltApp { artifact })
    }
}

impl BuildAdapter for GodotAppImageAdapter {
    fn build<'a>(&'a self, ctx: BuildCtx<'a>) -> BuildFuture<'a> {
        Box::pin(self.build_inner(ctx))
    }
}

/// An empty `<dir>/build/<name>/`, with a `.gdignore` in `build/` so Godot never imports or
/// exports what is in it.
pub(crate) fn prepare_build_dir(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    let build = dir.join(BUILD_DIR);
    fs::create_dir_all(&build)?;
    fs::write(build.join(".gdignore"), "")?;
    let out = build.join(name);
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir_all(&out)?;
    Ok(out)
}

/// The tools a Godot release build needs (Doctor ids).
pub(crate) const BUILD_TOOLS: &[&str] = &[GODOT, "godot-templates", "mksquashfs"];

/// For `Toolchain` users that only need the binary.
pub(crate) fn godot_binary(tc: &dyn Toolchain) -> PathBuf {
    tc.resolve_binary(GODOT).unwrap_or_else(|| GODOT.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn godot_app_reads_name_version_and_slug() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("project.godot"),
            "[application]\nconfig/name=\"Cave Quest\"\nconfig/version=\"1.2.0\"\n",
        )
        .unwrap();
        ProjectMeta::new("Cave", "cave-quest", TemplateId::Godot, "com.x.cave")
            .write(dir.path())
            .unwrap();
        let app = godot_app(dir.path()).unwrap();
        assert_eq!(app.product_name, "Cave Quest");
        assert_eq!(app.binary, security::cargo_name("cave-quest"));
        assert_eq!(app.version.as_deref(), Some("1.2.0"));
        assert!(godot_app(&dir.path().join("nope")).is_none());
    }

    #[test]
    fn appdir_has_apprun_desktop_and_icons() {
        let dir = tempfile::tempdir().unwrap();
        let appdir = dir.path().join("AppDir");
        fs::create_dir_all(appdir.join("usr/bin")).unwrap();
        let icon = dir.path().join("icon.png");
        fs::write(&icon, b"png").unwrap();
        let app = GodotApp {
            product_name: "Cave\nQuest".into(),
            binary: "cave_quest".into(),
            version: None,
        };
        write_appdir(&appdir, &app, "1.0.0", Some(&icon)).unwrap();
        assert_eq!(
            fs::read_link(appdir.join("AppRun")).unwrap(),
            Path::new("usr/bin/cave_quest")
        );
        let desktop = fs::read_to_string(appdir.join("cave_quest.desktop")).unwrap();
        assert_eq!(
            desktop,
            "[Desktop Entry]\nType=Application\nName=CaveQuest\nExec=cave_quest\nIcon=cave_quest\nCategories=Game;\nTerminal=false\nX-AppImage-Version=1.0.0\n"
        );
        assert_eq!(fs::read(appdir.join("cave_quest.png")).unwrap(), b"png");
        assert!(
            appdir
                .join("usr/share/icons/hicolor/256x256/apps/cave_quest.png")
                .is_file()
        );
        assert_eq!(
            fs::read_link(appdir.join(".DirIcon")).unwrap(),
            Path::new("cave_quest.png")
        );
        // Again (a rebuild): the links are replaced, not an error.
        write_appdir(&appdir, &app, "1.0.1", Some(&icon)).unwrap();
    }

    #[test]
    fn concat_puts_the_runtime_first_and_is_executable() {
        let dir = tempfile::tempdir().unwrap();
        let (rt, sq, out) = (
            dir.path().join("rt"),
            dir.path().join("sq"),
            dir.path().join("a.AppImage"),
        );
        fs::write(&rt, b"\x7fELFrt").unwrap();
        fs::write(&sq, b"hsqs").unwrap();
        concat_appimage(&rt, &sq, &out).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"\x7fELFrthsqs");
        assert_eq!(
            fs::metadata(&out).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert!(!dir.path().join("a.AppImage.part").exists());
    }

    #[test]
    fn build_dir_is_emptied_and_hidden_from_godot() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("build/linux/old");
        fs::create_dir_all(&old).unwrap();
        let out = prepare_build_dir(dir.path(), "linux").unwrap();
        assert!(!old.exists());
        assert!(out.is_dir());
        assert!(dir.path().join("build/.gdignore").is_file());
    }
}
