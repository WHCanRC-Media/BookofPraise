use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk4 as gtk;
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use crate::model::{
    base_dir, AppState, SongLibrary, SongNum, SongType,
};
use crate::lyric_check;
use crate::render_ly;
use crate::rendering::{current_png_path, load_slide_texture, save_current_png, DEFAULT_RENDER_WIDTH};
use crate::updater::{has_changes, collect_pr_files, create_pr_with_files, generate_branch_name, should_report_hymn_usage, email_hymn_usage};
use crate::app_update;
use crate::manifest::Manifest;

// GTK widgets are GObject handles, so `.clone()` just bumps a refcount.
// Bundling them keeps `refresh_display` and signal-closure setup readable.
#[derive(Clone)]
struct DisplayWidgets {
    picture: gtk::Picture,
    nav_label: gtk::Label,
    spinner: gtk::Spinner,
    error_label: gtk::Label,
    mismatch_label: gtk::Label,
}

#[derive(Clone)]
struct EditorWidgets {
    notes_view: gtk::TextView,
    lyrics_view: gtk::TextView,
    notes_label: gtk::Label,
    lyrics_label: gtk::Label,
    split_style_dropdown: gtk::DropDown,
}

// ── UI helpers ──────────────────────────────────────────────────────

/// Populate the editor panel's text views and entry fields from the current slide's
/// LilyPond source files (`notes.ly`, `lyrics_N.ly`, `song.yaml`).
fn load_editor_contents(state: &AppState, e: &EditorWidgets) {
    if let Some(slide) = state.slides.get(state.current_slide) {
        let notes_path = render_ly::notes_path_for_verse(&slide.song_dir, slide.current_verse);
        let lyrics_path = slide.song_dir.join(format!("lyrics_{}.ly", slide.current_verse));

        let notes_text = std::fs::read_to_string(&notes_path).unwrap_or_default();
        e.notes_view.buffer().set_text(&notes_text);

        let lyrics_text = std::fs::read_to_string(&lyrics_path).unwrap_or_default();
        e.lyrics_view.buffer().set_text(&lyrics_text);

        let meta = render_ly::read_song_meta(&slide.song_dir);
        let style_idx = render_ly::SplitStyle::ALL.iter()
            .position(|s| *s == meta.split_style)
            .unwrap_or(0);
        e.split_style_dropdown.set_selected(style_idx as u32);

        e.notes_label.set_text(notes_path.file_name().unwrap_or_default().to_str().unwrap_or("notes.ly"));
        e.lyrics_label.set_text(&format!("lyrics_{}.ly", slide.current_verse));
    } else {
        e.notes_view.buffer().set_text("");
        e.lyrics_view.buffer().set_text("");
        e.split_style_dropdown.set_selected(0);
        e.notes_label.set_text("notes.ly");
        e.lyrics_label.set_text("lyrics.ly");
    }
}

/// Snapshot all patchable files (.ly, song.yaml) in a song directory to a temp
/// directory, so we can produce a real diff later. Only copies on first edit.
fn snapshot_originals(state: &mut AppState, song_dir: &std::path::Path) {
    // Create temp dir on first use
    if state.originals_dir.is_none() {
        if let Ok(td) = tempfile::tempdir() {
            state.originals_dir = Some(td);
        } else {
            return;
        }
    }
    let tmp_base = state.originals_dir.as_ref().unwrap().path();
    let dir_name = song_dir.file_name().unwrap_or_default();
    let snap_dir = tmp_base.join(dir_name);
    if snap_dir.exists() {
        return; // already snapshotted
    }
    let _ = std::fs::create_dir_all(&snap_dir);
    if let Ok(entries) = std::fs::read_dir(song_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".ly") || name == "song.yaml" {
                let _ = std::fs::copy(entry.path(), snap_dir.join(&name));
            }
        }
    }
}

/// Write the editor panel's current text back to the corresponding LilyPond
/// source files on disk and mark the song directory as edited.
fn save_editor_contents(state: &mut AppState, e: &EditorWidgets) {
    let slide_info = state.slides.get(state.current_slide)
        .map(|s| (s.song_dir.clone(), s.current_verse));
    if let Some((song_dir, verse)) = slide_info {
        snapshot_originals(state, &song_dir);
        state.edited_song_dirs.insert(song_dir.clone());
        let notes_path = render_ly::notes_path_for_verse(&song_dir, verse);
        let lyrics_path = song_dir.join(format!("lyrics_{verse}.ly"));

        let buf = e.notes_view.buffer();
        let notes_text = buf.text(&buf.start_iter(), &buf.end_iter(), false);
        let _ = std::fs::write(&notes_path, notes_text.as_str());

        let buf = e.lyrics_view.buffer();
        let lyrics_text = buf.text(&buf.start_iter(), &buf.end_iter(), false);
        let _ = std::fs::write(&lyrics_path, lyrics_text.as_str());

        let style_idx = e.split_style_dropdown.selected() as usize;
        let split_style = render_ly::SplitStyle::ALL.get(style_idx)
            .cloned()
            .unwrap_or_default();
        let mut meta = render_ly::read_song_meta(&song_dir);
        meta.split_style = split_style;
        render_ly::write_song_meta(&song_dir, &meta);
    }
}

/// Invalidate all verses of a song: clear cached textures/errors for any
/// slides in that song. The SVG cache is content-addressed so stale entries
/// are harmless — new content will hash to a different filename.
/// Save editor contents, detect what changed, and invalidate the appropriate caches.
fn save_and_invalidate(state: &mut AppState, e: &EditorWidgets) {
    let (notes_changed, split_changed) = if let Some(slide) = state.slides.get(state.current_slide) {
        let notes_path = render_ly::notes_path_for_verse(&slide.song_dir, slide.current_verse);
        let old = std::fs::read_to_string(&notes_path).unwrap_or_default();
        let buf = e.notes_view.buffer();
        let new = buf.text(&buf.start_iter(), &buf.end_iter(), false);

        let old_meta = render_ly::read_song_meta(&slide.song_dir);
        let new_style_idx = e.split_style_dropdown.selected() as usize;
        let new_style = render_ly::SplitStyle::ALL.get(new_style_idx)
            .cloned()
            .unwrap_or_default();
        (old != new.as_str(), old_meta.split_style != new_style)
    } else {
        (false, false)
    };

    save_editor_contents(state, e);

    if notes_changed || split_changed {
        // Notes or split style changed — part count may differ,
        // so invalidate and rebuild the slide list.
        if let Some(slide) = state.slides.get(state.current_slide) {
            let song_dir = slide.song_dir.clone();
            state.invalidate_song(&song_dir);
        }
        state.rebuild_slides();
    } else if let Some(slide) = state.slides.get(state.current_slide) {
        let song_dir = slide.song_dir.clone();
        let verse = slide.current_verse;
        let part = slide.part;
        state.invalidate_verse(&song_dir, verse, part);
    }
}

/// Return `true` if the slide is an SVG that has no up-to-date cached render.
fn needs_render(slide: &crate::model::Slide) -> bool {
    let is_svg = slide
        .path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    is_svg && !render_ly::is_svg_current(&slide.song_dir, slide.current_verse, slide.part)
}

/// Spawn a background LilyPond render at the given magnification.
/// Only touches state — no UI widgets needed. When the render completes,
/// updates state and chains to the next unrendered slide.
fn start_render(
    state_rc: &Rc<RefCell<AppState>>,
    song_dir: std::path::PathBuf,
    verse: u32,
    part: u32,
    mag_milli: u32,
) {
    if !render_ly::lilypond_available() {
        return;
    }
    let render_key: crate::model::RenderKey = (song_dir.clone(), verse, part, mag_milli);
    let queued_after: usize = {
        let mut state = state_rc.borrow_mut();
        if state.rendering.contains(&render_key) {
            return;
        }
        if render_ly::is_svg_current_at_mag(&song_dir, verse, part, mag_milli) {
            return;
        }
        state.rendering.insert(render_key.clone());
        state.prefetch_tiers.iter().map(|t| t.len()).sum()
    };

    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::spawn(move || {
        let result = render_ly::render_svg_at_mag(&song_dir, verse, part, mag_milli, queued_after);
        let _ = tx.send(result);
    });

    let state_rc2 = state_rc.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
        match rx.try_recv() {
            Ok(result) => {
                {
                    let mut state = state_rc2.borrow_mut();
                    state.rendering.remove(&render_key);
                    if state.prefetch_in_flight.as_ref() == Some(&render_key) {
                        state.prefetch_in_flight = None;
                    }
                    if let Err(err) = result {
                        state.render_errors.insert(render_key.clone(), err);
                    }
                }
                pump_prefetch(&state_rc2);
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(_) => glib::ControlFlow::Break,
        }
    });
}

/// Set on window close so the self-rescheduling `pump_prefetch` doesn't keep
/// queueing idle handlers and delay the main loop from quitting.
static PREFETCH_STOPPED: AtomicBool = AtomicBool::new(false);

/// Pop one renderable key off the prefetch tiers and kick its render. Bounded
/// so a warm cache (where every tier entry passes `is_svg_current_at_mag` at
/// ~700µs each) can't block the UI thread for 20s on startup. If the budget is
/// hit before finding a renderable key, re-schedule via `idle_add_local_once`
/// so the scan resumes once GTK has a moment.
fn pump_prefetch(state_rc: &Rc<RefCell<AppState>>) {
    // ~30 checks × ~700µs = ~20ms worst case per call: one frame at 60Hz.
    const MAX_CHECKS_PER_CALL: usize = 30;

    if PREFETCH_STOPPED.load(Ordering::Relaxed) {
        return;
    }
    if !render_ly::lilypond_available() {
        return;
    }
    enum Outcome {
        Render(crate::model::RenderKey),
        BudgetExhausted,
        Drained,
    }
    let outcome = {
        let mut state = state_rc.borrow_mut();
        if state.prefetch_in_flight.is_some() {
            return;
        }
        let mut result = Outcome::Drained;
        let mut checks = 0usize;
        'tiers: for tier in 0..state.prefetch_tiers.len() {
            while let Some(key) = state.prefetch_tiers[tier].pop_front() {
                if state.rendering.contains(&key) || state.render_errors.contains_key(&key) {
                    continue;
                }
                if checks >= MAX_CHECKS_PER_CALL {
                    // Put the key back at the front of its tier and resume later.
                    state.prefetch_tiers[tier].push_front(key);
                    result = Outcome::BudgetExhausted;
                    break 'tiers;
                }
                checks += 1;
                if render_ly::is_svg_current_at_mag(&key.0, key.1, key.2, key.3) {
                    continue;
                }
                result = Outcome::Render(key);
                break 'tiers;
            }
        }
        if let Outcome::Render(ref k) = result {
            state.prefetch_in_flight = Some(k.clone());
        }
        result
    };
    match outcome {
        Outcome::Render(key) => {
            start_render(state_rc, key.0, key.1, key.2, key.3);
        }
        Outcome::BudgetExhausted => {
            let state_for_resume = state_rc.clone();
            glib::idle_add_local_once(move || {
                pump_prefetch(&state_for_resume);
            });
        }
        Outcome::Drained => {
            render_ly::purge_old_cache_dirs();
        }
    }
}

/// Update the main image display for the current slide. Loads a cached texture
/// if available, otherwise spawns a background LilyPond render and polls for
/// completion. Also updates the navigation label and error state.
fn refresh_display(state_rc: &Rc<RefCell<AppState>>, w: &DisplayWidgets) {
    let mut state = state_rc.borrow_mut();
    w.spinner.stop();
    w.spinner.set_visible(false);
    w.error_label.set_visible(false);
    w.mismatch_label.set_visible(false);
    w.mismatch_label.set_text("");

    // Render at the picture's actual pixel width
    let pic_w = w.picture.width();
    let scale = w.picture.scale_factor();
    if pic_w > 0 {
        let pixel_width = (pic_w as u32) * (scale as u32);
        state.render_width = pixel_width.max(DEFAULT_RENDER_WIDTH);
    }
    let render_width = state.render_width;
    let mag_milli = render_ly::lyrics_magnification_milli();
    let slide_info = state.slides.get(state.current_slide).map(|slide| {
        (
            (slide.song_dir.clone(), slide.current_verse, slide.part, render_width),
            (slide.song_dir.clone(), slide.current_verse, slide.part, mag_milli),
            slide.song_dir.clone(),
            slide.current_verse,
            slide.part,
            state.current_slide,
            state.slides.len(),
        )
    });

    if let Some((cache_key, render_key, song_dir, verse, part, idx, total)) = slide_info {
        w.nav_label.set_text(&format!("{}/{}", idx + 1, total));

        // Check for render error
        if let Some(err) = state.render_errors.get(&render_key) {
            w.picture.set_paintable(None::<&gdk::Texture>);
            w.error_label.set_text(err);
            w.error_label.set_visible(true);
            return;
        }

        // Try loading from cache or disk
        let tex = state.texture_cache.get(&cache_key).cloned().or_else(|| {
            load_slide_texture(&state.slides[idx], render_width)
        });
        if let Some(tex) = tex {
            save_current_png(&tex);
            w.picture.set_paintable(Some(&tex));
            state.texture_cache.insert(cache_key, tex);
            if let Some(svg_path) = render_ly::svg_path_for_verse(&song_dir, verse, part) {
                let n_parts = render_ly::num_parts_for_verse(&song_dir, verse);
                let pairs = lyric_check::mismatch_pairs_nospace(
                    &song_dir, verse, part, &svg_path, n_parts,
                );
                if !pairs.is_empty() {
                    let text = pairs
                        .iter()
                        .map(|(s, v)| format!("src: {s}\nsvg: {v}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    w.mismatch_label.set_text(&text);
                    w.mismatch_label.set_visible(true);
                }
            }
            drop(state);
            pump_prefetch(state_rc);
            return;
        }

        // Need to render — start it if not already running
        if needs_render(&state.slides[idx]) && !state.rendering.contains(&render_key) {
            drop(state);
            start_render(state_rc, song_dir, verse, part, mag_milli);
        } else {
            drop(state);
        }

        // Show spinner and poll until the render completes (only if lilypond is available)
        if render_ly::lilypond_available() {
            w.spinner.set_visible(true);
            w.spinner.start();
            w.picture.set_paintable(None::<&gdk::Texture>);

            let state_rc2 = state_rc.clone();
            let w2 = w.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                let is_done = {
                    let state = state_rc2.borrow();
                    !state.rendering.contains(&render_key)
                };
                if is_done {
                    refresh_display(&state_rc2, &w2);
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    } else {
        w.picture.set_paintable(None::<&gdk::Texture>);
        w.nav_label.set_text("0/0");
    }
}

/// Byte range of one verse link in the rendered liturgy text (layout-text
/// indices, used for Pango hit-testing).
struct LinkRange {
    start: i32,
    end: i32,
    song_dir: String,
    verse: u32,
}

/// Build the liturgy label's Pango markup and the byte ranges of its verse
/// links. If `hovered` matches one of the verses, that verse is wrapped in
/// `<b>` so it renders bold (GTK doesn't apply CSS font-weight to Pango
/// markup links, so we rebuild the markup on hover instead).
fn build_liturgy_markup(state: &AppState, hovered: Option<(&str, u32)>) -> (String, Vec<LinkRange>) {
    if state.liturgy.is_empty() {
        return (String::new(), Vec::new());
    }
    let mut markup = String::from("Liturgy: ");
    let mut pos = markup.len() as i32;
    let mut ranges = Vec::new();

    for (i, entry) in state.liturgy.iter().enumerate() {
        if i > 0 {
            markup.push_str(" | ");
            pos += 3;
        }
        let name = format!("{} (", entry.song_name);
        markup.push_str(&glib::markup_escape_text(&name));
        pos += name.len() as i32;

        for (j, &v) in entry.verses.iter().enumerate() {
            if j > 0 {
                markup.push(',');
                pos += 1;
            }
            let vs = v.to_string();
            let start = pos;
            let is_hovered = hovered.is_some_and(|(d, hv)| d == entry.song_dir && hv == v);
            if is_hovered {
                markup.push_str(&format!("<a href=\"{}:{}\"><b>{}</b></a>", entry.song_dir, v, vs));
            } else {
                markup.push_str(&format!("<a href=\"{}:{}\">{}</a>", entry.song_dir, v, vs));
            }
            pos += vs.len() as i32;
            ranges.push(LinkRange {
                start,
                end: pos,
                song_dir: entry.song_dir.clone(),
                verse: v,
            });
        }
        markup.push(')');
        pos += 1;
    }
    (markup, ranges)
}

/// Update the liturgy summary label with the current list of songs and verses.
/// Each verse number is rendered as a clickable Pango link; see the
/// `connect_activate_link` and motion-tracking handlers in `build_ui`.
fn refresh_liturgy(state: &AppState, label: &gtk::Label) {
    let (markup, _) = build_liturgy_markup(state, None);
    if markup.is_empty() {
        label.set_text("");
    } else {
        label.set_markup(&markup);
    }
}

/// Clear and repopulate the verse checkbox row with one `CheckButton` per verse.
fn rebuild_verse_checks(verse_box: &gtk::FlowBox, verses: &[u32]) {
    while let Some(child) = verse_box.first_child() {
        verse_box.remove(&child);
    }
    for &v in verses {
        let check = gtk::CheckButton::with_label(&format!("V{v}"));
        check.set_widget_name(&v.to_string());
        verse_box.insert(&check, -1);
    }
}

/// Collect the verse numbers of all currently checked checkboxes, sorted.
fn checked_verses(verse_box: &gtk::FlowBox) -> Vec<u32> {
    let mut out = Vec::new();
    let mut child = verse_box.first_child();
    while let Some(w) = child {
        if let Some(fb) = w.downcast_ref::<gtk::FlowBoxChild>() {
            if let Some(cb) = fb.child().and_then(|c| c.downcast::<gtk::CheckButton>().ok()) {
                if cb.is_active() {
                    if let Ok(v) = cb.widget_name().parse::<u32>() {
                        out.push(v);
                    }
                }
            }
        }
        child = w.next_sibling();
    }
    out.sort();
    out
}

/// Set all verse checkboxes in the flow box to active.
fn check_all(verse_box: &gtk::FlowBox) {
    let mut child = verse_box.first_child();
    while let Some(w) = child {
        if let Some(fb) = w.downcast_ref::<gtk::FlowBoxChild>() {
            if let Some(cb) = fb.child().and_then(|c| c.downcast::<gtk::CheckButton>().ok()) {
                cb.set_active(true);
            }
        }
        child = w.next_sibling();
    }
}

// ── UI construction ─────────────────────────────────────────────────

/// Construct the main application window and wire up all widgets and signal handlers.
/// This is the top-level UI entry point called once on application activation.
/// Run `work` on a background thread and hand its result to `done` on the GTK main thread.
fn run_in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    let mut done = Some(done);
    glib::timeout_add_local(std::time::Duration::from_millis(200), move || match rx.try_recv() {
        Ok(result) => {
            if let Some(done) = done.take() {
                done(result);
            }
            glib::ControlFlow::Break
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(_) => glib::ControlFlow::Break,
    });
}

fn update_prefs(change: impl FnOnce(&mut crate::preferences::Preferences)) {
    let mut p = crate::preferences::load();
    change(&mut p);
    if let Err(e) = crate::preferences::save(&p) {
        eprintln!("Failed to save preferences: {e}");
    }
}

fn check_for_updates(window: &gtk::ApplicationWindow, state: &Rc<RefCell<AppState>>, widgets: &DisplayWidgets) {
    let window = window.clone();
    let state = state.clone();
    let widgets = widgets.clone();
    run_in_background(crate::manifest::fetch_latest, move |result| {
        let manifest = match result {
            Ok(m) => Rc::new(m),
            Err(e) => {
                eprintln!("Update check failed: {e}");
                return;
            }
        };
        let then_songs: Rc<dyn Fn()> = {
            let window = window.clone();
            let manifest = manifest.clone();
            Rc::new(move || offer_song_update(&window, &state, &widgets, &manifest))
        };
        offer_app_update(&window, &manifest, then_songs);
    });
}

fn offer_app_update(window: &gtk::ApplicationWindow, manifest: &Rc<Manifest>, next: Rc<dyn Fn()>) {
    let prefs = crate::preferences::load();
    if !manifest.app_is_newer() || prefs.skipped_app_version.as_deref() == Some(manifest.app_version.as_str()) {
        next();
        return;
    }

    if !app_update::install_kind().can_self_update() {
        let dialog = gtk::MessageDialog::new(
            Some(window),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Info,
            gtk::ButtonsType::None,
            &format!(
                "A new version of Book of Praise is available ({}).\nDownload it from the releases page.",
                manifest.tag
            ),
        );
        dialog.add_button("Skip this version", gtk::ResponseType::Reject);
        dialog.add_button("Later", gtk::ResponseType::Close);
        dialog.add_button("Open download page", gtk::ResponseType::Accept);
        let window = window.clone();
        let manifest = manifest.clone();
        dialog.connect_response(move |dlg, resp| {
            dlg.close();
            match resp {
                gtk::ResponseType::Accept => {
                    gtk::show_uri(Some(&window), &app_update::release_page_url(&manifest), 0);
                }
                gtk::ResponseType::Reject => {
                    update_prefs(|p| p.skipped_app_version = Some(manifest.app_version.clone()));
                }
                _ => {}
            }
            next();
        });
        dialog.show();
        return;
    }

    let window = window.clone();
    let manifest = manifest.clone();
    let to_prepare = (*manifest).clone();
    run_in_background(move || app_update::prepare(&to_prepare), move |result| {
        let prepared = match result {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Preparing the app update failed: {e}");
                next();
                return;
            }
        };
        if crate::preferences::load().auto_install_app_updates {
            app_update::install_on_exit(prepared);
            next();
            return;
        }
        let notes = if manifest.notes.is_empty() { String::new() } else { format!("\n\n{}", manifest.notes) };
        let dialog = gtk::MessageDialog::new(
            Some(&window),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Question,
            gtk::ButtonsType::None,
            &format!("A new version of Book of Praise ({}) is ready to install.{notes}", manifest.tag),
        );
        dialog.add_button("Skip this version", gtk::ResponseType::Reject);
        dialog.add_button("Install when I close", gtk::ResponseType::Close);
        dialog.add_button("Install now", gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Close);
        let prepared = RefCell::new(Some(prepared));
        let window = window.clone();
        dialog.connect_response(move |dlg, resp| {
            dlg.close();
            match resp {
                gtk::ResponseType::Accept | gtk::ResponseType::Close => {
                    if let Some(p) = prepared.borrow_mut().take() {
                        app_update::install_on_exit(p);
                    }
                    if resp == gtk::ResponseType::Accept {
                        window.close();
                        return;
                    }
                }
                gtk::ResponseType::Reject => {
                    update_prefs(|p| p.skipped_app_version = Some(manifest.app_version.clone()));
                }
                _ => {}
            }
            next();
        });
        dialog.show();
    });
}

fn offer_song_update(
    window: &gtk::ApplicationWindow,
    state: &Rc<RefCell<AppState>>,
    widgets: &DisplayWidgets,
    manifest: &Rc<Manifest>,
) {
    if !crate::updater::songs_update_available(manifest) {
        return;
    }
    let edited = crate::updater::locally_edited_songs();
    let (text, keep, replace) = if edited.is_empty() {
        (format!("New songs are available ({}).\nDownload and install them?", manifest.tag), "Not now", "Install")
    } else {
        (
            format!(
                "New songs are available ({}).\nInstalling them will replace your unshared edits to: {}.",
                manifest.tag,
                edited.join(", ")
            ),
            "Keep my edits",
            "Replace my edits",
        )
    };
    let dialog = gtk::MessageDialog::new(
        Some(window),
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Question,
        gtk::ButtonsType::None,
        &text,
    );
    dialog.add_button(keep, gtk::ResponseType::No);
    dialog.add_button(replace, gtk::ResponseType::Yes);
    dialog.set_default_response(if edited.is_empty() { gtk::ResponseType::Yes } else { gtk::ResponseType::No });

    let window = window.clone();
    let state = state.clone();
    let widgets = widgets.clone();
    let manifest = manifest.clone();
    dialog.connect_response(move |dlg, resp| {
        dlg.close();
        if resp != gtk::ResponseType::Yes {
            return;
        }
        let progress = gtk::MessageDialog::new(
            Some(&window),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Info,
            gtk::ButtonsType::None,
            "Downloading songs...",
        );
        progress.show();
        let to_install = (*manifest).clone();
        let window = window.clone();
        let state = state.clone();
        let widgets = widgets.clone();
        run_in_background(move || crate::updater::install_songs(&to_install), move |result| {
            progress.close();
            match result {
                Ok(()) => {
                    {
                        let mut s = state.borrow_mut();
                        s.songs_dir = base_dir();
                        s.library = SongLibrary::scan(&s.songs_dir);
                        // Update rewrote source files on disk → combined cache is stale.
                        render_ly::invalidate_all_combined_cache();
                        s.rebuild_slides();
                    }
                    refresh_display(&state, &widgets);
                }
                Err(e) => {
                    eprintln!("Song update failed: {e}");
                    let dialog = gtk::MessageDialog::new(
                        Some(&window),
                        gtk::DialogFlags::MODAL,
                        gtk::MessageType::Warning,
                        gtk::ButtonsType::Ok,
                        &format!("The song update could not be installed:\n{e}"),
                    );
                    dialog.connect_response(|dlg, _| dlg.close());
                    dialog.show();
                }
            }
        });
    });
    dialog.show();
}

fn is_ccli_license(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

fn show_message(parent: &impl IsA<gtk::Window>, kind: gtk::MessageType, text: &str) {
    let dialog = gtk::MessageDialog::new(Some(parent), gtk::DialogFlags::MODAL, kind, gtk::ButtonsType::Ok, text);
    dialog.connect_response(|dlg, _| dlg.close());
    dialog.show();
}

fn choose_pptx_path(parent: &gtk::ApplicationWindow, state: &Rc<RefCell<AppState>>) {
    if state.borrow().slides.is_empty() {
        show_message(parent, gtk::MessageType::Info, "Add songs to the liturgy before exporting.");
        return;
    }
    let chooser = gtk::FileChooserNative::new(
        Some("Export to PowerPoint"),
        Some(parent),
        gtk::FileChooserAction::Save,
        Some("Export"),
        Some("Cancel"),
    );
    chooser.set_current_name("liturgy.pptx");
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("PowerPoint presentations"));
    filter.add_pattern("*.pptx");
    chooser.add_filter(&filter);

    let parent = parent.clone();
    let state = state.clone();
    let keep_alive = chooser.clone();
    chooser.connect_response(move |dlg, resp| {
        let path = dlg.file().and_then(|f| f.path());
        keep_alive.destroy();
        if resp != gtk::ResponseType::Accept {
            return;
        }
        if let Some(mut path) = path {
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) {
                path.as_mut_os_string().push(".pptx");
            }
            export_pptx(&parent, &state, path, crate::preferences::load().pptx_template);
        }
    });
    chooser.show();
}

fn export_pptx(
    parent: &gtk::ApplicationWindow,
    state: &Rc<RefCell<AppState>>,
    path: std::path::PathBuf,
    template: Option<std::path::PathBuf>,
) {
    let mag_milli = render_ly::lyrics_magnification_milli();
    let (slides, render_width) = {
        let s = state.borrow();
        (s.slides.clone(), s.render_width)
    };
    let missing: Vec<_> = slides.iter().filter(|sl| needs_render(sl)).collect();
    if !missing.is_empty() && !render_ly::lilypond_available() {
        show_message(parent, gtk::MessageType::Error, "LilyPond is needed to render the songs before exporting.");
        return;
    }
    for sl in missing {
        start_render(state, sl.song_dir.clone(), sl.current_verse, sl.part, mag_milli);
    }

    let progress = gtk::MessageDialog::new(
        Some(parent),
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Info,
        gtk::ButtonsType::None,
        "Exporting to PowerPoint...",
    );
    progress.show();

    let parent = parent.clone();
    let state = state.clone();
    let mut result_rx: Option<std::sync::mpsc::Receiver<Result<usize, String>>> = None;
    glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
        let finish = |outcome: Result<usize, String>| {
            progress.close();
            match outcome {
                Ok(n) => show_message(&parent, gtk::MessageType::Info, &format!("Exported {n} slides to {}", path.display())),
                Err(e) => show_message(&parent, gtk::MessageType::Error, &format!("Export failed: {e}")),
            }
            glib::ControlFlow::Break
        };

        if let Some(rx) = &result_rx {
            return match rx.try_recv() {
                Ok(outcome) => finish(outcome),
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => finish(Err("the export stopped unexpectedly".into())),
            };
        }

        {
            let s = state.borrow();
            for sl in &slides {
                if let Some(err) = s.render_errors.get(&(sl.song_dir.clone(), sl.current_verse, sl.part, mag_milli)) {
                    return finish(Err(format!("{} verse {} did not render: {err}", sl.title, sl.current_verse)));
                }
            }
        }
        if slides.iter().any(needs_render) {
            return glib::ControlFlow::Continue;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let slides = slides.clone();
        let path = path.clone();
        let template = template.clone();
        std::thread::spawn(move || {
            let _ = tx.send(write_pptx(&slides, render_width, &path, template.as_deref()));
        });
        result_rx = Some(rx);
        glib::ControlFlow::Continue
    });
}

fn write_pptx(
    slides: &[crate::model::Slide],
    render_width: u32,
    path: &std::path::Path,
    template: Option<&std::path::Path>,
) -> Result<usize, String> {
    let deck = match template {
        Some(t) => crate::pptx::Template::open(t)
            .map_err(|e| format!("could not use the template {}: {e}", t.display()))?,
        None => crate::pptx::Template::plain(),
    };
    let pptx_slides = slides
        .iter()
        .map(|sl| {
            crate::rendering::pptx_slide(sl, render_width, &deck)
                .ok_or_else(|| format!("could not load {} verse {}", sl.title, sl.current_verse))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let count = pptx_slides.len();
    deck.write(path, pptx_slides)?;
    Ok(count)
}

fn template_display_name(template: Option<&std::path::Path>) -> String {
    template
        .and_then(|t| t.file_name())
        .map_or("None (plain white slides)".into(), |n| n.to_string_lossy().into_owned())
}

fn template_row(dialog: &gtk::Dialog) -> gtk::Box {
    let name = gtk::Label::new(Some(&template_display_name(crate::preferences::load().pptx_template.as_deref())));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    let choose = gtk::Button::with_label("Choose…");
    let none = gtk::Button::with_label("None");

    {
        let name = name.clone();
        none.connect_clicked(move |_| {
            crate::preferences::update(|p| p.pptx_template = None);
            name.set_text(&template_display_name(None));
        });
    }
    {
        let name = name.clone();
        let dialog = dialog.clone();
        choose.connect_clicked(move |_| {
            let chooser = gtk::FileChooserNative::new(
                Some("Choose a PowerPoint template"),
                Some(&dialog),
                gtk::FileChooserAction::Open,
                Some("Choose"),
                Some("Cancel"),
            );
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("PowerPoint templates and presentations"));
            filter.add_pattern("*.potx");
            filter.add_pattern("*.pptx");
            chooser.add_filter(&filter);

            let name = name.clone();
            let dialog = dialog.clone();
            let keep_alive = chooser.clone();
            chooser.connect_response(move |dlg, resp| {
                let path = dlg.file().and_then(|f| f.path());
                keep_alive.destroy();
                let (gtk::ResponseType::Accept, Some(path)) = (resp, path) else {
                    return;
                };
                if let Err(e) = crate::pptx::Template::open(&path) {
                    show_message(&dialog, gtk::MessageType::Error, &format!("{} cannot be used as a template: {e}", path.display()));
                    return;
                }
                name.set_text(&template_display_name(Some(&path)));
                crate::preferences::update(|p| p.pptx_template = Some(path));
            });
            chooser.show();
        });
    }

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&name);
    row.append(&choose);
    row.append(&none);
    row
}

fn redraw_with_license(state: &Rc<RefCell<AppState>>, widgets: &DisplayWidgets, ccli: Option<String>) {
    crate::rendering::set_ccli_license(ccli);
    state.borrow_mut().texture_cache.clear();
    refresh_display(state, widgets);
}

fn icon_button(svg: &'static str, tooltip: &str) -> gtk::Button {
    let icon = gtk::Image::new();
    icon.set_pixel_size(16);
    // The icon takes the button's text colour, which is only known once the widget is styled.
    icon.connect_realize(move |image| {
        let color = image.style_context().color();
        let size = 16 * image.scale_factor().max(1) as u32;
        image.set_paintable(crate::rendering::icon_texture(svg, &color, size).as_ref());
    });
    let button = gtk::Button::new();
    button.set_child(Some(&icon));
    button.set_tooltip_text(Some(tooltip));
    button
}

fn export_button() -> gtk::Button {
    let button = icon_button(include_str!("../assets/presentation-symbolic.svg"), "Export to PowerPoint");
    button.set_visible(crate::preferences::load().allow_pptx_export);
    button
}

fn show_settings(parent: &gtk::ApplicationWindow, state: &Rc<RefCell<AppState>>, widgets: &DisplayWidgets, export_btn: &gtk::Button) {
    let dialog = gtk::Dialog::with_buttons(
        Some("Settings"),
        Some(parent),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("Close", gtk::ResponseType::Close)],
    );

    let grid = gtk::Grid::new();
    grid.set_row_spacing(12);
    grid.set_column_spacing(12);
    grid.set_margin_top(18);
    grid.set_margin_bottom(18);
    grid.set_margin_start(18);
    grid.set_margin_end(18);

    let mag_label = gtk::Label::new(Some("Lyrics size"));
    mag_label.set_halign(gtk::Align::Start);
    let mag_spin = gtk::SpinButton::with_range(0.5, 3.0, 0.1);
    mag_spin.set_digits(1);
    mag_spin.set_value(render_ly::lyrics_magnification());
    mag_spin.set_tooltip_text(Some("Lyrics font-size magnification"));
    grid.attach(&mag_label, 0, 0, 1, 1);
    grid.attach(&mag_spin, 1, 0, 1, 1);

    let license_label = gtk::Label::new(Some("CCLI License number"));
    license_label.set_halign(gtk::Align::Start);
    let license_entry = gtk::Entry::new();
    license_entry.set_input_purpose(gtk::InputPurpose::Digits);
    license_entry.set_hexpand(true);
    license_entry.set_text(crate::rendering::ccli_license().as_deref().unwrap_or(""));
    license_entry.set_tooltip_text(Some("Leave empty to be asked at the next startup"));
    grid.attach(&license_label, 0, 1, 1, 1);
    grid.attach(&license_entry, 1, 1, 1, 1);

    let prefs = crate::preferences::load();
    let check_updates = gtk::CheckButton::with_label("Check for updates when starting");
    check_updates.set_active(prefs.check_updates);
    check_updates.connect_toggled(|b| update_prefs(|p| p.check_updates = b.is_active()));
    grid.attach(&check_updates, 0, 2, 2, 1);

    let auto_install = gtk::CheckButton::with_label("Install app updates automatically when closing");
    auto_install.set_active(prefs.auto_install_app_updates);
    auto_install.connect_toggled(|b| update_prefs(|p| p.auto_install_app_updates = b.is_active()));
    grid.attach(&auto_install, 0, 3, 2, 1);

    let songs_version = if crate::model::data_dir_mode() {
        crate::updater::current_local_version().unwrap_or_else(|| "none".into())
    } else {
        "local folder".into()
    };
    let version_label = gtk::Label::new(Some(&format!(
        "Version {}, songs {songs_version}",
        crate::manifest::APP_VERSION
    )));
    version_label.set_halign(gtk::Align::Start);
    version_label.add_css_class("dim-label");
    grid.attach(&version_label, 0, 4, 2, 1);


    let allow_export = gtk::CheckButton::with_label("Allow PowerPoint export");
    allow_export.set_active(export_btn.is_visible());
    grid.attach(&allow_export, 0, 2, 2, 1);

    let template_label = gtk::Label::new(Some("PowerPoint template"));
    template_label.set_halign(gtk::Align::Start);
    let template = template_row(&dialog);
    for w in [template_label.upcast_ref::<gtk::Widget>(), template.upcast_ref()] {
        w.set_sensitive(allow_export.is_active());
    }
    grid.attach(&template_label, 0, 3, 1, 1);
    grid.attach(&template, 1, 3, 1, 1);

    {
        let export_btn = export_btn.clone();
        allow_export.connect_toggled(move |check| {
            let allowed = check.is_active();
            crate::preferences::update(|p| p.allow_pptx_export = allowed);
            export_btn.set_visible(allowed);
            template_label.set_sensitive(allowed);
            template.set_sensitive(allowed);
        });
    }

    dialog.content_area().append(&grid);

    {
        let state = state.clone();
        let widgets = widgets.clone();
        mag_spin.connect_value_changed(move |spin| {
            render_ly::set_lyrics_magnification(spin.value());
            let mut p = crate::preferences::load();
            p.lyrics_magnification = spin.value();
            if let Err(e) = crate::preferences::save(&p) {
                eprintln!("Failed to save preferences: {e}");
            }
            // Current-mag definition just changed → every item's tier may have moved.
            state.borrow_mut().invalidate_all_renders();
            refresh_display(&state, &widgets);
            pump_prefetch(&state);
        });
    }

    license_entry.connect_changed(|entry| {
        let text = entry.text();
        let text = text.trim();
        if text.is_empty() || is_ccli_license(text) {
            entry.remove_css_class("error");
            let ccli = (!text.is_empty()).then(|| text.to_string());
            let mut p = crate::preferences::load();
            p.ccli_license = ccli.clone();
            if let Err(e) = crate::preferences::save(&p) {
                eprintln!("Failed to save preferences: {e}");
            }
            crate::rendering::set_ccli_license(ccli);
        } else {
            entry.add_css_class("error");
        }
    });

    let state = state.clone();
    let widgets = widgets.clone();
    dialog.connect_response(move |dlg, _| {
        dlg.destroy();
        redraw_with_license(&state, &widgets, crate::rendering::ccli_license());
    });
    dialog.show();
}

pub fn build_ui(app: &gtk::Application, cli: &crate::model::Cli) {
    // Load help-button CSS
    let css = gtk::CssProvider::new();
    css.load_from_data(
        ".help-btn { border-radius: 50%; border: 1px solid @theme_fg_color; min-width: 18px; min-height: 18px; padding: 0; margin: 0; font-weight: bold; font-size: 12px; } .help-btn label { margin: 0; padding: 0; margin-top: -1px; }",
    );
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let state = Rc::new(RefCell::new(AppState::new(cli)));

    // Apply saved preferences before any UI widget reads them.
    let startup_prefs = crate::preferences::load();
    render_ly::set_lyrics_magnification(startup_prefs.lyrics_magnification);
    crate::rendering::set_ccli_license(startup_prefs.ccli_license.clone());

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Book of Praise")
        .default_width(1024)
        .default_height(768)
        .build();
    // Image display
    let picture = gtk::Picture::new();
    picture.set_can_shrink(true);
    picture.set_vexpand(true);
    picture.set_hexpand(true);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.add_css_class("slide-image");

    // Loading spinner (centered over picture area)
    let spinner = gtk::Spinner::new();
    spinner.set_width_request(48);
    spinner.set_height_request(48);
    spinner.set_halign(gtk::Align::Center);
    spinner.set_valign(gtk::Align::Center);
    spinner.set_visible(false);

    // Error label (centered over picture area, wrapping)
    let error_label = gtk::Label::new(None);
    error_label.set_wrap(true);
    error_label.set_halign(gtk::Align::Center);
    error_label.set_valign(gtk::Align::Center);
    error_label.set_visible(false);
    error_label.set_selectable(true);
    error_label.set_margin_start(24);
    error_label.set_margin_end(24);

    // Lyric-mismatch label (red, wraps, anchored to bottom-center)
    let mismatch_label = gtk::Label::new(None);
    mismatch_label.set_wrap(true);
    mismatch_label.set_selectable(true);
    mismatch_label.set_halign(gtk::Align::Center);
    mismatch_label.set_valign(gtk::Align::End);
    mismatch_label.set_margin_start(24);
    mismatch_label.set_margin_end(24);
    mismatch_label.set_margin_bottom(8);
    mismatch_label.set_visible(false);
    mismatch_label.add_css_class("lyric-mismatch");
    let mismatch_css = gtk::CssProvider::new();
    mismatch_css.load_from_data(
        ".lyric-mismatch { color: red; font-family: monospace; background: rgba(255,255,255,0.85); padding: 4px 8px; border-radius: 4px; }",
    );
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &mismatch_css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&picture));
    overlay.add_overlay(&spinner);
    overlay.add_overlay(&error_label);
    overlay.add_overlay(&mismatch_label);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_child(Some(&overlay));
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);

    // Editor panel (right side, hidden by default)
    let notes_view = gtk::TextView::new();
    notes_view.set_monospace(true);
    notes_view.set_wrap_mode(gtk::WrapMode::Word);
    notes_view.add_css_class("editor-text");

    let notes_scroll = gtk::ScrolledWindow::new();
    notes_scroll.set_child(Some(&notes_view));
    notes_scroll.set_vexpand(true);

    let lyrics_view = gtk::TextView::new();
    lyrics_view.set_monospace(true);
    lyrics_view.set_wrap_mode(gtk::WrapMode::Word);
    lyrics_view.add_css_class("editor-text");

    let lyrics_scroll = gtk::ScrolledWindow::new();
    lyrics_scroll.set_child(Some(&lyrics_view));
    lyrics_scroll.set_vexpand(true);

    let notes_label = gtk::Label::new(Some("notes.ly"));
    notes_label.set_xalign(0.0);
    let notes_help_btn = gtk::Button::with_label("?");
    notes_help_btn.add_css_class("help-btn");
    notes_help_btn.set_tooltip_text(Some("Note syntax help"));
    let notes_label_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    notes_label_row.append(&notes_label);
    notes_label_row.append(&notes_help_btn);

    let lyrics_label = gtk::Label::new(Some("lyrics.ly"));
    lyrics_label.set_xalign(0.0);
    let lyrics_help_btn = gtk::Button::with_label("?");
    lyrics_help_btn.add_css_class("help-btn");
    lyrics_help_btn.set_tooltip_text(Some("Lyrics syntax help"));
    let add_slur_btn = gtk::Button::with_label("mel\u{035C}isma");
    add_slur_btn.set_tooltip_text(Some("Insert combining double breve below (U+035C) at cursor"));
    let lyrics_label_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    lyrics_label_row.append(&lyrics_label);
    lyrics_label_row.append(&lyrics_help_btn);

    {
        let lyrics_view = lyrics_view.clone();
        add_slur_btn.connect_clicked(move |_| {
            let buf = lyrics_view.buffer();
            buf.insert_at_cursor("\u{035C}");
            lyrics_view.grab_focus();
        });
    }

    let split_style_label = gtk::Label::new(Some("Split style"));
    split_style_label.set_xalign(0.0);
    let split_style_items: Vec<&str> = render_ly::SplitStyle::ALL.iter()
        .map(|s| s.label())
        .collect();
    let split_style_dropdown = gtk::DropDown::from_strings(&split_style_items);
    split_style_dropdown.set_selected(0);

    let save_btn = gtk::Button::with_label("Save & Re-render");
    let revert_btn = gtk::Button::with_label("Revert");

    let btn_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    btn_row.append(&save_btn);
    btn_row.append(&revert_btn);
    btn_row.append(&add_slur_btn);

    let editor_panel = gtk::Box::new(gtk::Orientation::Vertical, 4);
    editor_panel.set_margin_start(4);
    editor_panel.set_margin_end(4);
    editor_panel.set_margin_top(4);
    editor_panel.set_margin_bottom(4);
    editor_panel.append(&split_style_label);
    editor_panel.append(&split_style_dropdown);
    editor_panel.append(&notes_label_row);
    editor_panel.append(&notes_scroll);
    editor_panel.append(&lyrics_label_row);
    editor_panel.append(&lyrics_scroll);
    editor_panel.append(&btn_row);
    editor_panel.set_visible(false);
    editor_panel.set_hexpand(true);

    {
        let window = window.clone();
        lyrics_help_btn.connect_clicked(move |_| {
            let dialog = gtk::MessageDialog::new(
                Some(&window),
                gtk::DialogFlags::MODAL,
                gtk::MessageType::Info,
                gtk::ButtonsType::Ok,
                "",
            );
            dialog.set_markup(
                "<b>Editing Lyrics</b>\n\n\
                 <b>Syllables:</b> Separate syllables with spaces.\n\
                 Each syllable aligns to one note.\n\n\
                 <b>Hyphens:</b> Use <tt> -- </tt> (space-dash-dash-space)\n\
                 between syllables of the same word.\n\
                 Example: <tt>A -- ma -- zing grace</tt>\n\n\
                 <b>Multi-note syllables (melisma):</b>\n\
                 Use <tt>_</tt> after a syllable to extend it\n\
                 over additional notes (adds an extender line).\n\
                 Example: <tt>grace _ _ how sweet</tt>\n\
                 This holds \"grace\" across 3 notes.\n\n\
                 <b>Skipping notes:</b> Use <tt>_</tt> alone to\n\
                 skip a note without any lyric.\n\n\
                 <b>Tied notes:</b> When notes are tied together,\n\
                 they count as one note for lyrics — write\n\
                 the syllable only once."
            );
            dialog.connect_response(|dlg, _| {
                dlg.close();
            });
            dialog.show();
        });
    }

    // Horizontal paned: image left, editor right
    let hpaned = gtk::Paned::new(gtk::Orientation::Horizontal);
    hpaned.set_start_child(Some(&scroll));
    hpaned.set_end_child(Some(&editor_panel));
    hpaned.set_resize_start_child(true);
    hpaned.set_resize_end_child(true);
    hpaned.set_vexpand(true);

    // Liturgy label — verse links navigate on click; bold-on-hover is
    // driven by a motion controller wired up below. Override the default
    // blue link color so verses read as normal text.
    let liturgy_label = gtk::Label::new(None);
    liturgy_label.set_xalign(0.0);
    liturgy_label.set_wrap(true);
    liturgy_label.add_css_class("liturgy-label");
    let liturgy_css = gtk::CssProvider::new();
    // Use `inherit` rather than @theme_fg_color so the rule survives custom
    // (e.g. Windows) themes that don't define the Adwaita-named colors.
    liturgy_css.load_from_data(
        ".liturgy-label link, .liturgy-label link:hover, .liturgy-label link:visited \
         { color: inherit; text-decoration: none; }",
    );
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &liturgy_css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    // Navigation row
    let prev_btn = gtk::Button::with_label("Prev");
    let nav_label = gtk::Label::new(Some("0/0"));
    let next_btn = gtk::Button::with_label("Next");
	let remove_btn = gtk::Button::with_label("Remove song");
    let clear_btn = gtk::Button::with_label("Clear liturgy");
    let edit_btn = gtk::ToggleButton::with_label("Edit");
    let settings_btn = icon_button(include_str!("../assets/gear-symbolic.svg"), "Settings");
    let export_btn = export_button();

    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);

    let nav_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for w in [
        prev_btn.upcast_ref::<gtk::Widget>(),
        nav_label.upcast_ref(),
        next_btn.upcast_ref(),
        spacer.upcast_ref(),
		remove_btn.upcast_ref(),
        clear_btn.upcast_ref(),
        export_btn.upcast_ref(),
        edit_btn.upcast_ref(),
        settings_btn.upcast_ref(),
    ] {
        nav_row.append(w);
    }

    // Song input row
    let psalm_radio = gtk::CheckButton::with_label("Psalm");
    let hymn_radio = gtk::CheckButton::with_label("Hymn");
    hymn_radio.set_group(Some(&psalm_radio));
    psalm_radio.set_active(true);

    let number_entry = gtk::Entry::new();
    number_entry.set_width_chars(5);

    let verse_box = gtk::FlowBox::new();
    verse_box.set_selection_mode(gtk::SelectionMode::None);
    verse_box.set_max_children_per_line(20);
    verse_box.set_hexpand(true);

    let all_btn = gtk::Button::with_label("All");
    let add_btn = gtk::Button::with_label("Add");

    let input_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    input_row.set_valign(gtk::Align::Center);
    for w in [
        psalm_radio.upcast_ref::<gtk::Widget>(),
        hymn_radio.upcast_ref(),
        gtk::Label::new(Some("#")).upcast_ref(),
        number_entry.upcast_ref(),
        verse_box.upcast_ref(),
        all_btn.upcast_ref(),
        add_btn.upcast_ref(),
    ] {
        input_row.append(w);
    }

    // Controls container
    let controls = gtk::Box::new(gtk::Orientation::Vertical, 4);
    controls.set_margin_start(8);
    controls.set_margin_end(8);
    controls.set_margin_top(4);
    controls.set_margin_bottom(8);
    controls.append(&liturgy_label);
    controls.append(&nav_row);
    controls.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    controls.append(&input_row);

    // Path label at bottom
    let path_label = gtk::Label::new(None);
    path_label.set_xalign(0.0);
    path_label.set_selectable(true);
    path_label.set_margin_start(4);
    path_label.set_margin_end(4);
    let png_path = current_png_path();
    path_label.set_text(&png_path.to_string_lossy());

    // Main layout
    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    vbox.append(&hpaned);
    vbox.append(&controls);
    vbox.append(&path_label);
    window.set_child(Some(&vbox));

    // Bundle the widgets that get passed around together into refresh_display
    // and signal closures.
    let widgets = DisplayWidgets {
        picture: picture.clone(),
        nav_label: nav_label.clone(),
        spinner: spinner.clone(),
        error_label: error_label.clone(),
        mismatch_label: mismatch_label.clone(),
    };
    let editor = EditorWidgets {
        notes_view: notes_view.clone(),
        lyrics_view: lyrics_view.clone(),
        notes_label: notes_label.clone(),
        lyrics_label: lyrics_label.clone(),
        split_style_dropdown: split_style_dropdown.clone(),
    };

    // Initial display
    refresh_display(&state, &widgets);
    refresh_liturgy(&state.borrow(), &liturgy_label);

    // Clicking a verse link in the liturgy label jumps to that verse.
    // Hrefs are "song_dir:verse"; we resolve to the first matching slide.
    {
        let state = state.clone();
        let widgets = widgets.clone();
        liturgy_label.connect_activate_link(move |_, uri| {
            if let Some((song_dir, verse_str)) = uri.split_once(':') {
                if let Ok(verse) = verse_str.parse::<u32>() {
                    let idx = {
                        let s = state.borrow();
                        s.slides.iter().position(|sl| {
                            sl.song_dir
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n == song_dir)
                                && sl.current_verse == verse
                        })
                    };
                    if let Some(i) = idx {
                        state.borrow_mut().current_slide = i;
                        refresh_display(&state, &widgets);
                    }
                }
            }
            glib::Propagation::Stop
        });
    }

    // Bold the hovered verse link. GTK4 does not propagate CSS font-weight
    // to Pango markup links, so we hit-test on motion and rebuild the markup
    // with <b> around whichever verse the cursor is over.
    {
        let label = liturgy_label.clone();
        let state = state.clone();
        let last_hover: Rc<RefCell<Option<(String, u32)>>> = Rc::new(RefCell::new(None));
        let motion = gtk::EventControllerMotion::new();
        {
            let label = label.clone();
            let state = state.clone();
            let last_hover = last_hover.clone();
            motion.connect_motion(move |_, x, y| {
                let s = state.borrow();
                let (_, ranges) = build_liturgy_markup(&s, None);
                if ranges.is_empty() {
                    return;
                }
                let layout = label.layout();
                let (off_x, off_y) = label.layout_offsets();
                let lx = (x as i32 - off_x) * gtk::pango::SCALE;
                let ly = (y as i32 - off_y) * gtk::pango::SCALE;
                let (inside, index, _) = layout.xy_to_index(lx, ly);
                let new_hover = if inside {
                    ranges
                        .iter()
                        .find(|r| r.start <= index && index < r.end)
                        .map(|r| (r.song_dir.clone(), r.verse))
                } else {
                    None
                };
                let mut h = last_hover.borrow_mut();
                if *h != new_hover {
                    let (markup, _) = build_liturgy_markup(
                        &s,
                        new_hover.as_ref().map(|(d, v)| (d.as_str(), *v)),
                    );
                    *h = new_hover;
                    // Rewriting a label's links from inside its own event replaces controllers GTK is still dispatching to.
                    let label = label.clone();
                    glib::idle_add_local_once(move || {
                        if markup.is_empty() {
                            label.set_text("");
                        } else {
                            label.set_markup(&markup);
                        }
                    });
                }
            });
        }
        {
            let label = label.clone();
            let state = state.clone();
            let last_hover = last_hover.clone();
            motion.connect_leave(move |_| {
                let mut h = last_hover.borrow_mut();
                if h.is_some() {
                    *h = None;
                    let label = label.clone();
                    let state = state.clone();
                    glib::idle_add_local_once(move || refresh_liturgy(&state.borrow(), &label));
                }
            });
        }
        liturgy_label.add_controller(motion);
    }

    // Defer the library prerender scan: with ~46k tier entries × ~700µs each
    // to verify "already cached", a synchronous scan blocks window.present for
    // ~20s on a warm cache. Skip entirely when no slides are loaded (nothing
    // user-visible to prefetch yet), otherwise schedule it after the window
    // shows so the UI appears immediately.
    if !state.borrow().slides.is_empty() {
        let state_for_pump = state.clone();
        glib::idle_add_local_once(move || {
            pump_prefetch(&state_for_pump);
        });
    }

    // ── Helpers for signal closures ──

    // Macro to reduce clone boilerplate in signal handlers
    macro_rules! connect {
        ($widget:expr, $method:ident, [$($clone:ident),*], $body:expr) => {{
            $(let $clone = $clone.clone();)*
            $widget.$method($body);
        }};
    }

    // Song type from radio state
    let song_type = {
        let psalm_radio = psalm_radio.clone();
        move || {
            if psalm_radio.is_active() {
                SongType::Psalm
            } else {
                SongType::Hymn
            }
        }
    };

    // ── Signal connections ──

    // Number entry → update verse checkboxes
    connect!(number_entry, connect_changed, [state, verse_box, song_type], move |entry| {
        if let Ok(num) = entry.text().parse::<SongNum>() {
            let verses = state.borrow().library.get(song_type(), num).cloned().unwrap_or_default();
            rebuild_verse_checks(&verse_box, &verses);
        } else {
            rebuild_verse_checks(&verse_box, &[]);
        }
    });

    // Radio toggle → update verse checkboxes
    connect!(psalm_radio, connect_active_notify, [state, verse_box, number_entry, song_type], move |_| {
        if let Ok(num) = number_entry.text().parse::<SongNum>() {
            let verses = state.borrow().library.get(song_type(), num).cloned().unwrap_or_default();
            rebuild_verse_checks(&verse_box, &verses);
        }
    });

    // Prev / Next
    connect!(prev_btn, connect_clicked, [state, widgets, editor_panel, editor], move |_| {
        state.borrow_mut().navigate(-1);
        refresh_display(&state, &widgets);
        if editor_panel.is_visible() {
            load_editor_contents(&state.borrow(), &editor);
        }
    });
    connect!(next_btn, connect_clicked, [state, widgets, editor_panel, editor], move |_| {
        state.borrow_mut().navigate(1);
        refresh_display(&state, &widgets);
        if editor_panel.is_visible() {
            load_editor_contents(&state.borrow(), &editor);
        }
    });
	
	// Remove current song
    connect!(remove_btn, connect_clicked, [state, widgets, liturgy_label, editor_panel, editor], move |_| {
        state.borrow_mut().remove_current_song();
        refresh_display(&state, &widgets);
        refresh_liturgy(&state.borrow(), &liturgy_label);
        if editor_panel.is_visible() {
            load_editor_contents(&state.borrow(), &editor);
        }
    });
	
    // Clear
    connect!(clear_btn, connect_clicked, [state, widgets, liturgy_label], move |_| {
        { let mut s = state.borrow_mut(); s.liturgy.clear(); s.rebuild_slides(); }
        refresh_display(&state, &widgets);
        refresh_liturgy(&state.borrow(), &liturgy_label);
    });

    connect!(export_btn, connect_clicked, [state, window], move |_| {
        choose_pptx_path(&window, &state);
    });

    // Edit toggle
    connect!(edit_btn, connect_toggled, [state, editor_panel, editor, hpaned], move |btn| {
        let active = btn.is_active();
        editor_panel.set_visible(active);
        if active {
            // Default to a 50/50 split; the user can still drag the divider.
            hpaned.set_position(hpaned.width() / 2);
            load_editor_contents(&state.borrow(), &editor);
        }
    });

    // Notes syntax help
    connect!(notes_help_btn, connect_clicked, [window], move |_| {
        let help_text = "\
<b>Notes</b>
Notes are written as letter names: <tt>c d e f g a b</tt>
Follow with a duration number: <tt>c4</tt> (quarter), <tt>d2</tt> (half), <tt>e1</tt> (whole), <tt>f8</tt> (eighth)
Use <tt>r</tt> for rests: <tt>r4</tt> (quarter rest)

<b>Octaves</b>
Notes use relative mode — each note is placed closest to the previous one.
To force a note up an octave, add <tt>'</tt> (apostrophe): <tt>c'</tt>
To force a note down an octave, add <tt>,</tt> (comma): <tt>c,</tt>
These stack: <tt>c''</tt> = two octaves up

<b>Sharps and Flats</b>
Sharp: add <tt>is</tt> after the note name: <tt>fis</tt> (F#), <tt>cis</tt> (C#)
Flat: add <tt>es</tt> after the note name: <tt>bes</tt> (Bb), <tt>ees</tt> (Eb)

<b>Slurs</b>
Put <tt>(</tt> after the first note and <tt>)</tt> after the last note:
<tt>f8( ees8)</tt> — two slurred eighth notes";
        let dialog = gtk::MessageDialog::new(
            Some(&window),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Info,
            gtk::ButtonsType::Close,
            "",
        );
        dialog.set_title(Some("Note Syntax Help"));
        dialog.set_markup(help_text);
        dialog.connect_response(|dlg, _| dlg.close());
        dialog.show();
    });

    // Save & Re-render
    connect!(save_btn, connect_clicked, [state, editor, widgets], move |_| {
        save_and_invalidate(&mut state.borrow_mut(), &editor);
        refresh_display(&state, &widgets);
    });

    // Revert to original files from snapshot
    connect!(revert_btn, connect_clicked, [state, editor, widgets], move |_| {
        {
            let mut s = state.borrow_mut();
            if let Some(slide) = s.slides.get(s.current_slide) {
                let song_dir = slide.song_dir.clone();
                if let Some(ref tmp) = s.originals_dir {
                    let dir_name = song_dir.file_name().unwrap_or_default();
                    let snap_dir = tmp.path().join(dir_name);
                    if snap_dir.exists() {
                        // Copy original files back
                        if let Ok(entries) = std::fs::read_dir(&snap_dir) {
                            for entry in entries.flatten() {
                                let name = entry.file_name();
                                let _ = std::fs::copy(entry.path(), song_dir.join(&name));
                            }
                        }
                        s.invalidate_song(&song_dir);
                    }
                }
            }
            load_editor_contents(&s, &editor);
        }
        refresh_display(&state, &widgets);
    });

    connect!(settings_btn, connect_clicked, [window, state, widgets, export_btn], move |_| {
        show_settings(&window, &state, &widgets, &export_btn);
    });

    // All button — check all and add immediately
    connect!(all_btn, connect_clicked, [state, verse_box, number_entry, song_type, widgets, liturgy_label], move |_| {
        check_all(&verse_box);
        if let Ok(num) = number_entry.text().parse::<SongNum>() {
            let verses = checked_verses(&verse_box);
            state.borrow_mut().add_song_with_verses(song_type(), num, verses);
            number_entry.set_text("");
            rebuild_verse_checks(&verse_box, &[]);
            refresh_display(&state, &widgets);
            refresh_liturgy(&state.borrow(), &liturgy_label);
        }
    });

    // Add button
    connect!(add_btn, connect_clicked, [state, verse_box, number_entry, song_type, widgets, liturgy_label], move |_| {
        if let Ok(num) = number_entry.text().parse::<SongNum>() {
            let verses = checked_verses(&verse_box);
            state.borrow_mut().add_song_with_verses(song_type(), num, verses);
            number_entry.set_text("");
            rebuild_verse_checks(&verse_box, &[]);
            refresh_display(&state, &widgets);
            refresh_liturgy(&state.borrow(), &liturgy_label);
        }
    });

    // Right-click on Add → context menu with "Add and go" (adds + jumps to it)
    {
        let add_and_go_btn = gtk::Button::with_label("Add and go");
        add_and_go_btn.add_css_class("flat");
        let add_popover = gtk::Popover::new();
        add_popover.set_child(Some(&add_and_go_btn));
        add_popover.set_parent(&add_btn);
        add_popover.set_has_arrow(false);

        connect!(add_and_go_btn, connect_clicked, [state, verse_box, number_entry, song_type, widgets, liturgy_label, add_popover], move |_| {
            add_popover.popdown();
            if let Ok(num) = number_entry.text().parse::<SongNum>() {
                let verses = checked_verses(&verse_box);
                let new_slide_idx = state.borrow().slides.len();
                {
                    let mut s = state.borrow_mut();
                    s.add_song_with_verses(song_type(), num, verses);
                    if s.slides.len() > new_slide_idx {
                        s.current_slide = new_slide_idx;
                    }
                }
                number_entry.set_text("");
                rebuild_verse_checks(&verse_box, &[]);
                refresh_display(&state, &widgets);
                refresh_liturgy(&state.borrow(), &liturgy_label);
            }
        });

        let right_click = gtk::GestureClick::new();
        right_click.set_button(gdk::BUTTON_SECONDARY);
        right_click.connect_pressed(move |_, _, _, _| {
            add_popover.popup();
        });
        add_btn.add_controller(right_click);
    }

    // Arrow key navigation
    {
        let state = state.clone();
        let widgets = widgets.clone();
        let editor = editor.clone();
        let editor_panel = editor_panel.clone();
        let kc = gtk::EventControllerKey::new();
        kc.connect_key_pressed(move |_, key, _, modifiers| {
            if key == gdk::Key::s && modifiers.contains(gdk::ModifierType::CONTROL_MASK) && editor_panel.is_visible() {
                save_and_invalidate(&mut state.borrow_mut(), &editor);
                refresh_display(&state, &widgets);
                return glib::Propagation::Stop;
            }
            match key {
                gdk::Key::Left => {
                    state.borrow_mut().navigate(-1);
                    refresh_display(&state, &widgets);
                    if editor_panel.is_visible() {
                        load_editor_contents(&state.borrow(), &editor);
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::Right => {
                    state.borrow_mut().navigate(1);
                    refresh_display(&state, &widgets);
                    if editor_panel.is_visible() {
                        load_editor_contents(&state.borrow(), &editor);
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(kc);
    }

    // ── Offer to submit edits as PR on close ──
    {
        let state = state.clone();
        window.connect_close_request(move |win| {
            // Stop the bounded prefetch loop from queueing further idle ticks so
            // the GTK main loop can quit promptly instead of draining ~33s worth
            // of self-rescheduled work.
            PREFETCH_STOPPED.store(true, Ordering::Relaxed);
            let s = state.borrow();
            let edited = s.edited_song_dirs.clone();
            let originals_path = s.originals_dir.as_ref().map(|td| td.path().to_path_buf());
            drop(s);
            if edited.is_empty() || !has_changes(&edited, originals_path.as_deref()) {
                return glib::Propagation::Proceed;
            }

            if !crate::updater::can_share_edits() {
                let dialog = gtk::MessageDialog::new(
                    Some(win),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Info,
                    gtk::ButtonsType::Ok,
                    "This app was built without the ability to share updates.",
                );
                let win = win.clone();
                dialog.connect_response(move |dlg, _| {
                    dlg.close();
                    win.destroy();
                });
                dialog.show();
                return glib::Propagation::Stop;
            }

            let dialog = gtk::MessageDialog::new(
                Some(win),
                gtk::DialogFlags::MODAL,
                gtk::MessageType::Question,
                gtk::ButtonsType::YesNo,
                "You made edits this session. Submit your corrections for review?",
            );
            let win = win.clone();
            dialog.connect_response(move |dlg, resp| {
                dlg.close();
                if resp == gtk::ResponseType::Yes {
                    let files = collect_pr_files(&edited);
                    let branch = generate_branch_name();
                    let dir_names: Vec<String> = edited
                        .iter()
                        .filter_map(|d| d.file_name().map(|n| n.to_string_lossy().to_string()))
                        .collect();
                    let title = format!("BOP edits: {}", dir_names.join(", "));
                    let body = "Edits from the Book of Praise application.".to_string();
                    match create_pr_with_files("master", &branch, &files, &title, &body) {
                        Ok(url) => eprintln!("PR created: {url}"),
                        Err(e) => eprintln!("Failed to create PR: {e}"),
                    }
                }
                win.destroy();
            });
            dialog.show();
            glib::Propagation::Stop
        });
    }

    window.present();
    glib::timeout_add_local_once(std::time::Duration::from_secs(3), app_update::mark_started_ok);

    // Open the editor panel on startup when requested (mainly for documentation
    // screenshots). Deferred so the paned widget has a real width to split.
    if cli.editor {
        let edit_btn = edit_btn.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            edit_btn.set_active(true);
        });
    }

    // Closure for dialogs that should only appear after LilyPond is confirmed
    // available, so that multiple modal dialogs don't stack on top of each other.
    let run_post_lilypond_dialogs: Rc<dyn Fn()> = {
        let window = window.clone();
        let state = state.clone();
        let widgets = widgets.clone();
        let cli_update = cli.update;
        Rc::new(move || {
            // Closure for the update check, called after the hymn dialog (if any) is dismissed.
            let run_update_check: Rc<dyn Fn()> = {
                let window = window.clone();
                let state = state.clone();
                let widgets = widgets.clone();
                Rc::new(move || {
                    if cli_update && crate::preferences::load().check_updates {
                        check_for_updates(&window, &state, &widgets);
                    }
                })
            };

            // ── Hymn usage report (new year) ──
            if should_report_hymn_usage() {
                let dialog = gtk::Dialog::with_buttons(
                    Some("Hymn Usage Report"),
                    Some(&window),
                    gtk::DialogFlags::MODAL,
                    &[("Send", gtk::ResponseType::Accept), ("Skip", gtk::ResponseType::Cancel)],
                );
                let content = dialog.content_area();
                content.set_spacing(8);
                content.set_margin_start(12);
                content.set_margin_end(12);
                content.set_margin_top(12);
                content.set_margin_bottom(12);

                let label = gtk::Label::new(Some(
                    "It\u{2019}s a new year. Would you like to email last year\u{2019}s hymn usage report?",
                ));
                label.set_wrap(true);
                content.append(&label);

                let entry_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let email_label = gtk::Label::new(Some("Email:"));
                let email_entry = gtk::Entry::new();
                email_entry.set_hexpand(true);
                email_entry.set_placeholder_text(Some("recipient@example.com"));
                entry_box.append(&email_label);
                entry_box.append(&email_entry);
                content.append(&entry_box);

                dialog.connect_response(move |dlg, resp| {
                    dlg.close();
                    if resp == gtk::ResponseType::Accept {
                        let addr = email_entry.text().to_string();
                        if !addr.is_empty() {
                            if let Err(e) = email_hymn_usage(&addr) {
                                eprintln!("Failed to send hymn usage report: {e}");
                            }
                        }
                    }
                    run_update_check();
                });
                dialog.show();
            } else {
                run_update_check();
            }
        })
    };

    // ── Ensure LilyPond is available ──
    let proceed_after_copyright: Rc<dyn Fn()> = {
        let window = window.clone();
        let state = state.clone();
        let widgets = widgets.clone();
        let run_post_lilypond_dialogs = run_post_lilypond_dialogs.clone();
        Rc::new(move || {
            if !render_ly::lilypond_available() {
                let dialog = gtk::MessageDialog::new(
                    Some(&window),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::None,
                    "Download GNU LilyPond from the internet? (required)",
                );
                dialog.add_button("Exit", gtk::ResponseType::Close);
                dialog.add_button("Yes", gtk::ResponseType::Yes);
                let window2 = window.clone();
                let state2 = state.clone();
                let widgets2 = widgets.clone();
                let run_post_lilypond_dialogs = run_post_lilypond_dialogs.clone();
                dialog.connect_response(move |dlg, resp| {
                    if resp == gtk::ResponseType::Yes {
                        dlg.set_text(Some("Downloading LilyPond..."));
                        dlg.set_response_sensitive(gtk::ResponseType::Yes, false);
                        dlg.set_response_sensitive(gtk::ResponseType::Close, false);
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send(render_ly::download_lilypond());
                        });
                        let dlg2 = dlg.clone();
                        let window3 = window2.clone();
                        let state3 = state2.clone();
                        let widgets3 = widgets2.clone();
                        let post_dialogs = run_post_lilypond_dialogs.clone();
                        glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
                            match rx.try_recv() {
                                Ok(Ok(())) => {
                                    dlg2.hide();
                                    dlg2.destroy();
                                    refresh_display(&state3, &widgets3);
                                    pump_prefetch(&state3);
                                    post_dialogs();
                                    glib::ControlFlow::Break
                                }
                                Ok(Err(e)) => {
                                    dlg2.close();
                                    eprintln!("LilyPond download failed: {e}");
                                    window3.destroy();
                                    glib::ControlFlow::Break
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                                Err(_) => { dlg2.close(); window3.destroy(); glib::ControlFlow::Break }
                            }
                        });
                    } else {
                        window2.destroy();
                    }
                });
                dialog.show();
            } else {
                run_post_lilypond_dialogs();
            }
        })
    };

    // ── Copyright acceptance ──
    let prefs = crate::preferences::load();
    if prefs.ccli_license.is_some() {
        proceed_after_copyright();
    } else {
        let dialog = gtk::MessageDialog::new(
            Some(&window),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Info,
            gtk::ButtonsType::None,
            "These songs are under copyright by the standing committee for the Book of Praise. \
             Enter your CCLI License number to continue.",
        );
        dialog.set_title(Some("Copyright Notice"));
        dialog.add_button("Exit", gtk::ResponseType::Close);
        dialog.add_button("Accept", gtk::ResponseType::Accept);
        dialog.set_response_sensitive(gtk::ResponseType::Accept, false);

        let entry_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        entry_box.set_margin_top(8);
        entry_box.set_margin_start(30);
        entry_box.set_margin_end(30);
        let license_entry = gtk::Entry::new();
        license_entry.set_hexpand(true);
        license_entry.set_input_purpose(gtk::InputPurpose::Digits);
        entry_box.append(&gtk::Label::new(Some("CCLI License number:")));
        entry_box.append(&license_entry);
        dialog.content_area().append(&entry_box);

        let remember = gtk::CheckButton::with_label("Remember this setting");
        remember.set_margin_top(8);
        remember.set_margin_bottom(8);
        remember.set_margin_start(30);
        remember.set_margin_end(30);
        dialog.content_area().append(&remember);

        {
            let dialog = dialog.clone();
            license_entry.connect_changed(move |entry| {
                let ok = is_ccli_license(entry.text().trim());
                dialog.set_response_sensitive(gtk::ResponseType::Accept, ok);
            });
        }
        {
            let dialog = dialog.clone();
            license_entry.connect_activate(move |entry| {
                if is_ccli_license(entry.text().trim()) {
                    dialog.response(gtk::ResponseType::Accept);
                }
            });
        }

        let window_for_exit = window.clone();
        let proceed = proceed_after_copyright.clone();
        let state = state.clone();
        let widgets = widgets.clone();
        dialog.connect_response(move |dlg, resp| {
            if resp == gtk::ResponseType::Accept {
                let ccli = license_entry.text().trim().to_string();
                if remember.is_active() {
                    let mut p = crate::preferences::load();
                    p.ccli_license = Some(ccli.clone());
                    if let Err(e) = crate::preferences::save(&p) {
                        eprintln!("Failed to save preferences: {e}");
                    }
                }
                redraw_with_license(&state, &widgets, Some(ccli));
                dlg.destroy();
                proceed();
            } else {
                dlg.destroy();
                window_for_exit.destroy();
            }
        });
        dialog.show();
    }
}
