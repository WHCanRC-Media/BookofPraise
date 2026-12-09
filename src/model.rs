use clap::Parser;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use gtk4 as gtk;
use gtk::gdk;

use crate::rendering::DEFAULT_RENDER_WIDTH;

/// When true, `base_dir` resolves to the platform data directory instead of cwd/exe.
static USE_DATA_DIR: AtomicBool = AtomicBool::new(false);

/// Call once at startup when `--update` is set so that `base_dir` and the
/// updater use the platform data directory (`%APPDATA%\bop` / `~/.local/share/bop`).
pub fn enable_data_dir_mode() {
    USE_DATA_DIR.store(true, Ordering::Relaxed);
}

pub fn data_dir_mode() -> bool {
    USE_DATA_DIR.load(Ordering::Relaxed)
}

// ── CLI ─────────────────────────────────────────────────────────────

/// Book of Praise — hymn and psalm display application
#[derive(Parser)]
#[command(version, about)]
pub struct Cli {
    /// Psalm numbers to load on startup (repeatable), e.g. `42` or `4a`
    #[arg(long, value_name = "NUM")]
    pub psalm: Vec<SongNum>,

    /// Hymn numbers to load on startup (repeatable), e.g. `7` or `a1`
    #[arg(long, value_name = "NUM")]
    pub hymn: Vec<SongNum>,

    /// Check for updates on startup
    #[arg(long, default_value_t = cfg!(feature = "auto-update"))]
    pub update: bool,

    /// Force rendering every verse onto a single slide, overriding per-song split style.
    #[arg(long)]
    pub force_one_slide: bool,

    /// Open the editor panel on startup.
    #[arg(long)]
    pub editor: bool,
}

// ── Data model ──────────────────────────────────────────────────────

/// A song's number as the book prints it: digits with an optional letter on
/// either side. The Book of Praise numbers its songs plainly (Psalm 42), but
/// the Authorized Augment numbers its alternative psalms with a trailing
/// letter (Psalm 4A) and its additional hymns with a leading one (Hymn A1), so
/// a bare integer can no longer stand in for a song number.
///
/// Ordering puts a plain number before a lettered one, which files Psalm 4A
/// directly after Psalm 4 and the whole Hymn A series after the plain hymns.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct SongNum {
    /// Letter printed before the digits, as in Hymn A1. Stored lowercase.
    pub prefix: Option<char>,
    pub num: u32,
    /// Letter printed after the digits, as in Psalm 4A. Stored lowercase.
    pub suffix: Option<char>,
}

impl SongNum {
    /// The number as it appears in a song folder name: lowercase, no
    /// separators, e.g. `4a` in `psalm4a` or `a1` in `hymna1`.
    pub fn dir_component(&self) -> String {
        let mut s = String::new();
        if let Some(c) = self.prefix {
            s.push(c);
        }
        s.push_str(&self.num.to_string());
        if let Some(c) = self.suffix {
            s.push(c);
        }
        s
    }

    /// The plain number, if this song has no letter on it. Used where a rule
    /// is written in terms of the original numbering, such as hymn tracking.
    pub fn as_plain(&self) -> Option<u32> {
        (self.prefix.is_none() && self.suffix.is_none()).then_some(self.num)
    }
}

impl std::fmt::Display for SongNum {
    /// Renders the number the way the book prints it, with the letter
    /// capitalised: `4A`, `A1`, `42`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(c) = self.prefix {
            write!(f, "{}", c.to_ascii_uppercase())?;
        }
        write!(f, "{}", self.num)?;
        if let Some(c) = self.suffix {
            write!(f, "{}", c.to_ascii_uppercase())?;
        }
        Ok(())
    }
}

impl std::str::FromStr for SongNum {
    type Err = String;

    /// Accepts `42`, `4a`, `4A`, `a1` and `A1`, so both the typed entry and
    /// `--psalm 4a` take the book's own numbering in either case.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let bytes = s.as_bytes();
        let mut i = 0;
        let mut prefix = None;
        if let Some(&b) = bytes.first() {
            if b.is_ascii_alphabetic() {
                prefix = Some((b as char).to_ascii_lowercase());
                i = 1;
            }
        }
        let digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits_start {
            return Err(format!("`{s}` has no song number in it"));
        }
        let num = s[digits_start..i]
            .parse::<u32>()
            .map_err(|e| format!("`{s}`: {e}"))?;
        let mut suffix = None;
        if i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            suffix = Some((bytes[i] as char).to_ascii_lowercase());
            i += 1;
        }
        if i != bytes.len() {
            return Err(format!("`{s}` is not a song number"));
        }
        if prefix.is_some() && suffix.is_some() {
            return Err(format!("`{s}` has a letter on both sides"));
        }
        Ok(SongNum { prefix, num, suffix })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum SongType {
    Psalm,
    Hymn,
}

impl SongType {
    /// Return the filesystem prefix for this song type (e.g. `"psalm"` or `"hymn"`).
    pub fn prefix(self) -> &'static str {
        match self {
            SongType::Psalm => "psalm",
            SongType::Hymn => "hymn",
        }
    }

    /// Return a human-readable label like `"Psalm 42"`, `"Psalm 4A"` or `"Hymn A1"`.
    pub fn label(self, num: SongNum) -> String {
        match self {
            SongType::Psalm => format!("Psalm {num}"),
            SongType::Hymn => format!("Hymn {num}"),
        }
    }
}

pub struct SongLibrary {
    psalms: BTreeMap<SongNum, Vec<u32>>,
    hymns: BTreeMap<SongNum, Vec<u32>>,
}

impl SongLibrary {
    /// Scan a directory for psalm and hymn subdirectories, building a mapping
    /// from song number to available verse numbers.
    pub fn scan(dir: &Path) -> Self {
        let mut psalms = BTreeMap::new();
        let mut hymns = BTreeMap::new();

        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let (map, prefix) = if let Some(rest) = name.strip_prefix("psalm") {
                (&mut psalms, rest)
            } else if let Some(rest) = name.strip_prefix("hymn") {
                (&mut hymns, rest)
            } else {
                continue;
            };
            if let Ok(num) = prefix.parse::<SongNum>() {
                let verses = scan_verses(&entry.path());
                if !verses.is_empty() {
                    map.insert(num, verses);
                }
            }
        }

        SongLibrary { psalms, hymns }
    }

    /// Look up the available verses for a song by type and number.
    pub fn get(&self, song_type: SongType, num: SongNum) -> Option<&Vec<u32>> {
        match song_type {
            SongType::Psalm => self.psalms.get(&num),
            SongType::Hymn => self.hymns.get(&num),
        }
    }

    /// Iterate every song in the library: psalms first, then hymns, each in
    /// numeric order. Yields `(prefix, num, verses)`.
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, SongNum, &Vec<u32>)> {
        self.psalms.iter().map(|(n, v)| ("psalm", *n, v))
            .chain(self.hymns.iter().map(|(n, v)| ("hymn", *n, v)))
    }
}

/// Scan a song directory for verse numbers by examining image files and LilyPond sources.
fn scan_verses(dir: &Path) -> Vec<u32> {
    let mut verses = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let stem = Path::new(&name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();

        // Image files: "1.svg", "2a.png", etc.
        let num_str: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(v) = num_str.parse::<u32>() {
            verses.insert(v);
            continue;
        }
        // LilyPond source: "lyrics_1.ly"
        if let Some(rest) = stem.strip_prefix("lyrics_") {
            if let Ok(v) = rest.parse::<u32>() {
                verses.insert(v);
            }
        }
    }
    verses.into_iter().collect()
}

/// Record usage of a tracked Psalm or Hymn to a log file. Each entry is
/// recorded once per day. The file path is taken from the `HYMN_USAGE_TXT`
/// environment variable, defaulting to `<data_dir>/HymnUsage.txt`.
/// Comment out match brances that are unused to prevent issues.
fn record_hymn_usage(song_type: SongType, num: SongNum) {
    let is_tracked = match (song_type, num.prefix, num.suffix) {
        // 1. Standard Psalms (e.g., Psalm 13)
        // (SongType::Psalm, None, None) => matches!(num.num, 13),
		
        // 2. Standard Hymns (e.g., Hymn 38)
        (SongType::Hymn, None, None) => matches!(num.num, 38 | 50 | 79),

        // 3. Alternate Psalms with suffix (e.g., Psalm 13A)
        (SongType::Psalm, None, Some(_)) => matches!(num.num, 13),

        // 4. Alternate Hymns with prefix (e.g., Hymn A13)
        (SongType::Hymn, Some(_), None) => matches!(num.num, 5 | 13 | 14 | 15 | 17 | 25 | 30 | 31),

        _ => false,
    };

    if !is_tracked {
        return;
    }

    let path = std::env::var("HYMN_USAGE_TXT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let dir = crate::render_ly::data_dir();
            let _ = std::fs::create_dir_all(&dir);
            dir.join("HymnUsage.txt")
        });
    let path = path.to_string_lossy().to_string();

    // Format date as Mon-DD-YYYY to match the legacy web app format
    let now = std::time::SystemTime::now();
    let secs = now
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = secs / 86400;
    let (year, month, day) = epoch_days_to_date(days);
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let type_code = match song_type {
        SongType::Psalm => 'P',
        SongType::Hymn => 'H',
    };
    let entry = format!(
        "{}-{:02}-{} {}{}",
        months[month as usize - 1],
        day,
        year,
        type_code,
        num
    );

    let contents = std::fs::read_to_string(&path).unwrap_or_default();
    if contents.lines().any(|line| line.trim() == entry) {
        return;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path);
    if let Ok(ref mut f) = file {
        use std::io::Write;
        let _ = writeln!(f, "{entry}");
    }
}

/// Convert days since Unix epoch to (year, month, day).
pub fn epoch_days_to_date(days: u64) -> (u64, u64, u64) {
    // Civil calendar algorithm from http://howardhinnant.github.io/date_algorithms.html
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[derive(Clone)]
pub struct LiturgyEntry {
    pub song_name: String,
    pub song_dir: String,
    pub verses: Vec<u32>,
}

#[derive(Clone)]
pub struct Slide {
    pub title: String,
    pub all_verses: Vec<u32>,
    pub current_verse: u32,
    pub part: u32,
    pub path: PathBuf,
    pub song_dir: PathBuf,
}

/// `(song_dir, verse, part, render_width)` — the GTK texture cache. Shape
/// matches `RenderKey` except the last field is the pixel width we
/// rasterized at (resvg output is per-width), not the lilypond magnification.
pub type CacheKey = (PathBuf, u32, u32, u32);
/// `(song_dir, verse, part, mag_milli)` — every render is keyed by mag so
/// background prerender at one mag and foreground at another don't clash.
pub type RenderKey = (PathBuf, u32, u32, u32);

pub struct AppState {
    pub songs_dir: PathBuf,
    pub library: SongLibrary,
    pub liturgy: Vec<LiturgyEntry>,
    pub slides: Vec<Slide>,
    pub current_slide: usize,
    pub render_width: u32,
    pub texture_cache: HashMap<CacheKey, gdk::Texture>,
    pub rendering: HashSet<RenderKey>,
    pub render_errors: HashMap<RenderKey, String>,
    /// Background prerender candidates bucketed by priority tier (lower index
    /// = higher priority). "Common mag" is 1.0×–2.0×, the range people use
    /// day-to-day; 0.5× and 2.1×+ are long-tail.
    ///   0: liturgy slide AND current mag
    ///   1: liturgy slide AND other common mag
    ///   2: liturgy slide AND other long-tail mag
    ///   3: not liturgy AND current mag
    ///   4: not liturgy AND other common mag
    ///   5: not liturgy AND other long-tail mag
    /// Within each tier the order is FIFO (push_back, pop_front).
    pub prefetch_tiers: [VecDeque<RenderKey>; 6],
    /// At most one background prefetch render runs at a time.
    pub prefetch_in_flight: Option<RenderKey>,
    /// Song dirs that had edits saved this session (for email-patch-on-close).
    pub edited_song_dirs: HashSet<PathBuf>,
    /// Temp directory holding original file snapshots (created on first edit).
    pub originals_dir: Option<tempfile::TempDir>,
}

impl AppState {
    /// Initialize application state from CLI arguments. Loads the song library,
    /// adds any songs specified on the command line, and builds the initial
    /// slide list.
    pub fn new(cli: &Cli) -> Self {
        let songs_dir = base_dir();
        let library = SongLibrary::scan(&songs_dir);

        let mut state = AppState {
            songs_dir,
            library,
            liturgy: Vec::new(),
            slides: Vec::new(),
            current_slide: 0,
            render_width: DEFAULT_RENDER_WIDTH,
            texture_cache: HashMap::new(),
            rendering: HashSet::new(),
            render_errors: HashMap::new(),
            prefetch_tiers: Default::default(),
            prefetch_in_flight: None,
            edited_song_dirs: HashSet::new(),
            originals_dir: None,
        };

        // Load songs from CLI
        for &n in &cli.psalm {
            state.add_song(SongType::Psalm, n);
        }
        for &n in &cli.hymn {
            state.add_song(SongType::Hymn, n);
        }
        state.rebuild_slides();
        state
    }

    /// Re-bucket the prefetch tiers from scratch.
    ///
    /// Enumerates every `(song_dir, verse, part, mag_milli)` derivable from
    /// the library and `render_ly::MAGNIFICATIONS_MILLI`, assigns each a tier
    /// based on the current liturgy and current global magnification, and
    /// pushes it onto the back of the appropriate tier's deque. Already-cached
    /// items are not filtered here — the pump skips them at pop time, which
    /// avoids a startup-blocking O(library × mag) combined-`.ly` build pass.
    pub fn rebuild_prefetch_tiers(&mut self) {
        for tier in &mut self.prefetch_tiers {
            tier.clear();
        }
        let current_mag = crate::render_ly::lyrics_magnification_milli();
        let liturgy_set: HashSet<(PathBuf, u32, u32)> = self
            .slides
            .iter()
            .map(|s| (s.song_dir.clone(), s.current_verse, s.part))
            .collect();

        // Library order: psalms, then hymns, each numeric. Liturgy slide order
        // is implicit by checking against `liturgy_set`. Within each tier,
        // items appear in (library × mag) iteration order.
        for (prefix, num, verses) in self.library.entries() {
            let song_dir = self.songs_dir.join(format!("{prefix}{}", num.dir_component()));
            for &v in verses {
                let n_parts = crate::render_ly::num_parts_for_verse(&song_dir, v);
                for part in 0..n_parts {
                    let part = part as u32;
                    let in_liturgy = liturgy_set.contains(&(song_dir.clone(), v, part));
                    for &mag in crate::render_ly::MAGNIFICATIONS_MILLI {
                        let is_current_mag = mag == current_mag;
                        // 1.0×–2.0× covers the magnifications people actually
                        // use day-to-day — render those before the long-tail
                        // 0.5× and 2.1×+ values within each liturgy bucket.
                        let common_mag = (1000..=2000).contains(&mag);
                        let tier = match (in_liturgy, is_current_mag, common_mag) {
                            (true,  true,  _)     => 0,
                            (true,  false, true)  => 1,
                            (true,  false, false) => 2,
                            (false, true,  _)     => 3,
                            (false, false, true)  => 4,
                            (false, false, false) => 5,
                        };
                        self.prefetch_tiers[tier].push_back((
                            song_dir.clone(),
                            v,
                            part,
                            mag,
                        ));
                    }
                }
            }
        }
    }

    /// Add all verses of a song to the liturgy. Returns `true` if the song was found.
    pub fn add_song(&mut self, song_type: SongType, num: SongNum) -> bool {
        if let Some(verses) = self.library.get(song_type, num).cloned() {
            record_hymn_usage(song_type, num);
            self.liturgy.push(LiturgyEntry {
                song_name: song_type.label(num),
                song_dir: format!("{}{}", song_type.prefix(), num.dir_component()),
                verses,
            });
            true
        } else {
            false
        }
    }

    /// Add specific verses of a song to the liturgy and rebuild the slide list.
    pub fn add_song_with_verses(&mut self, song_type: SongType, num: SongNum, verses: Vec<u32>) {
        if verses.is_empty() {
            return;
        }
        record_hymn_usage(song_type, num);
        self.liturgy.push(LiturgyEntry {
            song_name: song_type.label(num),
            song_dir: format!("{}{}", song_type.prefix(), num.dir_component()),
            verses,
        });
        self.rebuild_slides();
    }
	/// Remove the liturgy entry corresponding to the currently displayed slide
    /// and rebuild the slide list.
    pub fn remove_current_song(&mut self) {
        let Some(current) = self.slides.get(self.current_slide) else {
            return;
        };
        let target_dir = current
            .song_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let target_verses = &current.all_verses;

        if let Some(pos) = self
            .liturgy
            .iter()
            .position(|e| e.song_dir == target_dir && &e.verses == target_verses)
        {
            self.liturgy.remove(pos);
            self.rebuild_slides();
        }
    }
    /// Rebuild the flat slide list from the current liturgy entries, resolving
    /// each verse to its image files on disk. Clears all caches and attempts
    /// to preserve the current slide position.
    pub fn rebuild_slides(&mut self) {
        let prev = self.slides.get(self.current_slide).cloned();
        self.slides.clear();
        self.texture_cache.clear();
        self.rendering.clear();
        self.render_errors.clear();
        self.current_slide = 0;

        for entry in &self.liturgy {
            for &v in &entry.verses {
                let dir = self.songs_dir.join(&entry.song_dir);
                let mut files: Vec<(PathBuf, u32)> = Vec::new();

                if dir.join("notes.ly").exists() && dir.join(format!("lyrics_{v}.ly")).exists() {
                    let n_parts = crate::render_ly::num_parts_for_verse(&dir, v);
                    let suffixes = ["", "a", "b", "c"];
                    for part in 0..n_parts {
                        let suffix = if n_parts > 1 { suffixes.get(part).unwrap_or(&"") } else { &"" };
                        files.push((dir.join(format!("{v}{suffix}.svg")), part as u32));
                    }
                }

                for (path, part) in files {
                    self.slides.push(Slide {
                        title: entry.song_name.clone(),
                        all_verses: entry.verses.clone(),
                        current_verse: v,
                        part,
                        path,
                        song_dir: dir.clone(),
                    });
                }
            }
        }

        // Restore position after rebuild
        if let Some(prev) = prev {
            if let Some(idx) = self
                .slides
                .iter()
                .position(|s| s.title == prev.title && s.current_verse == prev.current_verse)
            {
                self.current_slide = idx;
            }
        }

        // Liturgy membership changed → re-bucket every prefetch candidate so
        // newly-added liturgy slides get tier-0/1 priority and removed ones
        // drop back to tier-2/3.
        self.rebuild_prefetch_tiers();
    }

    /// Move the current slide index by `delta`, clamping to valid bounds.
    pub fn navigate(&mut self, delta: isize) {
        if self.slides.is_empty() {
            return;
        }
        let new = self.current_slide as isize + delta;
        self.current_slide = new.clamp(0, self.slides.len() as isize - 1) as usize;
    }

    /// Drop every cache entry tied to a specific verse/part of a song. Use
    /// when lyrics for that verse changed but the slide count is unaffected.
    pub fn invalidate_verse(&mut self, song_dir: &Path, verse: u32, part: u32) {
        crate::render_ly::invalidate_song_source(song_dir);
        self.texture_cache.retain(|k, _| k.0 != song_dir || k.1 != verse || k.2 != part);
        self.render_errors.retain(|k, _| k.0 != song_dir || k.1 != verse || k.2 != part);
        // New content hash → previously-popped prefetch entries for this
        // verse/part need to come back into the queue.
        self.rebuild_prefetch_tiers();
    }

    /// Drop every cache entry tied to a song. Use when notes.ly or song.yaml
    /// changed so the part count or split style may differ.
    pub fn invalidate_song(&mut self, song_dir: &Path) {
        crate::render_ly::invalidate_song_source(song_dir);
        self.texture_cache.retain(|k, _| k.0 != song_dir);
        self.render_errors.retain(|k, _| k.0 != song_dir);
        self.rebuild_prefetch_tiers();
    }

    /// Drop every cached render outcome. Use when a global setting (e.g.
    /// lyrics magnification) changes so every rendered SVG's hash key shifts.
    pub fn invalidate_all_renders(&mut self) {
        crate::render_ly::invalidate_all_combined_cache();
        self.texture_cache.clear();
        self.render_errors.clear();
        self.rebuild_prefetch_tiers();
    }
}

/// Resolve the base song data directory (`lilypond/`).
///
/// When `--update` mode is active the platform data directory is preferred
/// (`%APPDATA%\bop` on Windows, `~/.local/share/bop` on Linux).
/// Otherwise falls back to the current working directory.
pub fn base_dir() -> PathBuf {
    if data_dir_mode() {
        let data = crate::render_ly::data_dir().join("lilypond");
        if data.exists() {
            return data;
        }
    }
    std::env::current_dir().unwrap_or_default().join("lilypond")
}

#[cfg(test)]
mod tests {
    use super::SongNum;

    #[test]
    fn parses_the_book_s_own_numbering() {
        // A plain number, an alternative psalm and an additional hymn. Each
        // must print the way the book does and resolve to its own folder.
        for (input, printed, dir) in [
            ("42", "42", "42"),
            ("4a", "4A", "4a"),
            ("4A", "4A", "4a"),
            ("a1", "A1", "a1"),
            ("A1", "A1", "a1"),
        ] {
            let n: SongNum = input.parse().unwrap();
            assert_eq!(n.to_string(), printed, "display of {input}");
            assert_eq!(n.dir_component(), dir, "folder form of {input}");
            // Display round-trips back through the parser.
            assert_eq!(printed.parse::<SongNum>().unwrap(), n);
        }
    }

    #[test]
    fn rejects_numbers_the_book_never_prints() {
        for input in ["4a1", "a1b", "", "a", "psalm4", "4 a"] {
            assert!(input.parse::<SongNum>().is_err(), "{input} must not parse");
        }
    }

    #[test]
    fn only_plain_numbers_are_plain() {
        assert_eq!("38".parse::<SongNum>().unwrap().as_plain(), Some(38));
        assert_eq!("a1".parse::<SongNum>().unwrap().as_plain(), None);
        assert_eq!("4a".parse::<SongNum>().unwrap().as_plain(), None);
    }

    #[test]
    fn a_lettered_number_sorts_after_its_plain_one() {
        let mut nums: Vec<SongNum> = ["a1", "5", "4a", "4"]
            .iter()
            .map(|s| s.parse().unwrap())
            .collect();
        nums.sort();
        let printed: Vec<String> = nums.iter().map(|n| n.to_string()).collect();
        assert_eq!(printed, ["4", "4A", "5", "A1"]);
    }
}
