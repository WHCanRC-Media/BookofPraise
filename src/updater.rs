use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use base64::Engine as _;
use lettre::message::{header::ContentType, Attachment, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};

use crate::manifest::Manifest;

pub const GITHUB_REPO: &str = "WHCanRC-Media/BookofPraise";
#[cfg(feature = "auto-update")]
const APP_ID: &str = env!("BOP_APP_ID");
#[cfg(feature = "auto-update")]
const APP_PRIVATE_KEY: &str = env!("BOP_APP_PRIVATE_KEY");
#[cfg(not(feature = "auto-update"))]
const APP_ID: &str = "";
#[cfg(not(feature = "auto-update"))]
const APP_PRIVATE_KEY: &str = "";
const VERSION_FILE: &str = "lilypond_version.txt";
const HASHES_FILE: &str = "songs_hashes.json";
const BUNDLED_VERSION_FILE: &str = "songs_version.txt";
const SONG_DIRS: [&str; 2] = ["lilypond", "lyrics"];

/// Root directory for update operations (version file + extracted content).
fn update_root() -> PathBuf {
    let dir = crate::render_ly::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The song-data version installed in the data folder.
pub fn current_local_version() -> Option<String> {
    let path = update_root().join(VERSION_FILE);
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn save_local_version(root: &Path, version: &str) {
    let _ = std::fs::write(root.join(VERSION_FILE), version);
}

/// Whether the latest release carries different songs that this build can read.
pub fn songs_update_available(manifest: &Manifest) -> bool {
    manifest.songs_compatible() && current_local_version().as_deref() != Some(manifest.data_version.as_str())
}

pub fn install_songs(manifest: &Manifest) -> Result<(), String> {
    let zip = crate::manifest::download_asset(manifest, "songs.zip")?;
    install_songs_zip(&update_root(), &zip, &manifest.data_version)
}

/// Unpack into a staging folder, then swap it in, so an interrupted update
/// never leaves half-replaced songs. The previous songs stay in `*.prev`.
fn install_songs_zip(root: &Path, zip_bytes: &[u8], version: &str) -> Result<(), String> {
    let staging = root.join("update-staging");
    let _ = std::fs::remove_dir_all(&staging);
    extract_zip(zip_bytes, &staging)?;
    if !staging.join("lilypond").is_dir() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("songs.zip has no lilypond folder".into());
    }
    let swapped = swap_in(root, &staging);
    let _ = std::fs::remove_dir_all(&staging);
    swapped?;
    save_song_hashes(root);
    save_local_version(root, version);
    Ok(())
}

fn extract_zip(zip_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|e| format!("Zip error: {e}"))?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("Zip entry error: {e}"))?;
        let Some(rel) = file.enclosed_name() else { continue };
        let out_path = dest.join(rel);
        if file.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| format!("Create dir error: {e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("Create dir error: {e}"))?;
            }
            let mut buf = Vec::new();
            file.read_to_end(&mut buf).map_err(|e| format!("Extract read error: {e}"))?;
            std::fs::write(&out_path, buf).map_err(|e| format!("Write error: {e}"))?;
        }
    }
    Ok(())
}

fn swap_in(root: &Path, staging: &Path) -> Result<(), String> {
    for dir in SONG_DIRS {
        let new = staging.join(dir);
        if !new.exists() {
            continue;
        }
        let live = root.join(dir);
        let prev = root.join(format!("{dir}.prev"));
        let _ = std::fs::remove_dir_all(&prev);
        if live.exists() {
            std::fs::rename(&live, &prev).map_err(|e| format!("Moving old {dir} aside failed: {e}"))?;
        }
        if let Err(e) = std::fs::rename(&new, &live) {
            let _ = std::fs::rename(&prev, &live);
            return Err(format!("Moving new {dir} into place failed: {e}"));
        }
    }
    Ok(())
}

fn collect_files(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = format!("{rel}/{name}");
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, &rel, out);
        } else {
            out.push((rel, path));
        }
    }
}

fn song_file_hashes(root: &Path) -> BTreeMap<String, String> {
    let mut files = Vec::new();
    for dir in SONG_DIRS {
        collect_files(&root.join(dir), dir, &mut files);
    }
    files
        .into_iter()
        .filter_map(|(rel, path)| std::fs::read(path).ok().map(|b| (rel, crate::manifest::sha256_hex(&b))))
        .collect()
}

fn save_song_hashes(root: &Path) {
    if let Ok(json) = serde_json::to_string(&song_file_hashes(root)) {
        let _ = std::fs::write(root.join(HASHES_FILE), json);
    }
}

/// Song folders changed on this PC since the songs were last installed, which
/// an update would overwrite.
pub fn locally_edited_songs() -> Vec<String> {
    edited_songs(&update_root())
}

fn edited_songs(root: &Path) -> Vec<String> {
    let Some(saved) = std::fs::read_to_string(root.join(HASHES_FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<BTreeMap<String, String>>(&s).ok())
    else {
        return Vec::new();
    };
    let current = song_file_hashes(root);
    let songs: BTreeSet<String> = saved
        .keys()
        .chain(current.keys())
        .filter(|k| saved.get(*k) != current.get(*k))
        .filter_map(|k| k.strip_prefix("lilypond/").and_then(|r| r.split('/').next()).map(str::to_string))
        .collect();
    songs.into_iter().collect()
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// On first run, copy the songs shipped next to the program into the data
/// folder, so a new install works offline.
pub fn seed_bundled_songs() {
    let root = update_root();
    if root.join("lilypond").exists() {
        return;
    }
    let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else {
        return;
    };
    if !exe_dir.join("lilypond").is_dir() {
        return;
    }
    for dir in SONG_DIRS {
        let src = exe_dir.join(dir);
        if src.is_dir() {
            if let Err(e) = copy_dir(&src, &root.join(dir)) {
                eprintln!("Copying bundled {dir} failed: {e}");
                return;
            }
        }
    }
    let version = std::fs::read_to_string(exe_dir.join(BUNDLED_VERSION_FILE))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "bundled".into());
    save_song_hashes(&root);
    save_local_version(&root, &version);
}

// ── GitHub API helpers ───────────────────────────────────────────────

pub fn can_share_edits() -> bool {
    !APP_ID.is_empty() && !APP_PRIVATE_KEY.is_empty()
}

fn app_jwt(app_id: &str, private_key_pem: &str) -> Result<String, String> {
    #[derive(serde::Serialize)]
    struct Claims {
        iat: u64,
        exp: u64,
        iss: u64,
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("System clock error: {e}"))?
        .as_secs();
    let claims = Claims {
        // GitHub recommends backdating to allow for clock drift; tokens may live at most 10 minutes.
        iat: now - 60,
        exp: now + 9 * 60,
        iss: app_id.trim().parse().map_err(|_| "Invalid GitHub App ID".to_string())?,
    };
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_key_pem.as_bytes())
        .map_err(|e| format!("Invalid GitHub App private key: {e}"))?;
    jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256), &claims, &key)
        .map_err(|e| format!("Failed to sign GitHub App token: {e}"))
}

/// Exchange the GitHub App's credentials for a one-hour token limited to this
/// repository's contents and pull requests.
fn installation_token(app_id: &str, private_key_pem: &str) -> Result<String, String> {
    let jwt = app_jwt(app_id, private_key_pem)?;
    let installation = github_api_get(&jwt, &format!("/repos/{GITHUB_REPO}/installation"))?;
    let id = installation["id"].as_u64().ok_or("Missing GitHub App installation ID")?;
    let repo_name = GITHUB_REPO.rsplit('/').next().unwrap_or(GITHUB_REPO);
    let token_json = github_api_post(
        &jwt,
        &format!("/app/installations/{id}/access_tokens"),
        &serde_json::json!({
            "repositories": [repo_name],
            "permissions": { "contents": "write", "pull_requests": "write" }
        }),
    )?;
    token_json["token"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "Missing installation token".to_string())
}

fn github_api_get(token: &str, endpoint: &str) -> Result<serde_json::Value, String> {
    let url = format!("https://api.github.com{endpoint}");
    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "bop-rustapp")
        .call()
        .map_err(|e| format!("GET {endpoint}: {e}"))?;
    resp.into_json().map_err(|e| format!("JSON parse: {e}"))
}

fn github_api_post(token: &str, endpoint: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    let url = format!("https://api.github.com{endpoint}");
    let resp = ureq::post(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "bop-rustapp")
        .send_json(body)
        .map_err(|e| format!("POST {endpoint}: {e}"))?;
    resp.into_json().map_err(|e| format!("JSON parse: {e}"))
}

// ── Collect edited files for PR ─────────────────────────────────────

/// Read patchable files (.ly, song.yaml) from a directory into a map of name → content.
fn read_patchable_files(dir: &Path) -> HashMap<String, String> {
    let mut files = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return files };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".ly") || name == "song.yaml" {
            if let Ok(content) = std::fs::read_to_string(entry.path()) {
                files.insert(name, content);
            }
        }
    }
    files
}

/// Check whether any patchable files differ between the edited dirs and their originals.
pub fn has_changes(edited_dirs: &HashSet<PathBuf>, originals_dir: Option<&Path>) -> bool {
    for dir in edited_dirs {
        let dir_name = dir.file_name().unwrap_or_default().to_string_lossy();
        let orig_files = originals_dir
            .map(|base| read_patchable_files(&base.join(dir_name.as_ref())))
            .unwrap_or_default();
        let current_files = read_patchable_files(dir);

        if orig_files.len() != current_files.len() {
            return true;
        }
        for (name, old) in &orig_files {
            match current_files.get(name) {
                Some(new) if new == old => {}
                _ => return true,
            }
        }
    }
    false
}

/// Collect all current patchable files from edited dirs as repo-relative path → content.
/// E.g. `lilypond/psalm42/notes.ly` → file contents.
pub fn collect_pr_files(edited_dirs: &HashSet<PathBuf>) -> HashMap<String, String> {
    let mut files = HashMap::new();
    for dir in edited_dirs {
        let dir_name = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
        // Find the parent component that is "lilypond" to build repo-relative path
        let repo_prefix = dir
            .ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "lilypond"))
            .map(|_| format!("lilypond/{dir_name}"))
            .unwrap_or(dir_name.clone());

        for (name, content) in read_patchable_files(dir) {
            files.insert(format!("{repo_prefix}/{name}"), content);
        }
    }
    files
}

/// Generate a timestamp-based branch name like `bop-edit/20260326-143052`.
pub fn generate_branch_name() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = secs / 86400;
    let (year, month, day) = crate::model::epoch_days_to_date(days);
    let day_secs = secs % 86400;
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;
    format!("bop-edit/{year:04}{month:02}{day:02}-{h:02}{m:02}{s:02}")
}

// ── Create PR with files via Git Data API ───────────────────────────

/// Create a GitHub Pull Request with all given files in a single commit.
/// Returns the PR URL on success.
pub fn create_pr_with_files(
    base_branch: &str,
    new_branch: &str,
    files: &HashMap<String, String>,
    title: &str,
    body: &str,
) -> Result<String, String> {
    if files.is_empty() {
        return Err("No files to commit".into());
    }
    let token = installation_token(APP_ID, APP_PRIVATE_KEY)?;
    create_pr(&token, base_branch, new_branch, files, title, body)
}

fn create_pr(
    token: &str,
    base_branch: &str,
    new_branch: &str,
    files: &HashMap<String, String>,
    title: &str,
    body: &str,
) -> Result<String, String> {
    let repo = GITHUB_REPO;

    // Step 1: Get base branch HEAD SHA
    let ref_json = github_api_get(token, &format!("/repos/{repo}/git/ref/heads/{base_branch}"))?;
    let base_sha = ref_json["object"]["sha"]
        .as_str()
        .ok_or("Missing base ref SHA")?
        .to_string();

    // Step 2: Get base commit's tree SHA
    let commit_json = github_api_get(token, &format!("/repos/{repo}/git/commits/{base_sha}"))?;
    let base_tree_sha = commit_json["tree"]["sha"]
        .as_str()
        .ok_or("Missing base tree SHA")?
        .to_string();

    // Step 3: Create blobs for each file
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut tree_entries = Vec::new();
    for (path, content) in files {
        let blob_json = github_api_post(
            token,
            &format!("/repos/{repo}/git/blobs"),
            &serde_json::json!({
                "content": b64.encode(content.as_bytes()),
                "encoding": "base64"
            }),
        )?;
        let blob_sha = blob_json["sha"]
            .as_str()
            .ok_or_else(|| format!("Missing blob SHA for {path}"))?
            .to_string();
        tree_entries.push(serde_json::json!({
            "path": path,
            "mode": "100644",
            "type": "blob",
            "sha": blob_sha
        }));
    }

    // Step 4: Create tree
    let tree_json = github_api_post(
        token,
        &format!("/repos/{repo}/git/trees"),
        &serde_json::json!({
            "base_tree": base_tree_sha,
            "tree": tree_entries
        }),
    )?;
    let new_tree_sha = tree_json["sha"]
        .as_str()
        .ok_or("Missing new tree SHA")?
        .to_string();

    // Step 5: Create commit
    let commit_json = github_api_post(
        token,
        &format!("/repos/{repo}/git/commits"),
        &serde_json::json!({
            "message": title,
            "tree": new_tree_sha,
            "parents": [base_sha]
        }),
    )?;
    let new_commit_sha = commit_json["sha"]
        .as_str()
        .ok_or("Missing new commit SHA")?
        .to_string();

    // Step 6: Create branch reference
    github_api_post(
        token,
        &format!("/repos/{repo}/git/refs"),
        &serde_json::json!({
            "ref": format!("refs/heads/{new_branch}"),
            "sha": new_commit_sha
        }),
    )?;

    // Step 7: Create Pull Request
    let pr_json = github_api_post(
        token,
        &format!("/repos/{repo}/pulls"),
        &serde_json::json!({
            "title": title,
            "body": body,
            "head": new_branch,
            "base": base_branch
        }),
    )?;
    let pr_url = pr_json["html_url"]
        .as_str()
        .ok_or("Missing PR URL")?
        .to_string();

    Ok(pr_url)
}

// ── Hymn usage reporting ────────────────────────────────────────────

const SMTP_HOST: &str = "smtp.purelymail.com";
const SMTP_USER: &str = "bopnotifications@microridge.ca";
const SMTP_PASS: &str = "s^]Xd;?@_5UW;MW";

/// Return the path to the hymn usage file.
pub fn hymn_usage_path() -> PathBuf {
    std::env::var("HYMN_USAGE_TXT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| crate::render_ly::data_dir().join("HymnUsage.txt"))
}

/// Check whether the usage file has data and we haven't already sent
/// a report for the current year.
pub fn should_report_hymn_usage() -> bool {
    let path = hymn_usage_path();
    let contents = match std::fs::read_to_string(&path) {
        Ok(c) if !c.trim().is_empty() => c,
        _ => return false,
    };
    let current_year = current_year_str();
    // Only prompt if file has entries from a previous year
    let has_old_entries = contents.lines().any(|line| !line.contains(&current_year));
    if !has_old_entries {
        return false;
    }
    // Check if we already sent for this year
    let sent_year = std::fs::read_to_string(usage_sent_marker()).unwrap_or_default();
    sent_year.trim() != current_year
}

fn usage_sent_marker() -> PathBuf {
    crate::render_ly::cache_dir().join("hymn_usage_sent")
}

fn current_year_str() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = secs / 86400;
    let (year, _, _) = crate::model::epoch_days_to_date(days);
    year.to_string()
}

/// Send the hymn usage report to the given email address, then clear the file.
pub fn email_hymn_usage(to_address: &str) -> Result<(), String> {
    let path = hymn_usage_path();
    let contents = std::fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read usage file: {e}"))?;
    if contents.trim().is_empty() {
        return Ok(());
    }

    let attachment = Attachment::new("HymnUsage.txt".to_string())
        .body(contents, ContentType::TEXT_PLAIN);

    let email = Message::builder()
        .from(SMTP_USER.parse().map_err(|e| format!("From address error: {e}"))?)
        .to(to_address.parse().map_err(|e| format!("To address error: {e}"))?)
        .subject(format!("Hymn Usage Report – {}", current_year_str()))
        .multipart(
            MultiPart::mixed()
                .singlepart(SinglePart::plain(
                    "Attached is the hymn usage report from the Book of Praise application."
                        .to_string(),
                ))
                .singlepart(attachment),
        )
        .map_err(|e| format!("Email build error: {e}"))?;

    let creds = Credentials::new(SMTP_USER.to_string(), SMTP_PASS.to_string());
    let mailer = SmtpTransport::starttls_relay(SMTP_HOST)
        .map_err(|e| format!("SMTP relay error: {e}"))?
        .credentials(creds)
        .build();

    mailer.send(&email).map_err(|e| format!("Send error: {e}"))?;
    // Record that we sent for this year
    let _ = std::fs::write(usage_sent_marker(), current_year_str());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut buf);
        for (name, body) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        buf.into_inner()
    }

    #[test]
    fn song_update_replaces_folders_and_keeps_previous() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        std::fs::create_dir_all(root.join("lilypond/psalm2")).unwrap();
        std::fs::write(root.join("lilypond/psalm2/song.yaml"), "old").unwrap();

        let zip = zip_of(&[("lilypond/psalm1/song.yaml", "new"), ("lyrics/psalm1.txt", "words")]);
        install_songs_zip(root, &zip, "20261210-abc1234").unwrap();

        assert_eq!(std::fs::read_to_string(root.join("lilypond/psalm1/song.yaml")).unwrap(), "new");
        assert!(!root.join("lilypond/psalm2").exists());
        assert!(root.join("lilypond.prev/psalm2/song.yaml").exists());
        assert!(root.join("lyrics/psalm1.txt").exists());
        assert!(!root.join("update-staging").exists());
        assert_eq!(std::fs::read_to_string(root.join(VERSION_FILE)).unwrap(), "20261210-abc1234");
    }

    #[test]
    fn detects_songs_edited_since_install() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let zip = zip_of(&[("lilypond/psalm1/song.yaml", "a"), ("lilypond/hymn3/song.yaml", "b")]);
        install_songs_zip(root, &zip, "v1").unwrap();
        assert!(edited_songs(root).is_empty());

        std::fs::write(root.join("lilypond/hymn3/song.yaml"), "edited").unwrap();
        assert_eq!(edited_songs(root), vec!["hymn3".to_string()]);
    }

    #[test]
    fn song_zip_without_lilypond_is_rejected_and_nothing_changes() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        std::fs::create_dir_all(root.join("lilypond/psalm1")).unwrap();
        let zip = zip_of(&[("lyrics/psalm1.txt", "words")]);
        assert!(install_songs_zip(root, &zip, "v2").is_err());
        assert!(root.join("lilypond/psalm1").exists());
        assert!(!root.join(VERSION_FILE).exists());
    }

    #[test]
    fn zip_entries_outside_the_folder_are_ignored() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("out");
        extract_zip(&zip_of(&[("../escaped.txt", "x"), ("lilypond/ok.txt", "y")]), &dest).unwrap();
        assert!(!root.path().join("escaped.txt").exists());
        assert!(dest.join("lilypond/ok.txt").exists());
    }

    /// Run with BOP_APP_ID and BOP_APP_PRIVATE_KEY_FILE set: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn github_app_issues_installation_token() {
        let app_id = std::env::var("BOP_APP_ID").expect("BOP_APP_ID");
        let key_file = std::env::var("BOP_APP_PRIVATE_KEY_FILE").expect("BOP_APP_PRIVATE_KEY_FILE");
        let key = std::fs::read_to_string(key_file).expect("read private key");
        let token = installation_token(&app_id, &key).expect("installation token");
        let repo = github_api_get(&token, &format!("/repos/{GITHUB_REPO}")).expect("read repo");
        assert_eq!(repo["full_name"], GITHUB_REPO);
    }
}
