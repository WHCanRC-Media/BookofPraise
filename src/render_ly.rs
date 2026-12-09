//! On-demand LilyPond SVG rendering.
//!
//! Combines `notes.ly` + `lyrics_N.ly` + `song.yaml` into a single
//! `.ly` file and invokes `lilypond` to produce an SVG. Skips rendering
//! when the output SVG is already newer than all source files.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

/// Lyrics font-size magnification as thousandths (1000 = 1.0×).
/// Accessed from both UI and background render threads.
static LYRICS_MAGNIFICATION_MILLI: AtomicU32 = AtomicU32::new(1000);

/// Get the current lyrics font-size magnification (1.0 = unchanged).
pub fn lyrics_magnification() -> f64 {
    LYRICS_MAGNIFICATION_MILLI.load(Ordering::Relaxed) as f64 / 1000.0
}

/// Get the current lyrics magnification as thousandths (1000 = 1.0×).
pub fn lyrics_magnification_milli() -> u32 {
    LYRICS_MAGNIFICATION_MILLI.load(Ordering::Relaxed)
}

/// Set the lyrics font-size magnification. Callers should also invalidate
/// the combined-parts cache and any texture caches so the change takes effect.
pub fn set_lyrics_magnification(mag: f64) {
    let clamped = mag.clamp(0.1, 10.0);
    LYRICS_MAGNIFICATION_MILLI.store((clamped * 1000.0).round() as u32, Ordering::Relaxed);
}

/// Every magnification the spin button can produce (0.5 → 3.0 in 0.1 steps),
/// as thousandths. Used by the background prerender to walk every mag.
pub const MAGNIFICATIONS_MILLI: &[u32] = &[
    500, 600, 700, 800, 900, 1000, 1100, 1200, 1300, 1400, 1500, 1600, 1700,
    1800, 1900, 2000, 2100, 2200, 2300, 2400, 2500, 2600, 2700, 2800, 2900, 3000,
];

/// When true, every verse is rendered on a single slide regardless of its split style.
static FORCE_ONE_SLIDE: AtomicBool = AtomicBool::new(false);

/// Enable the `--force-one-slide` override (sticky for the process).
pub fn enable_force_one_slide() {
    FORCE_ONE_SLIDE.store(true, Ordering::Relaxed);
}

fn force_one_slide() -> bool {
    FORCE_ONE_SLIDE.load(Ordering::Relaxed)
}
#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Lazy-initialized memoization keyed by `K` with cloneable `V`. Replaces the
/// hand-rolled `LazyLock<Mutex<HashMap<...>>>` + check/insert pattern.
pub(crate) struct Memoize<K, V> {
    inner: OnceLock<Mutex<HashMap<K, V>>>,
}

impl<K, V> Memoize<K, V>
where
    K: Eq + Hash,
    V: Clone,
{
    pub(crate) const fn new() -> Self {
        Self { inner: OnceLock::new() }
    }

    fn map(&self) -> &Mutex<HashMap<K, V>> {
        self.inner.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Return the cached value for `key`, computing and inserting it if absent.
    /// Two concurrent misses on the same key may both run `compute`; the second
    /// write overwrites the first — fine for deterministic computations.
    pub(crate) fn get_or_init(&self, key: K, compute: impl FnOnce() -> V) -> V {
        if let Ok(map) = self.map().lock() {
            if let Some(v) = map.get(&key) {
                return v.clone();
            }
        }
        let v = compute();
        if let Ok(mut map) = self.map().lock() {
            map.insert(key, v.clone());
        }
        v
    }

    pub(crate) fn invalidate_where(&self, pred: impl Fn(&K) -> bool) {
        if let Ok(mut map) = self.map().lock() {
            map.retain(|k, _| !pred(k));
        }
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut map) = self.map().lock() {
            map.clear();
        }
    }
}

/// Minimum number of `\break`s before lines are combined in pairs.
const COMBINE_LINES_THRESHOLD: usize = 7;

/// How a song's lines should be split across slides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SplitStyle {
    /// Automatically decide based on line count thresholds.
    #[serde(rename = "default")]
    Default,
    /// Force everything onto a single slide.
    #[serde(rename = "single slide")]
    SingleSlide,
    /// Force rendering across multiple slides.
    #[serde(rename = "multi slide")]
    MultiSlide,
    /// Force combining line pairs into single lines.
    #[serde(rename = "combine lines")]
    CombineLines,
}

impl Default for SplitStyle {
    fn default() -> Self {
        SplitStyle::Default
    }
}

impl SplitStyle {
    pub const ALL: &[SplitStyle] = &[
        SplitStyle::Default,
        SplitStyle::SingleSlide,
        SplitStyle::MultiSlide,
        SplitStyle::CombineLines,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SplitStyle::Default => "default",
            SplitStyle::SingleSlide => "single slide",
            SplitStyle::MultiSlide => "multi slide",
            SplitStyle::CombineLines => "combine lines",
        }
    }

}

/// The copyright information CCLI requires to be shown for a song.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credit {
    pub title: String,
    #[serde(default)]
    pub authors: String,
    pub copyright: String,
}

/// Song metadata stored in `song.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tune: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<Credit>,
    #[serde(default)]
    pub split_style: SplitStyle,
    /// Keys this version does not use, kept so saving from the editor does not drop them.
    #[serde(flatten)]
    pub other: std::collections::BTreeMap<String, serde_yaml::Value>,
}

impl Default for SongMeta {
    fn default() -> Self {
        SongMeta {
            composer: None,
            tune: None,
            credit: None,
            split_style: SplitStyle::Default,
            other: Default::default(),
        }
    }
}

/// Read song metadata from `song.yaml` in the given directory.
/// Falls back to reading legacy `composer.txt` if `song.yaml` doesn't exist.
pub fn read_song_meta(song_dir: &Path) -> SongMeta {
    let yaml_path = song_dir.join("song.yaml");
    if let Ok(content) = fs::read_to_string(&yaml_path) {
        serde_yaml::from_str(&content).unwrap_or_default()
    } else {
        // Legacy fallback: read composer.txt
        let composer_path = song_dir.join("composer.txt");
        let composer = fs::read_to_string(&composer_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        SongMeta {
            composer,
            ..Default::default()
        }
    }
}

/// Write song metadata to `song.yaml` in the given directory.
pub fn write_song_meta(song_dir: &Path, meta: &SongMeta) {
    let yaml_path = song_dir.join("song.yaml");
    if let Ok(content) = serde_yaml::to_string(meta) {
        let content = content.strip_prefix("---\n").unwrap_or(&content);
        let _ = fs::write(&yaml_path, content);
    }
    invalidate_song_source(song_dir);
}

/// Flip to `true` to keep `_combined_*.ly` and `_tmp_*` intermediates in
/// the cache dir after a render, instead of deleting them. Useful for
/// debugging LilyPond input/output; orphan-cleanup at startup also skips.
const KEEP_RENDER_INTERMEDIATES: bool = false;

/// Filenames in the current cache dir that aren't final `.svgz` outputs —
/// `_combined_HASH.ly` (LilyPond input) and `_tmp_HASH*` (mid-render SVGs).
/// Removed eagerly after each successful render; this fn sweeps up anything
/// left behind from a crash or previous-version bug.
fn purge_intermediates(dir: &Path) {
    if KEEP_RENDER_INTERMEDIATES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.starts_with("_combined_") || s.starts_with("_tmp_") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Resurrection state for `.svgz` files from previous-version `svg*` cache
/// dirs. Populated by `init_svg_cache_dir`; drained by
/// `try_resurrect_from_old_cache` as the new render pipeline asks for files
/// whose content hash is unchanged. Anything still in `index` when the
/// prefetch queue drains is stale and gets removed along with `dirs`.
#[derive(Default)]
struct OldCache {
    /// filename → full path in some old dir
    index: HashMap<OsString, PathBuf>,
    /// every non-current `svg*` dir, removed wholesale on `purge`
    dirs: Vec<PathBuf>,
}

static OLD_CACHE: LazyLock<Mutex<OldCache>> =
    LazyLock::new(|| Mutex::new(OldCache::default()));

fn init_svg_cache_dir(cache_root: &Path, version: &str) -> PathBuf {
    let current = cache_root.join(format!("svg-{version}"));
    // Sweep any orphan intermediates left in the current dir from a prior
    // crash (or older app versions that didn't remove them).
    purge_intermediates(&current);
    let mut fresh = OldCache::default();
    if let Ok(entries) = fs::read_dir(cache_root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("svg") && entry.path() != current {
                let path = entry.path();
                if let Ok(files) = fs::read_dir(&path) {
                    for f in files.flatten() {
                        let fname = f.file_name();
                        if fname.to_string_lossy().ends_with(".svgz") {
                            fresh.index.insert(fname, f.path());
                        }
                    }
                }
                fresh.dirs.push(path);
            }
        }
    }
    if let Ok(mut guard) = OLD_CACHE.lock() {
        *guard = fresh;
    }
    current
}

/// If `target.file_name()` is indexed in an old cache dir, move the file there
/// into `target` and return true. Each filename is tried at most once — the
/// entry is consumed regardless of rename outcome.
pub fn try_resurrect_from_old_cache(target: &Path) -> bool {
    let Some(fname) = target.file_name().map(|n| n.to_os_string()) else { return false; };
    let old_path = {
        let Ok(mut g) = OLD_CACHE.lock() else { return false; };
        match g.index.remove(&fname) {
            Some(p) => p,
            None => return false,
        }
    };
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::rename(&old_path, target).is_ok()
}

/// Remove old (non-current) `svg*` cache dirs and clear the resurrection index.
/// Safe to call from the prefetch-drained path: every expected hash has been
/// asked for at that point, so anything remaining is stale by definition.
pub fn purge_old_cache_dirs() {
    let dirs = match OLD_CACHE.lock() {
        Ok(mut g) => {
            g.index.clear();
            std::mem::take(&mut g.dirs)
        }
        Err(_) => return,
    };
    for dir in &dirs {
        let _ = fs::remove_dir_all(dir);
    }
}

static SVG_CACHE_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    let version = crate::updater::current_local_version().unwrap_or_else(|| "unknown".to_string());
    init_svg_cache_dir(&cache_dir(), &version)
});
static DATA_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    let base = if cfg!(windows) {
        std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("C:\\Temp"))
    } else {
        std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
                PathBuf::from(home).join(".local").join("share")
            })
    };
    base.join("bop")
});
static CACHE_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    let base = if cfg!(windows) {
        std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("C:\\Temp"))
    } else {
        std::env::var("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
                PathBuf::from(home).join(".cache")
            })
    };
    base.join("bop")
});

/// Return the platform cache directory for rendered SVGs.
pub fn svg_cache_dir() -> PathBuf {
    SVG_CACHE_DIR.clone()
}
/// Return the platform data directory for persistent app data.
/// Linux: `$XDG_DATA_HOME/bop` (default `~/.local/share/bop`)
/// Windows: `%APPDATA%\bop`
pub fn data_dir() -> PathBuf {
    DATA_DIR.clone()
}

pub fn cache_dir() -> PathBuf {
    CACHE_DIR.clone()
}

/// Compute a hex-encoded hash of the given string for use as a cache key.
fn content_hash(data: &str) -> String {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Return the cached SVG path for the given combined .ly content.
/// Stored as `.svgz` (gzip-wrapped SVG) — about a 90% size reduction vs raw SVG.
pub fn cached_svg_path(combined_ly_content: &str) -> PathBuf {
    let hash = content_hash(combined_ly_content);
    svg_cache_dir().join(format!("{hash}.svgz"))
}

const LILYPOND_VERSION: &str = "2.24.4";

static LILYPOND_CACHE_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    cache_dir().join("lilypond-bin")
});

/// Return the cache directory for the LilyPond installation.
fn lilypond_cache_dir() -> PathBuf {
    LILYPOND_CACHE_DIR.clone()
}

/// Resolved LilyPond install: `bin` is the path we'd invoke, `available` is
/// whether that path (or `lilypond` on PATH for the fallback) actually exists.
#[derive(Clone)]
struct LilypondInfo {
    bin: PathBuf,
    available: bool,
}

/// Memoized result of `resolve_lilypond`. Cleared by `reset_lilypond_cache`
/// after a successful download so subsequent calls pick up the new binary.
static LILYPOND_INFO: Mutex<Option<LilypondInfo>> = Mutex::new(None);

fn lilypond_info() -> LilypondInfo {
    let mut guard = LILYPOND_INFO.lock().unwrap();
    if let Some(info) = guard.as_ref() {
        return info.clone();
    }
    let info = resolve_lilypond();
    *guard = Some(info.clone());
    info
}

/// Drop the memoized LilyPond availability so the next lookup re-checks disk
/// and PATH. Call after `download_lilypond` succeeds.
pub fn reset_lilypond_cache() {
    *LILYPOND_INFO.lock().unwrap() = None;
}

/// Check whether LilyPond is available (bundled, cached, or on PATH).
pub fn lilypond_available() -> bool {
    lilypond_info().available
}

/// Search bundled → cached → PATH for a lilypond binary in one pass.
fn resolve_lilypond() -> LilypondInfo {
    let exe_suffix = if cfg!(windows) { ".exe" } else { "" };
    let bin_name = format!("lilypond{exe_suffix}");

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("lilypond-bin").join("bin").join(&bin_name);
            if bundled.exists() {
                return LilypondInfo { bin: bundled, available: true };
            }
        }
    }

    let cached = lilypond_cache_dir().join("bin").join(&bin_name);
    if cached.exists() {
        return LilypondInfo { bin: cached, available: true };
    }

    let which_cmd = if cfg!(windows) { "where" } else { "which" };
    let on_path = Command::new(which_cmd)
        .arg("lilypond")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    LilypondInfo { bin: PathBuf::from("lilypond"), available: on_path }
}

/// Download and extract LilyPond into the cache directory.
pub fn download_lilypond() -> Result<(), String> {
    let dest = lilypond_cache_dir();
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create cache dir: {e}"))?;

    eprintln!("Downloading LilyPond {LILYPOND_VERSION}...");

    if cfg!(windows) {
        let url = format!(
            "https://gitlab.com/lilypond/lilypond/-/releases/v{LILYPOND_VERSION}/downloads/lilypond-{LILYPOND_VERSION}-mingw-x86_64.zip"
        );
        let resp = ureq::get(&url).call()
            .map_err(|e| format!("Failed to download LilyPond: {e}"))?;
        let zip_path = dest.with_extension("zip");
        let mut file = fs::File::create(&zip_path)
            .map_err(|e| format!("Failed to create zip file: {e}"))?;
        std::io::copy(&mut resp.into_reader(), &mut file)
            .map_err(|e| format!("Failed to write zip file: {e}"))?;

        let file = fs::File::open(&zip_path)
            .map_err(|e| format!("Failed to open zip file: {e}"))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("Failed to read zip archive: {e}"))?;

        let extract_dir = dest.with_extension("extract");
        archive.extract(&extract_dir)
            .map_err(|e| format!("Failed to extract zip: {e}"))?;

        let extracted = extract_dir.join(format!("lilypond-{LILYPOND_VERSION}"));
        if extracted.exists() {
            fs::rename(&extracted, &dest)
                .map_err(|e| format!("Failed to rename extracted dir: {e}"))?;
        }
        let _ = fs::remove_dir_all(&extract_dir);
        let _ = fs::remove_file(&zip_path);
    } else {
        let url = format!(
            "https://gitlab.com/lilypond/lilypond/-/releases/v{LILYPOND_VERSION}/downloads/lilypond-{LILYPOND_VERSION}-linux-x86_64.tar.gz"
        );
        let resp = ureq::get(&url).call()
            .map_err(|e| format!("Failed to download LilyPond: {e}"))?;
        let tar_path = dest.with_extension("tar.gz");
        let mut file = fs::File::create(&tar_path)
            .map_err(|e| format!("Failed to create tar file: {e}"))?;
        std::io::copy(&mut resp.into_reader(), &mut file)
            .map_err(|e| format!("Failed to write tar file: {e}"))?;

        let status = Command::new("tar")
            .args(["xzf"])
            .arg(&tar_path)
            .arg("-C")
            .arg(parent)
            .status()
            .map_err(|e| format!("Failed to run tar: {e}"))?;
        if !status.success() {
            return Err("tar extraction failed".into());
        }

        let extracted = parent.join(format!("lilypond-{LILYPOND_VERSION}"));
        if extracted.exists() {
            fs::rename(&extracted, &dest)
                .map_err(|e| format!("Failed to rename extracted dir: {e}"))?;
        }
        let _ = fs::remove_file(&tar_path);
    }

    eprintln!("LilyPond {LILYPOND_VERSION} installed to cache.");
    reset_lilypond_cache();
    Ok(())
}

/// Find the lilypond binary: check next to our executable, then cache, then PATH.
fn lilypond_bin() -> PathBuf {
    lilypond_info().bin
}

/// Map a LilyPond note name to a pitch class (0–6, matching C=0 .. B=6).
fn note_name_to_pitch_class(name: &str) -> Option<i32> {
    let base = match name.chars().next()? {
        'c' => 0,
        'd' => 1,
        'e' => 2,
        'f' => 3,
        'g' => 4,
        'a' => 5,
        'b' => 6,
        _ => return None,
    };
    Some(base)
}

/// Convert a pitch class (0–6) back to a LilyPond note name.
fn pitch_class_to_name(pc: i32) -> &'static str {
    match pc.rem_euclid(7) {
        0 => "c",
        1 => "d",
        2 => "e",
        3 => "f",
        4 => "g",
        5 => "a",
        6 => "b",
        _ => unreachable!(),
    }
}

/// Absolute pitch as (pitch_class 0–6, octave) where octave 1 = c' in LilyPond.
/// Middle C (c') = (0, 1).
#[derive(Clone, Copy, Debug)]
struct AbsPitch {
    pc: i32,   // 0=c, 1=d, ..., 6=b
    octave: i32, // LilyPond octave: 0 = c (no mark), 1 = c', -1 = c,
}

impl AbsPitch {
    /// Parse a LilyPond pitch like `c'`, `gis,`, `bes''` into an absolute pitch.
    /// The accidentals (is/es) are ignored for pitch tracking since they don't
    /// affect the relative algorithm's octave placement.
    fn parse(s: &str) -> Option<Self> {
        let mut chars = s.chars();
        let first = chars.next()?;
        if !('a'..='g').contains(&first) {
            return None;
        }
        let pc = note_name_to_pitch_class(&first.to_string())?;
        let rest: String = chars.collect();
        // Skip accidentals (is, es, isis, eses)
        let rest = rest
            .trim_start_matches("isis")
            .trim_start_matches("eses")
            .trim_start_matches("is")
            .trim_start_matches("es");
        let ups = rest.matches('\'').count() as i32;
        let downs = rest.matches(',').count() as i32;
        Some(AbsPitch { pc, octave: ups - downs })
    }

    /// Given the previous absolute pitch, resolve a relative note token to
    /// its absolute pitch. LilyPond places the note in the octave closest to
    /// prev (within a fourth), then applies explicit octave marks.
    fn resolve_relative(prev: AbsPitch, token: &str) -> Option<AbsPitch> {
        let mut chars = token.chars().peekable();
        let first = *chars.peek()?;
        if !('a'..='g').contains(&first) {
            return None;
        }
        chars.next();
        let name = first.to_string();
        let pc = note_name_to_pitch_class(&name)?;

        // Consume accidentals
        let rest: String = chars.collect();
        let rest = rest
            .trim_start_matches("isis")
            .trim_start_matches("eses")
            .trim_start_matches("is")
            .trim_start_matches("es");
        let ups = rest.matches('\'').count() as i32;
        let downs = rest.matches(',').count() as i32;

        // Closest octave: compute the interval in pitch classes
        let diff = pc - prev.pc; // -6 to +6
        // Place in closest octave (within a fourth = 3 steps)
        let octave = if diff > 3 {
            prev.octave - 1
        } else if diff < -3 {
            prev.octave + 1
        } else {
            prev.octave
        };

        Some(AbsPitch { pc, octave: octave + ups - downs })
    }

    /// Format as a LilyPond absolute pitch string (e.g., "c'", "g,", "bes''").
    fn to_ly_string(self) -> String {
        let name = pitch_class_to_name(self.pc);
        let marks = if self.octave > 0 {
            "'".repeat(self.octave as usize)
        } else if self.octave < 0 {
            ",".repeat((-self.octave) as usize)
        } else {
            String::new()
        };
        format!("{name}{marks}")
    }
}

/// Track the absolute pitch through a sequence of LilyPond notes in relative mode.
/// Returns the absolute pitch after the last note in the given content.
fn track_pitch(content: &str, start: AbsPitch) -> AbsPitch {
    // Strip LilyPond commands (e.g. \break, \bar, \clef) so their letters
    // aren't mistaken for note names.
    let re_cmd = Regex::new(r"\\[a-zA-Z]+").unwrap();
    let cleaned = re_cmd.replace_all(content, " ");
    // Also strip quoted strings like "|."
    let re_str = Regex::new(r#""[^"]*""#).unwrap();
    let cleaned = re_str.replace_all(&cleaned, " ");
    // Strip comments
    let re_comment = Regex::new(r"%.*").unwrap();
    let cleaned = re_comment.replace_all(&cleaned, " ");

    let re = Regex::new(r"[a-g](is|es|isis|eses)?[',]*").unwrap();
    let mut current = start;
    for m in re.find_iter(&cleaned) {
        let token = m.as_str();
        if let Some(resolved) = AbsPitch::resolve_relative(current, token) {
            current = resolved;
        }
    }
    current
}

/// Split notes content into `n_parts` groups at `\break` boundaries.
/// Returns a Vec of complete LilyPond note blocks, each with the correct
/// `\relative` starting pitch.
fn split_notes(raw_notes: &str, n_parts: usize) -> Vec<String> {
    if n_parts <= 1 {
        return vec![raw_notes.to_string()];
    }

    // Extract preamble (everything up to and including the opening brace line)
    // and the body lines
    let mut preamble_lines = Vec::new();
    let mut body = String::new();
    let mut in_body = false;
    let mut relative_pitch = "c'".to_string();

    for line in raw_notes.lines() {
        if !in_body {
            preamble_lines.push(line.to_string());
            // Extract the relative pitch from the declaration
            if let Some(pos) = line.find("\\relative") {
                let after = &line[pos + "\\relative".len()..];
                let trimmed = after.trim();
                // Parse pitch up to the opening brace
                let pitch_str: String = trimmed.chars()
                    .take_while(|c| *c != '{' && !c.is_whitespace() || *c == '\'' || *c == ',')
                    .collect();
                let pitch_str = pitch_str.trim();
                if !pitch_str.is_empty() {
                    relative_pitch = pitch_str.to_string();
                }
            }
            if line.contains('{') {
                in_body = true;
            }
        } else {
            // Skip closing brace
            if line.trim() == "}" {
                continue;
            }
            // Collect setup commands (\clef, \key, etc.) that appear before any notes
            let trimmed = line.trim();
            if !trimmed.is_empty()
                && (trimmed.starts_with("\\clef")
                    || trimmed.starts_with("\\key")
                    || trimmed.starts_with("\\cadenzaOn")
                    || trimmed.starts_with("\\omit"))
            {
                preamble_lines.push(line.to_string());
                continue;
            }
            body.push_str(line);
            body.push('\n');
        }
    }

    // Split body at \break boundaries into lines
    let mut note_lines: Vec<String> = Vec::new();
    let mut current_line = String::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('%') {
            // Keep comments/blanks with the current line
            if !current_line.is_empty() {
                current_line.push('\n');
            }
            current_line.push_str(line);
            continue;
        }
        if !current_line.is_empty() {
            current_line.push('\n');
        }
        current_line.push_str(line);
        if trimmed.contains("\\break") || trimmed.contains("\\bar") {
            note_lines.push(current_line.clone());
            current_line.clear();
        }
    }
    if !current_line.trim().is_empty() {
        note_lines.push(current_line);
    }

    let total_lines = note_lines.len();
    let lines_per_part = (total_lines + n_parts - 1) / n_parts;

    // Build the preamble template (everything except the \relative line)
    let mut setup_lines = Vec::new();
    for line in &preamble_lines {
        if !line.contains("\\relative") && !line.contains("melody") {
            let trimmed = line.trim();
            if !trimmed.is_empty() && trimmed != "{" {
                setup_lines.push(trimmed.to_string());
            }
        }
    }

    let start_pitch = AbsPitch::parse(&relative_pitch)
        .unwrap_or(AbsPitch { pc: 0, octave: 1 });
    let mut current_pitch = start_pitch;
    let mut parts = Vec::new();

    for part_idx in 0..n_parts {
        let start = part_idx * lines_per_part;
        let end = ((part_idx + 1) * lines_per_part).min(total_lines);
        if start >= total_lines {
            break;
        }

        let pitch_str = if part_idx == 0 {
            relative_pitch.clone()
        } else {
            current_pitch.to_ly_string()
        };

        let mut part_body = String::new();
        for (i, line_idx) in (start..end).enumerate() {
            let line = &note_lines[line_idx];
            // For non-last lines in the part, keep \break
            // For the last line, replace \break with \bar "|." if it's the last part,
            // or add \bar "|." if not already there
            if i == end - start - 1 && part_idx < n_parts - 1 {
                // Last line of a non-final part: replace \break with an
                // invisible barline so modify_notes and inject_padding still
                // recognize it as a line terminator (otherwise this line
                // gets no trailing padding and ends up shorter than the others).
                let l = line.replace("\\break", "\\bar \"\"");
                part_body.push_str(&l);
            } else {
                part_body.push_str(line);
            }
            part_body.push('\n');

            // Track pitch through this line
            current_pitch = track_pitch(line, current_pitch);
        }

        let setup = setup_lines.join("\n  ");
        let part = format!(
            "melody = \\relative {pitch_str} {{\n  {setup}\n\n{part_body}}}\n"
        );
        parts.push(part);
    }

    parts
}

/// Split lyrics content into `n_parts` groups, matching the note line split.
/// Each note line corresponds to one lyrics line.
fn split_lyrics(raw_lyrics: &str, n_parts: usize, total_note_lines: usize) -> Vec<String> {
    if n_parts <= 1 {
        return vec![raw_lyrics.to_string()];
    }

    // Extract lyrics lines (between \lyricmode { and })
    let mut preamble = String::new();
    let mut lyric_lines: Vec<String> = Vec::new();
    let mut in_body = false;

    for line in raw_lyrics.lines() {
        if !in_body {
            if line.contains("\\lyricmode") || line.contains("{") {
                preamble = line.split('{').next().unwrap_or("verse = \\lyricmode").to_string();
                // Check if there's content after the brace on this line
                if let Some(after) = line.split('{').nth(1) {
                    let content = after.trim().trim_end_matches('}').trim();
                    if !content.is_empty() {
                        lyric_lines.push(content.to_string());
                    }
                }
                in_body = true;
            }
        } else {
            let trimmed = line.trim();
            if trimmed == "}" {
                break;
            }
            if !trimmed.is_empty() {
                lyric_lines.push(trimmed.to_string());
            }
        }
    }

    let lines_per_part = (total_note_lines + n_parts - 1) / n_parts;
    let mut parts = Vec::new();

    for part_idx in 0..n_parts {
        let start = part_idx * lines_per_part;
        let end = ((part_idx + 1) * lines_per_part).min(lyric_lines.len());
        if start >= lyric_lines.len() {
            parts.push(format!("{preamble} {{\n}}\n"));
            continue;
        }

        let body: String = lyric_lines[start..end]
            .iter()
            .map(|l| format!("  {l}"))
            .collect::<Vec<_>>()
            .join("\n");
        parts.push(format!("{preamble} {{\n{body}\n}}\n"));
    }

    parts
}

/// Count the number of note lines (segments separated by \break or \bar) in raw notes.
fn count_note_lines(raw_notes: &str) -> usize {
    let breaks = raw_notes.matches("\\break").count();
    let bars = raw_notes.matches("\\bar").count();
    breaks + bars
}

/// Beam pairs of slurred eighth notes.
///
/// Only matches slurs that contain exactly two plain eighth notes
/// (e.g. `a8( b8)` -> `a8[( b8])`). Slurs with three or more notes are
/// left for manual beaming.
fn beam_slurred_eighths(notes: &str) -> String {
    const NOTE: &str = r"[a-g](?:isis|eses|is|es)?[',]*";
    let pattern = Regex::new(&format!(r"({NOTE}8)\((\s*)({NOTE}8)\)")).unwrap();
    pattern.replace_all(notes, "$1[($2$3])").to_string()
}

/// Apply visual tweaks to note content before rendering:
/// - Beam slurred eighth-note groups
/// - Hide clef after the first line break
/// - If `force_combine` or enough lines, combine pairs by removing odd `\break`s
/// - Add invisible rests at line boundaries for alignment
fn modify_notes(notes: &str, force_combine: bool) -> String {
    let notes = beam_slurred_eighths(notes);
    let notes = notes.as_str();
    let re_note = Regex::new(r"[a-g](is|es)?[0-9]").unwrap();
    let re_rest_end = Regex::new(r"r[0-9]+\.?\s*(\\break|\\bar)").unwrap();
    let re_break_bar = Regex::new(r"(\s*\\break|\s*\\bar)").unwrap();

    // If forced, combine pairs by removing \break on odd-numbered lines
    let combined = force_combine;
    let notes = {
        if combined {
            let mut result = String::new();
            let mut break_idx = 0usize;
            let mut rest: &str = notes.as_ref();
            while let Some(pos) = rest.find("\\break") {
                break_idx += 1;
                result.push_str(&rest[..pos]);
                if break_idx % 2 == 1 {
                    // odd-numbered break: skip it
                } else {
                    result.push_str("\\break");
                }
                rest = &rest[pos + "\\break".len()..];
            }
            result.push_str(rest);
            result
        } else {
            notes.to_string()
        }
    };

    let notes = notes.replacen("\\break", "\\break\n  \\omit Staff.Clef", 1);

    // Track which "original" note line we're on so that in combined mode
    // we only add the starting hidden rest on odd lines (first of each pair).
    let mut note_line_idx = 0usize;
    notes
        .lines()
        .map(|line| {
            let stripped = line.trim();
            if stripped.starts_with('%')
                || stripped.starts_with('\\')
                || stripped.is_empty()
                || stripped == "}"
                || stripped.contains("melody")
                || stripped.contains('=')
                || !re_note.is_match(stripped)
            {
                return line.to_string();
            }

            let is_odd = note_line_idx % 2 == 0; // 0-indexed: 0,2,4 are odd original lines (1st,3rd,5th)
            note_line_idx += 1;

            let mut out = line.to_string();
            // Add hidden rest at start only for odd lines (or all lines if not combining)
            if !stripped.starts_with('r') && (!combined || is_odd) {
                out = out.replacen(stripped, &format!("\\once \\hide Rest r4 {stripped}"), 1);
            }
            if !re_rest_end.is_match(out.trim()) {
                out = re_break_bar
                    .replacen(&out, 1, " \\once \\hide Rest r2$1")
                    .to_string();
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Strip or replace LaTeX-style markup from lyrics content so it can be safely
/// used in LilyPond's `\lyricmode`.
fn sanitize_lyrics(content: &str) -> String {
    // Replace escaped straight quotes with directional curly quotes (safe in lyricmode).
    // Alternates between opening " (U+201C) and closing " (U+201D).
    let mut open = true;
    let mut s = String::with_capacity(content.len());
    let mut parts = content.split("\\\"");
    if let Some(first) = parts.next() {
        s.push_str(first);
    }
    for part in parts {
        s.push(if open { '\u{201c}' } else { '\u{201d}' });
        open = !open;
        s.push_str(part);
    }
    let s = Regex::new(r"\\(left|right|textit|textbf|emph)\s*")
        .unwrap()
        .replace_all(&s, "")
        .to_string();
    let s = Regex::new(r"\\u[0-9a-fA-F]{4}")
        .unwrap()
        .replace_all(&s, "")
        .to_string();
    expand_multi_breve(&s)
}

/// A U+035C (combining double breve below) joins its preceding base char to
/// the following base char. A span of K base chars connected by K-1 breves
/// (e.g. `l͜o͜n͜e`) represents one melismatic syllable.
///
/// When K ≥ 3 (i.e. 2+ breves in the span), expand to ligature halves with
/// a conjoining macron middle so the mark renders continuously:
///   c[0] FE27  c[1] FE2D  ...  c[K-2] FE2D  c[K-1] FE28
/// K=2 spans (single U+035C between two chars) are left unchanged.
fn expand_multi_breve(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\u{035C}' {
            out.push('\u{035C}');
            i += 1;
            continue;
        }
        let mut span = vec![chars[i]];
        let mut j = i + 1;
        while j + 1 < chars.len() && chars[j] == '\u{035C}' && chars[j + 1] != '\u{035C}' {
            span.push(chars[j + 1]);
            j += 2;
        }
        let k = span.len();
        if k >= 3 {
            for (idx, c) in span.iter().enumerate() {
                out.push(*c);
                let mark = if idx == 0 {
                    '\u{FE27}'
                } else if idx == k - 1 {
                    '\u{FE28}'
                } else {
                    '\u{FE2D}'
                };
                out.push(mark);
            }
            i = j;
        } else if k == 2 {
            out.push(span[0]);
            out.push('\u{035C}');
            out.push(span[1]);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Per-token widths in SVG units, used as initial estimates. Real widths
/// vary per-document due to LilyPond's spring system — the algorithm probes
/// with these defaults then calibrates a per-document scale factor.
/// r4 (hidden rest) is the coarse pad; s16 (silent skip) is the fine-tune
/// pad and saturates past ~7 per line.
const R4_WIDTH: f64 = 2.898;
const S16_WIDTH_ALONE: f64 = 0.5123;
const S16_WIDTH_AFTER_R4: f64 = 0.725;
const S16_MAX_PER_LINE: usize = 7;
/// 1 mm of spread is below print resolution (~0.57 SVG units at default
/// staff size). Used as the gate for the pass-5 iteration.
const TOLERANCE_1MM: f64 = 0.57;

/// Parse a LilyPond-rendered SVG and return one staff length (in SVG units)
/// per system. Each system has 5 horizontal `stroke-width="0.1000"` lines;
/// we sample the first of each group of 5.
fn measure_staff_lengths(svg_path: &Path) -> Vec<f64> {
    let svg = match fs::read_to_string(svg_path) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let re = Regex::new(
        r#"<line[^/]*stroke-width="0\.1000"[^/]*x1="([^"]+)"\s+y1="([^"]+)"\s+x2="([^"]+)"\s+y2="([^"]+)""#
    ).unwrap();
    let mut horiz = Vec::new();
    for cap in re.captures_iter(&svg) {
        let x1: f64 = cap[1].parse().unwrap_or(0.0);
        let y1: f64 = cap[2].parse().unwrap_or(0.0);
        let x2: f64 = cap[3].parse().unwrap_or(0.0);
        let y2: f64 = cap[4].parse().unwrap_or(0.0);
        if (y1 - y2).abs() < 1e-6 {
            horiz.push(x2 - x1);
        }
    }
    horiz.chunks(5).filter_map(|c| c.first().copied()).collect()
}

fn r4_padding(deficit: f64, width: f64) -> usize {
    if deficit <= 0.0 { 0 } else { (deficit / width).round().max(0.0) as usize }
}

/// `scale` adjusts the s16 width by the same factor we calibrated for r4 —
/// both track the same document-level spring stretch.
fn s16_padding(deficit: f64, has_r4: bool, scale: f64) -> usize {
    if deficit <= 0.0 { return 0; }
    let base = if has_r4 { S16_WIDTH_AFTER_R4 } else { S16_WIDTH_ALONE };
    let n = (deficit / (base * scale)).round().max(0.0) as usize;
    n.min(S16_MAX_PER_LINE)
}

fn spread(v: &[f64]) -> f64 {
    let max = v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let min = v.iter().cloned().fold(f64::INFINITY, f64::min);
    max - min
}

/// Insert padding tokens before each `\break` or `\bar "..."` in the combined
/// `.ly` text. Rest tokens (r4, etc.) are wrapped with `\once \hide Rest`;
/// skip tokens (s16, etc.) pass through. If the line normally ends in a
/// visible rest, padding is inserted before that rest so the rest stays at the
/// end of the music; otherwise padding is appended just before the terminator.
fn inject_padding(combined: &str, paddings: &[Vec<&'static str>]) -> String {
    let term_re = Regex::new(r#"\\break|\\bar\s+"[^"]*""#).unwrap();
    let trailing_rest_re = Regex::new(r"\br\d+\.?\s*$").unwrap();
    let mut result = String::with_capacity(combined.len() + 256);
    let mut last_end = 0;
    let mut line_idx = 0;
    for m in term_re.find_iter(combined) {
        let prev_text = &combined[last_end..m.start()];
        let term = m.as_str();
        if line_idx < paddings.len() && !paddings[line_idx].is_empty() {
            let wrapped: Vec<String> = paddings[line_idx].iter().map(|t| {
                if t.starts_with('r') {
                    format!("\\once \\hide Rest {t}")
                } else {
                    (*t).to_string()
                }
            }).collect();
            let pad_str = wrapped.join(" ");

            // Detect a visible trailing rest at the end of prev_text (a plain
            // `r<dur>` not preceded by `\once \hide Rest`).
            if let Some(rm) = trailing_rest_re.find(prev_text) {
                let rest_start = rm.start();
                let preceding = &prev_text[..rest_start];
                let is_hidden = preceding.trim_end().ends_with("Rest");
                if !is_hidden {
                    result.push_str(&prev_text[..rest_start]);
                    result.push_str(&pad_str);
                    result.push(' ');
                    result.push_str(&prev_text[rest_start..]);
                    result.push_str(term);
                    line_idx += 1;
                    last_end = m.end();
                    continue;
                }
            }
            result.push_str(prev_text.trim_end());
            result.push(' ');
            result.push_str(&pad_str);
            result.push(' ');
            result.push_str(term);
        } else {
            result.push_str(prev_text);
            result.push_str(term);
        }
        line_idx += 1;
        last_end = m.end();
    }
    result.push_str(&combined[last_end..]);
    result
}

/// Assemble a complete LilyPond `.ly` file from notes, lyrics, and an optional
/// composer credit, ready for rendering.
fn build_combined_ly(notes: &str, lyrics: &str, composer: Option<&str>, lyrics_mag: f64) -> String {
    let _ = composer;
    let header_items: Vec<String> = vec!["  tagline = ##f".into()];
    let header = format!("\\header {{\n{}\n}}", header_items.join("\n"));

    let lyrics_score = if lyrics.trim().is_empty() {
        String::new()
    } else {
        "    \\new Lyrics \\lyricsto \"melody\" { \\verse }".into()
    };

    let lyrics_font_override = if (lyrics_mag - 1.0).abs() < 1e-6 {
        String::new()
    } else {
        let thickness = 1.3 * lyrics_mag;
        let length = 0.66 * lyrics_mag;
        let y_lift = 0.5 * (lyrics_mag - 1.0);
        format!(
            "      \\override LyricText.font-size = #(magnification->font-size {lyrics_mag})\n      \
             \\override LyricHyphen.thickness = #{thickness}\n      \
             \\override LyricHyphen.length = #{length}\n      \
             \\override LyricHyphen.extra-offset = #'(0 . {y_lift})\n"
        )
    };

    // If there are no standalone | barline separators, inject \accidentalStyle forget
    // so accidentals are printed on every note (the whole piece is one long measure).
    let has_barlines = notes.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.starts_with('%') && trimmed.split_whitespace().any(|tok| tok == "|")
    });
    let notes = if has_barlines {
        notes.to_string()
    } else {
        notes.replacen("\\cadenzaOn", "\\cadenzaOn\n  \\accidentalStyle forget", 1)
    };

    format!(
        r#"\version "2.24.0"

\paper {{
  #(define fonts (set-global-fonts #:roman "FreeSerif"))
  paper-width = 1000\mm
  line-width = 1000\mm
  ragged-right = ##t
}}

{header}

{notes}

{lyrics}

\score {{
  <<
    \new Voice = "melody" {{ \melody }}
{lyrics_score}
  >>
  \layout {{
    indent = 0
    \context {{
      \Score
      \override SpacingSpanner.uniform-stretching = ##t
      \override SpacingSpanner.strict-note-spacing = ##t
    }}
    \context {{
      \Lyrics
      \override LyricText.self-alignment-X = #CENTER
      \override LyricHyphen.minimum-distance = #1.0
{lyrics_font_override}    }}
  }}
}}
"#
    )
}

/// Determine the effective number of slide parts for a song based on its
/// split style and the number of `\break`s in its notes.
fn effective_n_parts(split_style: &SplitStyle, break_count: usize) -> usize {
    if force_one_slide() {
        return 1;
    }
    match split_style {
        SplitStyle::Default | SplitStyle::MultiSlide => {
            let total_lines = break_count + 1;
            (total_lines + COMBINE_LINES_THRESHOLD - 1) / COMBINE_LINES_THRESHOLD
        }
        SplitStyle::SingleSlide | SplitStyle::CombineLines => 1,
    }
}

/// Cache of combined .ly parts keyed by (song_dir, verse, lyrics_mag_milli).
/// Invalidated per song_dir by `invalidate_song_source` when edits are saved.
static COMBINED_PARTS_CACHE: Memoize<(PathBuf, u32, u32), Vec<String>> = Memoize::new();

/// Drop every cache derived from a song's source files (`notes.ly`,
/// `lyrics_N.ly`, `song.yaml`). Use this from any save/edit path — the two
/// underlying caches always need to move together since each is a function
/// of the same source set.
pub fn invalidate_song_source(song_dir: &Path) {
    NUM_PARTS_CACHE.invalidate_where(|(d, _)| d == song_dir);
    COMBINED_PARTS_CACHE.invalidate_where(|(dir, _, _)| dir == song_dir);
}

/// Drop every cached combined-parts entry (e.g. when a global setting like
/// lyrics magnification changes). `NUM_PARTS_CACHE` is mag-independent and
/// doesn't need a global clear here.
pub fn invalidate_all_combined_cache() {
    COMBINED_PARTS_CACHE.clear();
}

/// Get cached combined .ly content parts for a verse, computing if absent.
fn get_combined_parts(song_dir: &Path, verse: u32) -> Vec<String> {
    get_combined_parts_at_mag(song_dir, verse, lyrics_magnification_milli())
}

/// Like `get_combined_parts` but at an explicit magnification, so background
/// prerender can iterate across every magnification without touching global
/// state shared with the foreground render path.
fn get_combined_parts_at_mag(song_dir: &Path, verse: u32, mag_milli: u32) -> Vec<String> {
    COMBINED_PARTS_CACHE.get_or_init(
        (song_dir.to_path_buf(), verse, mag_milli),
        || build_combined_parts_for_verse_at_mag(song_dir, verse, mag_milli),
    )
}

/// Return the path to the notes file for a given verse.
/// Uses `notes_N.ly` if it exists, otherwise falls back to `notes.ly`.
pub fn notes_path_for_verse(song_dir: &Path, verse: u32) -> PathBuf {
    let verse_specific = song_dir.join(format!("notes_{verse}.ly"));
    if verse_specific.exists() { verse_specific } else { song_dir.join("notes.ly") }
}

/// Build the combined .ly content parts for a verse.
/// Returns empty Vec if notes.ly doesn't exist.
fn build_combined_parts_for_verse_at_mag(
    song_dir: &Path,
    verse: u32,
    mag_milli: u32,
) -> Vec<String> {
    let notes_file = notes_path_for_verse(song_dir, verse);
    let lyrics = song_dir.join(format!("lyrics_{verse}.ly"));

    if !notes_file.exists() {
        return Vec::new();
    }

    let raw_notes = match fs::read_to_string(&notes_file) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };

    let meta = read_song_meta(song_dir);
    let break_count = raw_notes.matches("\\break").count();
    let n_parts = effective_n_parts(&meta.split_style, break_count);

    let raw_lyrics = if lyrics.exists() {
        sanitize_lyrics(&fs::read_to_string(&lyrics).unwrap_or_default())
    } else {
        String::new()
    };

    let lyrics_mag = mag_milli as f64 / 1000.0;

    if n_parts > 1 {
        let total_lines = count_note_lines(&raw_notes);
        let note_parts = split_notes(&raw_notes, n_parts);
        let lyric_parts = split_lyrics(&raw_lyrics, n_parts, total_lines);

        note_parts.iter().zip(lyric_parts.iter()).map(|(notes, lyrics)| {
            let modified = modify_notes(notes, false);
            // Only show composer on the first part
            let comp = if notes == &note_parts[0] { meta.composer.as_deref() } else { None };
            build_combined_ly(&modified, lyrics, comp, lyrics_mag)
        }).collect()
    } else {
        // Single part: apply modify_notes (combining / hidden rests)
        let force_combine = meta.split_style == SplitStyle::CombineLines;
        let notes_content = modify_notes(&raw_notes, force_combine);
        vec![build_combined_ly(&notes_content, &raw_lyrics, meta.composer.as_deref(), lyrics_mag)]
    }
}

/// Memoizes `num_parts_for_verse` results. Keyed by (song_dir, verse).
/// Invalidated by `invalidate_song_source` when notes.ly or song.yaml changes.
static NUM_PARTS_CACHE: Memoize<(PathBuf, u32), usize> = Memoize::new();

/// Return the number of parts (slides) needed for a verse.
/// Magnification-independent — derived purely from `notes.ly` break count and
/// the song's split style. Result is memoized across calls; invalidate via
/// `invalidate_song_source` when the underlying files change.
pub fn num_parts_for_verse(song_dir: &Path, verse: u32) -> usize {
    NUM_PARTS_CACHE.get_or_init((song_dir.to_path_buf(), verse), || {
        let notes_file = notes_path_for_verse(song_dir, verse);
        let Ok(raw_notes) = fs::read_to_string(&notes_file) else {
            return 1;
        };
        let meta = read_song_meta(song_dir);
        let break_count = raw_notes.matches("\\break").count();
        effective_n_parts(&meta.split_style, break_count)
    })
}

/// Check whether a cached SVG exists at the *current* magnification.
pub fn is_svg_current(song_dir: &Path, verse: u32, part: u32) -> bool {
    is_svg_current_at_mag(song_dir, verse, part, lyrics_magnification_milli())
}

/// Check whether a cached SVG exists at an explicit magnification.
pub fn is_svg_current_at_mag(song_dir: &Path, verse: u32, part: u32, mag_milli: u32) -> bool {
    let parts = get_combined_parts_at_mag(song_dir, verse, mag_milli);
    if let Some(combined) = parts.get(part as usize) {
        let target = cached_svg_path(combined);
        target.exists() || try_resurrect_from_old_cache(&target)
    } else {
        false
    }
}

/// Return the cached SVG path for a verse part if it exists, for loading.
pub fn svg_path_for_verse(song_dir: &Path, verse: u32, part: u32) -> Option<PathBuf> {
    let parts = get_combined_parts(song_dir, verse);
    let combined = parts.get(part as usize)?;
    let path = cached_svg_path(combined);
    if path.exists() || try_resurrect_from_old_cache(&path) {
        Some(path)
    } else {
        None
    }
}

/// Render the SVG for a given verse part at an explicit magnification.
/// Background prerendering uses this directly so foreground and background
/// renders can target different magnifications concurrently.
/// `queued_after` is the prefetch backlog at the moment this render started,
/// included in the progress log line so the user can gauge how much is left.
pub fn render_svg_at_mag(
    song_dir: &Path,
    verse: u32,
    part: u32,
    mag_milli: u32,
    queued_after: usize,
) -> Result<(), String> {
    let notes = song_dir.join("notes.ly");
    if !notes.exists() {
        return Err("notes.ly not found".into());
    }

    let parts = get_combined_parts_at_mag(song_dir, verse, mag_milli);
    let n_parts = parts.len();
    let combined = parts.get(part as usize)
        .ok_or("Failed to build combined .ly")?;
    let svg_out = cached_svg_path(combined);

    // Already cached (or resurrected from a previous version's cache).
    if svg_out.exists() || try_resurrect_from_old_cache(&svg_out) {
        crate::lyric_check::check(song_dir, verse, part, &svg_out, n_parts);
        return Ok(());
    }

    let dir_name = song_dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    eprintln!("Rendering {dir_name}/{verse} part {part}... ({queued_after} queued)");

    let cache_dir = svg_cache_dir();
    fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("Failed to create cache dir: {e}"))?;

    let hash = content_hash(combined);
    let combined_ly = cache_dir.join(format!("_combined_{hash}.ly"));
    // Render passes write to a temp path so other threads checking
    // `cached_svg_path(...).exists()` don't see partially-padded intermediate
    // output between passes. Only the final pass renames into `svg_out`.
    let tmp_stem = cache_dir.join(format!("_tmp_{hash}"));
    let tmp_svg = tmp_stem.with_extension("svg");

    let run_pass = |content: &str| -> Result<(), String> {
        fs::write(&combined_ly, content)
            .map_err(|e| format!("Failed to write combined .ly: {e}"))?;
        #[allow(unused_mut)]
        let mut cmd = Command::new(lilypond_bin());
        cmd.args(["-dbackend=svg", "-dcrop", "-o"])
            .arg(&tmp_stem)
            .arg(&combined_ly)
            .current_dir(&cache_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        match cmd.output() {
            Ok(out) if out.status.success() => {
                let cropped = tmp_stem.with_extension("cropped.svg");
                if cropped.exists() {
                    let _ = fs::rename(&cropped, &tmp_svg);
                }
                Ok(())
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                eprintln!("lilypond failed for {dir_name}/{verse} part {part}: {stderr}");
                Err(stderr)
            }
            Err(e) => {
                let msg = format!("Failed to run lilypond: {e}");
                eprintln!("{msg}");
                Err(msg)
            }
        }
    };

    let cleanup = || {
        if KEEP_RENDER_INTERMEDIATES {
            return;
        }
        let _ = fs::remove_file(&tmp_svg);
        let _ = fs::remove_file(tmp_stem.with_extension("svg"));
        let _ = fs::remove_file(tmp_stem.with_extension("cropped.svg"));
        let _ = fs::remove_file(&combined_ly);
    };

    if let Err(e) = run_pass(combined) {
        cleanup();
        return Err(e);
    }

    // Uniform-staves padding: up to five LilyPond passes to align all staves
    // to the longest natural staff:
    //   1. Render unpadded; measure natural lengths.
    //   2. Probe: pad with rough r4 counts using default R4_WIDTH; measure
    //      to calibrate the actual per-r4 width for THIS document.
    //   3. If calibrated counts differ from the probe, re-render with them.
    //   4. s16 fine-tune, scaling s16 widths by the same calibrated factor.
    //   5. If spread is still over ~1 mm, iterate s16 using per-line observed
    //      widths from pass 4.
    // Each pass is skipped when its preconditions don't apply. All passes
    // write to `tmp_svg`; the final result is moved into `svg_out` below.
    'pad: {
        let l0 = measure_staff_lengths(&tmp_svg);
        if l0.len() < 2 || spread(&l0) <= 0.01 { break 'pad; }

        let target = l0.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let mut r4_counts: Vec<usize> =
            l0.iter().map(|&l| r4_padding(target - l, R4_WIDTH)).collect();
        let mut scale = 1.0_f64;
        let mut l1 = l0.clone();

        if r4_counts.iter().any(|&n| n > 0) {
            // Pass 2: probe with the default R4_WIDTH so we can observe the
            // real per-r4 width of THIS document (it varies 2.9..5.7 across
            // docs due to LilyPond's spring system; a fixed constant is
            // unreliable).
            let paddings: Vec<Vec<&'static str>> =
                r4_counts.iter().map(|&n| vec!["r4"; n]).collect();
            let padded = inject_padding(combined, &paddings);
            if let Err(e) = run_pass(&padded) { cleanup(); return Err(e); }
            l1 = measure_staff_lengths(&tmp_svg);
            if l1.len() != l0.len() { break 'pad; }

            // Calibrate per-r4 width from observed lengthening.
            let samples: Vec<f64> = (0..l0.len())
                .filter(|&i| r4_counts[i] > 0)
                .map(|i| (l1[i] - l0[i]) / r4_counts[i] as f64)
                .collect();
            let w_r4 = if samples.is_empty() {
                R4_WIDTH
            } else {
                samples.iter().sum::<f64>() / samples.len() as f64
            };
            scale = w_r4 / R4_WIDTH;

            // Pass 3: re-pad with calibrated width. Target the natural max
            // so per-line overshoot in pass 2 doesn't inflate the target.
            let new_r4: Vec<usize> =
                l0.iter().map(|&l| r4_padding(target - l, w_r4)).collect();
            if new_r4 != r4_counts {
                let p: Vec<Vec<&'static str>> =
                    new_r4.iter().map(|&n| vec!["r4"; n]).collect();
                let padded = inject_padding(combined, &p);
                if let Err(e) = run_pass(&padded) { cleanup(); return Err(e); }
                l1 = measure_staff_lengths(&tmp_svg);
                if l1.len() != l0.len() { break 'pad; }
                r4_counts = new_r4;
            }
        }

        if spread(&l1) <= 0.01 { break 'pad; }

        // Pass 4: s16 fine-tune, using the r4-calibrated scale.
        let target1 = l1.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let s16_counts: Vec<usize> = l1.iter().enumerate()
            .map(|(i, &l)| s16_padding(target1 - l, r4_counts[i] > 0, scale))
            .collect();
        if s16_counts.iter().all(|&n| n == 0) { break 'pad; }
        let p4: Vec<Vec<&'static str>> = (0..r4_counts.len()).map(|i| {
            let mut v = vec!["r4"; r4_counts[i]];
            v.extend(vec!["s16"; s16_counts[i]]);
            v
        }).collect();
        let padded4 = inject_padding(combined, &p4);
        if let Err(e) = run_pass(&padded4) { cleanup(); return Err(e); }

        // Pass 5: if spread is still over 1 mm, iterate s16 using per-line
        // observed widths. s16 width is nonlinear per-line, so the
        // r4-calibrated scale doesn't always nail it on the first try.
        let l2 = measure_staff_lengths(&tmp_svg);
        if l2.len() != l1.len() || spread(&l2) <= TOLERANCE_1MM { break 'pad; }
        let target2 = l2.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let additional: Vec<usize> = (0..l2.len()).map(|i| {
            let deficit = target2 - l2[i];
            if deficit <= 0.0 { return 0; }
            // Prefer observed s16 width if we have a sample for this line.
            let w_s16 = if s16_counts[i] > 0 && l2[i] > l1[i] {
                (l2[i] - l1[i]) / s16_counts[i] as f64
            } else {
                let base = if r4_counts[i] > 0 { S16_WIDTH_AFTER_R4 } else { S16_WIDTH_ALONE };
                base * scale
            };
            let n = if w_s16 > 0.0 { (deficit / w_s16).round().max(0.0) as usize } else { 0 };
            n.min(S16_MAX_PER_LINE.saturating_sub(s16_counts[i]))
        }).collect();
        if additional.iter().all(|&n| n == 0) { break 'pad; }
        let new_s16: Vec<usize> = (0..s16_counts.len())
            .map(|i| s16_counts[i] + additional[i])
            .collect();
        let p5: Vec<Vec<&'static str>> = (0..r4_counts.len()).map(|i| {
            let mut v = vec!["r4"; r4_counts[i]];
            v.extend(vec!["s16"; new_s16[i]]);
            v
        }).collect();
        let padded5 = inject_padding(combined, &p5);
        if let Err(e) = run_pass(&padded5) { cleanup(); return Err(e); }
    }

    // Gzip-compress the rendered SVG into the cached path. usvg auto-detects
    // the gzip magic bytes when reading, so .svgz works without any other
    // changes on the read side. Write to a temp file and rename for atomicity.
    let svg_bytes = match fs::read(&tmp_svg) {
        Ok(b) => b,
        Err(e) => {
            cleanup();
            return Err(format!("Failed to read rendered SVG: {e}"));
        }
    };
    let svgz_tmp = svg_out.with_extension("svgz.tmp");
    {
        use std::io::Write;
        let file = match fs::File::create(&svgz_tmp) {
            Ok(f) => f,
            Err(e) => {
                cleanup();
                return Err(format!("Failed to create svgz tmp: {e}"));
            }
        };
        let mut enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        if let Err(e) = enc.write_all(&svg_bytes).and_then(|_| enc.finish().map(|_| ())) {
            let _ = fs::remove_file(&svgz_tmp);
            cleanup();
            return Err(format!("Failed to gzip SVG: {e}"));
        }
    }
    if let Err(e) = fs::rename(&svgz_tmp, &svg_out) {
        let _ = fs::remove_file(&svgz_tmp);
        cleanup();
        return Err(format!("Failed to publish SVG: {e}"));
    }
    cleanup();

    crate::lyric_check::check(song_dir, verse, part, &svg_out, n_parts);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        beam_slurred_eighths, init_svg_cache_dir, purge_old_cache_dirs, try_resurrect_from_old_cache,
    };
    use std::fs;

    #[test]
    fn resurrects_matching_svgz_and_purges_rest() {
        let tmp = std::env::temp_dir().join(format!("bop-svg-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let legacy = tmp.join("svg");
        let stale = tmp.join("svg-20240101");
        let unrelated = tmp.join("lilypond-bin");
        for d in [&legacy, &stale, &unrelated] {
            fs::create_dir_all(d).unwrap();
        }
        // A hash that the new version still wants, sitting in a stale dir.
        fs::write(stale.join("deadbeef.svgz"), b"old-payload").unwrap();
        // A hash the new version no longer produces — should be purged.
        fs::write(legacy.join("orphan.svgz"), b"orphan").unwrap();
        fs::write(unrelated.join("keep"), b"x").unwrap();

        let dir = init_svg_cache_dir(&tmp, "20260429");

        assert_eq!(dir, tmp.join("svg-20260429"));
        // Old dirs are not deleted on init — they stay until purge.
        assert!(legacy.exists(), "old dir must remain until purge");
        assert!(stale.exists(), "old dir must remain until purge");
        assert!(unrelated.exists(), "unrelated dir must not be touched");

        // Pretend the new pipeline asks for the still-valid hash.
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("deadbeef.svgz");
        assert!(try_resurrect_from_old_cache(&target));
        assert!(target.exists(), "file moved into new dir");
        assert!(!stale.join("deadbeef.svgz").exists(), "old copy removed");

        // Once the prefetch queue has drained, stale dirs (with leftover orphan) go.
        purge_old_cache_dirs();
        assert!(!legacy.exists(), "legacy svg/ purged");
        assert!(!stale.exists(), "stale svg-20240101/ purged");
        assert!(unrelated.exists(), "unrelated dir must not be touched");

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn beams_slurred_eighth_pairs() {
        assert_eq!(beam_slurred_eighths("c8( a8)"), "c8[( a8])");
        assert_eq!(beam_slurred_eighths("f8( g8) a4."), "f8[( g8]) a4.");
        assert_eq!(beam_slurred_eighths("a8( b8) c8( d8)"), "a8[( b8]) c8[( d8])");
    }

    #[test]
    fn skips_slurs_with_more_than_two_notes() {
        assert_eq!(beam_slurred_eighths("a8( b8 c8)"), "a8( b8 c8)");
        assert_eq!(
            beam_slurred_eighths("b8( c8 d8 g,8 c4)"),
            "b8( c8 d8 g,8 c4)"
        );
        assert_eq!(beam_slurred_eighths("c4( a8 b8)"), "c4( a8 b8)");
    }

    #[test]
    fn leaves_non_eighth_slurs_alone() {
        assert_eq!(beam_slurred_eighths("a8( b4)"), "a8( b4)");
        assert_eq!(beam_slurred_eighths("a4( b4)"), "a4( b4)");
        assert_eq!(beam_slurred_eighths("a8.( b8)"), "a8.( b8)");
    }

    #[test]
    fn idempotent_when_already_beamed() {
        assert_eq!(beam_slurred_eighths("a8[( b8])"), "a8[( b8])");
    }

    #[test]
    fn leaves_manual_beams_alone() {
        // Manual beam on a 3-note slur — must not be touched or double-beamed
        assert_eq!(beam_slurred_eighths("a8[( b8 c8])"), "a8[( b8 c8])");
        // Manual beam on the eighth-run inside a mixed slur
        assert_eq!(
            beam_slurred_eighths("b8[( c8 d8 g,8] c4)"),
            "b8[( c8 d8 g,8] c4)"
        );
        // Manual beam starting mid-slur
        assert_eq!(beam_slurred_eighths("c4( a8[ b8])"), "c4( a8[ b8])");
    }

    #[test]
    fn auto_beams_pair_alongside_manual_beam() {
        // First slur is manually beamed (3 notes); second pair should auto-beam
        assert_eq!(
            beam_slurred_eighths("a8[( b8 c8]) d8( e8)"),
            "a8[( b8 c8]) d8[( e8])"
        );
    }

    #[test]
    fn song_meta_round_trip_keeps_unknown_keys() {
        let yaml = "composer: Johann Crüger, 1653\ntune: Oblation\nsplit_style: default\nverified:\n  1: 1\n";
        let meta: super::SongMeta = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(meta.tune.as_deref(), Some("Oblation"));
        let again: serde_yaml::Value = serde_yaml::from_str(&serde_yaml::to_string(&meta).unwrap()).unwrap();
        assert_eq!(again, serde_yaml::from_str::<serde_yaml::Value>(yaml).unwrap());
    }
}
