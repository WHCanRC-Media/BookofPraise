use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::manifest::{self, Manifest, APP_VERSION};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InstallKind {
    WindowsInstaller,
    WindowsPortable,
    Linux,
    ReadOnly,
    Unsupported,
}

impl InstallKind {
    pub fn can_self_update(self) -> bool {
        matches!(self, InstallKind::WindowsInstaller | InstallKind::Linux)
    }
}

pub enum Prepared {
    Installer(PathBuf),
    LinuxBinary { new: PathBuf, exe: PathBuf, version: String },
}

static PENDING: Mutex<Option<Prepared>> = Mutex::new(None);

const PENDING_MARKER: &str = "app_update_pending";
const MAX_FAILED_STARTS: u32 = 2;

pub fn release_page_url(manifest: &Manifest) -> String {
    format!("https://github.com/{}/releases/tag/{}", crate::updater::GITHUB_REPO, manifest.tag)
}

pub fn install_kind() -> InstallKind {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else {
        return InstallKind::Unsupported;
    };
    if cfg!(windows) {
        if dir.join("unins000.exe").exists() {
            InstallKind::WindowsInstaller
        } else {
            InstallKind::WindowsPortable
        }
    } else if cfg!(target_os = "linux") {
        if tempfile::NamedTempFile::new_in(&dir).is_ok() {
            InstallKind::Linux
        } else {
            InstallKind::ReadOnly
        }
    } else {
        InstallKind::Unsupported
    }
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let name = exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "bop".into());
    exe.with_file_name(format!("{name}.{suffix}"))
}

/// Download and verify the new version so it is ready to install when the app closes.
pub fn prepare(manifest: &Manifest) -> Result<Prepared, String> {
    match install_kind() {
        InstallKind::WindowsInstaller => {
            let bytes = manifest::download_asset(manifest, "BookOfPraise-Setup.exe")?;
            let path = crate::render_ly::cache_dir().join(format!("BookOfPraise-Setup-{}.exe", manifest.tag));
            std::fs::create_dir_all(crate::render_ly::cache_dir()).map_err(|e| format!("Cache folder: {e}"))?;
            std::fs::write(&path, bytes).map_err(|e| format!("Saving installer failed: {e}"))?;
            Ok(Prepared::Installer(path))
        }
        InstallKind::Linux => {
            let bytes = manifest::download_asset(manifest, "bop-linux.zip")?;
            let exe = std::env::current_exe().map_err(|e| format!("Locating program failed: {e}"))?;
            let new = sibling(&exe, "new");
            extract_linux_binary(&bytes, &new)?;
            Ok(Prepared::LinuxBinary { new, exe, version: manifest.app_version.clone() })
        }
        kind => Err(format!("This copy of Book of Praise cannot update itself ({kind:?})")),
    }
}

fn extract_linux_binary(zip_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|e| format!("Invalid program archive: {e}"))?;
    let mut entry = archive.by_name("bop").map_err(|_| "Program archive has no bop".to_string())?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).map_err(|e| format!("Reading program archive: {e}"))?;
    std::fs::write(dest, bytes).map_err(|e| format!("Writing new program failed: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Making new program executable failed: {e}"))?;
    }
    Ok(())
}

pub fn install_on_exit(prepared: Prepared) {
    *PENDING.lock().unwrap() = Some(prepared);
}

/// Run after the GTK main loop has ended, so the installer or the new
/// program never races the running copy.
pub fn run_pending_install() {
    let Some(prepared) = PENDING.lock().unwrap().take() else { return };
    if let Err(e) = launch(prepared) {
        eprintln!("Installing the app update failed: {e}");
    }
}

fn launch(prepared: Prepared) -> Result<(), String> {
    match prepared {
        Prepared::Installer(path) => std::process::Command::new(&path)
            .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Starting installer failed: {e}")),
        Prepared::LinuxBinary { new, exe, version } => {
            let old = sibling(&exe, "old");
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&exe, &old).map_err(|e| format!("Moving current program aside failed: {e}"))?;
            if let Err(e) = std::fs::rename(&new, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(format!("Moving new program into place failed: {e}"));
            }
            let _ = std::fs::write(marker_path(), format!("{version}\n0\n"));
            relaunch(&exe)
        }
    }
}

/// Start `exe` with our arguments once this process has exited, so GTK's
/// single-instance check doesn't hand the launch back to us.
fn relaunch(exe: &Path) -> Result<(), String> {
    std::process::Command::new("sh")
        .arg("-c")
        .arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; exec "$@""#)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(exe)
        .args(std::env::args_os().skip(1))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Restarting failed: {e}"))
}

fn marker_path() -> PathBuf {
    crate::render_ly::data_dir().join(PENDING_MARKER)
}

/// Linux only: if a freshly installed version keeps failing before its window
/// opens, put the previous program back. Returns true when the caller should
/// exit because the previous version has been relaunched.
pub fn roll_back_failed_update() -> bool {
    let marker = marker_path();
    let Ok(text) = std::fs::read_to_string(&marker) else { return false };
    let mut lines = text.lines();
    let version = lines.next().unwrap_or("").to_string();
    let starts: u32 = lines.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    if version != APP_VERSION {
        let _ = std::fs::remove_file(&marker);
        return false;
    }
    if starts < MAX_FAILED_STARTS {
        let _ = std::fs::write(&marker, format!("{version}\n{}\n", starts + 1));
        return false;
    }
    let _ = std::fs::remove_file(&marker);
    let Ok(exe) = std::env::current_exe() else { return false };
    let old = sibling(&exe, "old");
    if !old.exists() {
        return false;
    }
    let _ = std::fs::rename(&exe, sibling(&exe, "failed"));
    if std::fs::rename(&old, &exe).is_err() {
        return false;
    }
    eprintln!("App update {version} failed to start; restored the previous version.");
    relaunch(&exe).is_ok()
}

pub fn mark_started_ok() {
    let _ = std::fs::remove_file(marker_path());
}
