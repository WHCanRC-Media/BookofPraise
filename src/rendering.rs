use std::path::Path;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::sync::mpsc::{self, Sender};

use gtk4 as gtk;
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use crate::lyric_check;
use crate::model::Slide;
use crate::pptx;
use crate::render_ly;

pub const DEFAULT_RENDER_WIDTH: u32 = 2400;

// Held for the session because a CCLI number entered without "Remember" is never saved.
static CCLI_LICENSE: Mutex<Option<String>> = Mutex::new(None);

pub fn ccli_license() -> Option<String> {
    CCLI_LICENSE.lock().unwrap().clone()
}

pub fn set_ccli_license(license: Option<String>) {
    *CCLI_LICENSE.lock().unwrap() = license;
}

fn license_notice() -> Option<String> {
    ccli_license().map(|n| format!("Music used by permission CCLI License #{n}"))
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn notice_font_size(render_width: u32) -> f32 {
    render_width as f32 / 90.0
}

pub fn title_font_size(render_width: u32) -> f32 {
    render_width as f32 / 40.0
}

/// Text placed around the music on a slide.
pub struct Annotations {
    pub tune: Option<String>,
    pub composer: Option<String>,
    pub footer: Option<String>,
}

impl Annotations {
    pub fn for_slide(slide: &Slide) -> Self {
        let meta = render_ly::read_song_meta(&slide.song_dir);
        let footer = match &meta.credit {
            Some(credit) => Some(credit_line(credit)),
            None => license_notice(),
        };
        Self { tune: meta.tune, composer: meta.composer, footer }
    }

    fn top_pad(&self, render_width: u32) -> u32 {
        render_width / 30
    }

    fn bottom_pad(&self, render_width: u32) -> u32 {
        match self.footer {
            Some(_) => (notice_font_size(render_width) * 1.6) as u32,
            None => 0,
        }
    }

    /// The footer's font size, reduced if needed so the line fits the slide width.
    pub fn footer_font_size(&self, render_width: u32) -> f32 {
        let size = notice_font_size(render_width);
        let available = render_width as f32 - size * 1.2;
        match self.footer.as_deref().and_then(|text| text_width(text, size)) {
            Some(width) if width > available => size * available / width,
            _ => size,
        }
    }
}

fn text_width(text: &str, font_size: f32) -> Option<f32> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="{h}">
          <text x="0" y="{font_size}" font-family="serif" font-size="{font_size}">{}</text>
        </svg>"#,
        xml_escape(text),
        h = font_size * 2.0,
    );
    let mut opt = resvg::usvg::Options::default();
    *opt.fontdb_mut() = FONTDB.clone();
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &opt).ok()?;
    Some(tree.root().abs_bounding_box().width())
}

fn credit_line(credit: &render_ly::Credit) -> String {
    let title = if credit.authors.is_empty() {
        format!("\u{201C}{}\u{201D}", credit.title)
    } else {
        format!("\u{201C}{},\u{201D} by {}", credit.title, credit.authors)
    };
    let license = ccli_license().map_or("CCLI # not set".to_string(), |n| format!("CCLI # {n}"));
    format!("{title} \u{B7} {} \u{B7} {license}", credit.copyright)
}

pub type Pixmap = resvg::tiny_skia::Pixmap;


static FONTDB: LazyLock<resvg::usvg::fontdb::Database> = LazyLock::new(|| {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_system_fonts();
    db
});

/// Parse an SVG file, decompressing svgz and replacing `currentColor` with black for compatibility.
fn load_svg_tree(path: &Path) -> Option<resvg::usvg::Tree> {
    let raw = std::fs::read(path).ok()?;
    let plain = if raw.starts_with(&[0x1f, 0x8b]) {
        resvg::usvg::decompress_svgz(&raw).ok()?
    } else {
        raw
    };
    let data = String::from_utf8_lossy(&plain)
        .replace("currentColor", "black")
        .into_bytes();
    let mut opt = resvg::usvg::Options::default();
    *opt.fontdb_mut() = FONTDB.clone();
    resvg::usvg::Tree::from_data(&data, &opt).ok()
}

/// Rasterize an SVG tree, scaling to `render_width` pixels while preserving aspect ratio.
fn rasterize(tree: &resvg::usvg::Tree, render_width: u32, background: resvg::tiny_skia::Color) -> Option<Pixmap> {
    let size = tree.size();
    if size.width() == 0.0 || size.height() == 0.0 {
        return None;
    }
    let scale = render_width as f32 / size.width();
    let w = (size.width() * scale) as u32;
    let h = (size.height() * scale) as u32;
    let mut pm = Pixmap::new(w, h)?;
    pm.fill(background);
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pm.as_mut(),
    );
    Some(pm)
}

pub fn load_svg_pixmap(path: &Path, render_width: u32) -> Option<Pixmap> {
    rasterize(&load_svg_tree(path)?, render_width, resvg::tiny_skia::Color::WHITE)
}

/// Inclusive pixel bounds of the non-white content, plus a small margin.
struct ContentBounds {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl ContentBounds {
    fn of(src: &Pixmap) -> Self {
        let (w, h) = (src.width() as usize, src.height() as usize);
        let px = src.pixels();
        let white =
            |p: resvg::tiny_skia::PremultipliedColorU8| p.red() > 250 && p.green() > 250 && p.blue() > 250;

        let top = (0..h).find(|&y| (0..w).any(|x| !white(px[y * w + x]))).unwrap_or(0);
        let bot = (0..h).rfind(|&y| (0..w).any(|x| !white(px[y * w + x]))).unwrap_or(h - 1);
        let left = (0..w).find(|&x| (top..=bot).any(|y| !white(px[y * w + x]))).unwrap_or(0);
        let right = (0..w).rfind(|&x| (top..=bot).any(|y| !white(px[y * w + x]))).unwrap_or(w - 1);

        let margin = 4;
        Self {
            left: left.saturating_sub(margin),
            top: top.saturating_sub(margin),
            right: (right + margin).min(w - 1),
            bottom: (bot + margin).min(h - 1),
        }
    }

    fn width(&self) -> usize {
        self.right - self.left + 1
    }

    fn height(&self) -> usize {
        self.bottom - self.top + 1
    }
}

/// Where content of `cw`×`ch` pixels lands in the frame: `(x, y, width, height, scale)`.
fn fit_in_frame(cw: usize, ch: usize, render_width: u32, output_h: u32, title_pad: u32, notice_pad: u32) -> (usize, usize, usize, usize, f32) {
    let frame_margin = 2_usize;
    let avail_w = render_width as usize - frame_margin * 2;
    let avail_h = (output_h - title_pad - notice_pad) as usize - frame_margin * 2;
    let scale = (avail_w as f32 / cw as f32).min(avail_h as f32 / ch as f32);
    let (sw, sh) = ((cw as f32 * scale) as usize, (ch as f32 * scale) as usize);
    let x_off = frame_margin + (avail_w - sw) / 2;
    let y_off = title_pad as usize + frame_margin + (avail_h - sh) / 2;
    (x_off, y_off, sw, sh, scale)
}

/// Crop white edges, center in 16:9 frame with title padding.
pub fn crop_and_frame(src: &Pixmap, render_width: u32, title_pad: u32, notice_pad: u32) -> Option<Pixmap> {
    let output_w = render_width;
    let output_h = render_width * 9 / 16;
    let w = src.width() as usize;
    let px = src.pixels();
    let bounds = ContentBounds::of(src);
    let (cw, ch) = (bounds.width(), bounds.height());
    let (x_off, y_off, sw, sh, scale) = fit_in_frame(cw, ch, render_width, output_h, title_pad, notice_pad);

    let mut out = Pixmap::new(output_w, output_h)?;
    out.fill(resvg::tiny_skia::Color::WHITE);
    for dy in 0..sh {
        for dx in 0..sw {
            let sx = ((dx as f32 / scale) as usize).min(cw - 1);
            let sy = ((dy as f32 / scale) as usize).min(ch - 1);
            out.pixels_mut()[(y_off + dy) * output_w as usize + x_off + dx] =
                px[(bounds.top + sy) * w + bounds.left + sx];
        }
    }
    Some(out)
}

/// Render a song title and verse indicator into the top region of the pixmap
/// using an inline SVG overlay. The current verse is shown in black, others in grey.
fn render_title(pixmap: &mut Pixmap, slide: &Slide, render_width: u32) {
    let font_size = title_font_size(render_width);

    let verses: String = slide
        .all_verses
        .iter()
        .map(|&v| {
            let color = if v == slide.current_verse { "black" } else { "grey" };
            format!(r#"<tspan fill="{color}">{v} </tspan>"#)
        })
        .collect();

    let title = xml_escape(&slide.title);

    let w = pixmap.width();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
          <text x="{cx}" y="{y}" font-family="serif" font-size="{fs}"
                text-anchor="middle" fill="black">
            <tspan>{title}: </tspan>{verses}
          </text>
        </svg>"#,
        h = (font_size * 2.0) as u32,
        cx = w / 2,
        y = title_baseline(render_width),
        fs = font_size,
    );
    render_overlay(pixmap, &svg);
}

/// Serif capitals stand about this fraction of the font size above the baseline.
const CAP_HEIGHT: f32 = 0.66;

fn title_baseline(render_width: u32) -> f32 {
    title_font_size(render_width) * 1.3
}

/// Baseline that puts the top of the tune and composer level with the top of the title.
fn attribution_baseline(render_width: u32) -> f32 {
    let title_top = title_baseline(render_width) - title_font_size(render_width) * CAP_HEIGHT;
    title_top + notice_font_size(render_width) * CAP_HEIGHT
}

fn render_attribution(pixmap: &mut Pixmap, annotations: &Annotations, render_width: u32) {
    let font_size = notice_font_size(render_width);
    let w = pixmap.width() as f32;
    let y = attribution_baseline(render_width);
    let text = |x: f32, anchor: &str, value: &Option<String>| {
        value.as_deref().map_or(String::new(), |v| {
            format!(r#"<text x="{x}" y="{y}" text-anchor="{anchor}">{}</text>"#, xml_escape(v))
        })
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
          <g font-family="serif" font-size="{font_size}" fill="rgb(68,68,68)">{tune}{composer}</g>
        </svg>"#,
        h = pixmap.height(),
        tune = text(font_size * 0.6, "start", &annotations.tune),
        composer = text(w - font_size * 0.6, "end", &annotations.composer),
    );
    render_overlay(pixmap, &svg);
}

fn render_footer(pixmap: &mut Pixmap, annotations: &Annotations, render_width: u32) {
    let Some(text) = &annotations.footer else { return };
    let font_size = annotations.footer_font_size(render_width);
    let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
          <text x="{x}" y="{y}" font-family="serif" font-size="{font_size}"
                text-anchor="end" fill="rgb(68,68,68)">{text}</text>
        </svg>"#,
        x = w - notice_font_size(render_width) * 0.6,
        y = h - notice_font_size(render_width) * 0.5,
        text = xml_escape(text),
    );
    render_overlay(pixmap, &svg);
}

fn render_overlay(pixmap: &mut Pixmap, svg: &str) {
    let mut opt = resvg::usvg::Options::default();
    *opt.fontdb_mut() = FONTDB.clone();
    if let Ok(tree) = resvg::usvg::Tree::from_data(svg.as_bytes(), &opt) {
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::default(),
            &mut pixmap.as_mut(),
        );
    }
}

/// Load a slide's SVG, crop whitespace, frame it in 16:9 with a
/// title overlay, and return a GDK texture ready for display.
pub fn load_slide_texture(slide: &Slide, render_width: u32) -> Option<gdk::Texture> {
    let cached = render_ly::svg_path_for_verse(&slide.song_dir, slide.current_verse, slide.part)?;
    let n_parts = render_ly::num_parts_for_verse(&slide.song_dir, slide.current_verse);
    lyric_check::check(
        &slide.song_dir,
        slide.current_verse,
        slide.part,
        &cached,
        n_parts,
    );
    let raw = load_svg_pixmap(&cached, render_width)?;

    let annotations = Annotations::for_slide(slide);
    let mut framed = crop_and_frame(
        &raw,
        render_width,
        annotations.top_pad(render_width),
        annotations.bottom_pad(render_width),
    )?;
    render_title(&mut framed, slide, render_width);
    render_attribution(&mut framed, &annotations, render_width);
    render_footer(&mut framed, &annotations, render_width);

    let (w, h) = (framed.width(), framed.height());
    let bytes = glib::Bytes::from(framed.data());
    Some(
        gdk::MemoryTexture::new(w as i32, h as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, (w * 4) as usize)
            .upcast(),
    )
}

fn outlined_svg(tree: &resvg::usvg::Tree, color: &str) -> String {
    let opt = resvg::usvg::WriteOptions {
        indent: resvg::usvg::Indent::None,
        attributes_indent: resvg::usvg::Indent::None,
        ..Default::default()
    };
    let size = tree.size();
    // Office scales an SVG by its viewBox, which usvg does not write.
    tree.to_string(&opt)
        .replacen(
            "<svg ",
            &format!(r#"<svg viewBox="0 0 {} {}" "#, size.width(), size.height()),
            1,
        )
        .replace("#000000", &format!("#{color}"))
}

/// Lay out a slide for PowerPoint as `load_slide_texture` frames it on screen, keeping the
/// music as vector SVG in the template's text colour with the lyrics outlined so no font is needed.
pub fn pptx_slide(slide: &Slide, render_width: u32, deck: &pptx::Template) -> Option<pptx::Slide> {
    let svg_path = render_ly::svg_path_for_verse(&slide.song_dir, slide.current_verse, slide.part)?;
    let tree = load_svg_tree(&svg_path)?;
    let raw = rasterize(&tree, render_width, resvg::tiny_skia::Color::WHITE)?;
    let bounds = ContentBounds::of(&raw);
    let annotations = Annotations::for_slide(slide);
    let frame_h = (render_width as i64 * deck.height / deck.width) as u32;
    let (x_off, y_off, sw, sh, _) = fit_in_frame(
        bounds.width(),
        bounds.height(),
        render_width,
        frame_h,
        annotations.top_pad(render_width),
        annotations.bottom_pad(render_width),
    );

    let emu = |px: f32| (px * deck.width as f32 / render_width as f32).round() as i64;
    let pt = |px: f32| emu(px) as f32 / 12_700.0;
    let (raw_w, raw_h) = (raw.width() as f32, raw.height() as f32);

    let title_size = title_font_size(render_width);
    let mut title_runs = vec![(format!("{}: ", slide.title), 100)];
    title_runs.extend(slide.all_verses.iter().map(|&v| {
        (format!("{v} "), if v == slide.current_verse { 100 } else { 50 })
    }));
    let mut texts = vec![pptx::TextBox {
        rect: pptx::Rect { x: 0, y: emu(title_size * 0.3), w: deck.width, h: emu(title_size * 1.5) },
        size_pt: pt(title_size),
        align: pptx::Align::Center,
        runs: title_runs,
    }];

    let size = notice_font_size(render_width);
    let inset = emu(size * 0.6);
    let small_line = |baseline: f32, size: f32, align: pptx::Align, text: &str| pptx::TextBox {
        rect: pptx::Rect { x: inset, y: emu(baseline - size * 1.05), w: deck.width - 2 * inset, h: emu(size * 1.3) },
        size_pt: pt(size),
        align,
        runs: vec![(text.to_string(), 75)],
    };
    let top = attribution_baseline(render_width);
    if let Some(tune) = &annotations.tune {
        texts.push(small_line(top, size, pptx::Align::Left, tune));
    }
    if let Some(composer) = &annotations.composer {
        texts.push(small_line(top, size, pptx::Align::Right, composer));
    }
    if let Some(footer) = &annotations.footer {
        let baseline = frame_h as f32 - size * 0.5;
        texts.push(small_line(baseline, annotations.footer_font_size(render_width), pptx::Align::Right, footer));
    }

    let part = if render_ly::num_parts_for_verse(&slide.song_dir, slide.current_verse) > 1 {
        format!(" part {}", slide.part + 1)
    } else {
        String::new()
    };
    let svg = outlined_svg(&tree, &deck.text_color);
    let recoloured = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let fallback = rasterize(&recoloured, render_width / 2, resvg::tiny_skia::Color::TRANSPARENT)?;
    Some(pptx::Slide {
        name: format!("{} verse {}{part}", slide.title, slide.current_verse),
        svg,
        png: fallback.encode_png().ok()?,
        crop: pptx::Crop {
            left: bounds.left as f32 / raw_w,
            top: bounds.top as f32 / raw_h,
            right: (raw_w - bounds.right as f32 - 1.0) / raw_w,
            bottom: (raw_h - bounds.bottom as f32 - 1.0) / raw_h,
        },
        picture: pptx::Rect { x: emu(x_off as f32), y: emu(y_off as f32), w: emu(sw as f32), h: emu(sh as f32) },
        texts,
    })
}

/// Render a single-colour icon, drawn in black in `svg`, in `color` at `size` pixels square.
pub fn icon_texture(svg: &str, color: &gdk::RGBA, size: u32) -> Option<gdk::Texture> {
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        (color.red() * 255.0).round() as u8,
        (color.green() * 255.0).round() as u8,
        (color.blue() * 255.0).round() as u8,
    );
    let tree = resvg::usvg::Tree::from_str(&svg.replace("#000000", &hex), &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = rasterize(&tree, size, resvg::tiny_skia::Color::TRANSPARENT)?;
    if color.alpha() < 1.0 {
        for px in pixmap.pixels_mut() {
            let a = |c: u8| (c as f32 * color.alpha()).round() as u8;
            *px = resvg::tiny_skia::PremultipliedColorU8::from_rgba(a(px.red()), a(px.green()), a(px.blue()), a(px.alpha()))?;
        }
    }
    let (w, h) = (pixmap.width(), pixmap.height());
    let bytes = glib::Bytes::from(pixmap.data());
    Some(
        gdk::MemoryTexture::new(w as i32, h as i32, gdk::MemoryFormat::R8g8b8a8Premultiplied, &bytes, (w * 4) as usize)
            .upcast(),
    )
}

/// Return the path to the Current.png file in the cache directory.
pub fn current_png_path() -> std::path::PathBuf {
    render_ly::cache_dir().join("Current.png")
}

/// Channel to a single background worker that writes Current.png.
/// We send the latest texture and the worker drains the queue so that under
/// rapid navigation only the most-recent frame is actually encoded.
static PNG_TX: OnceLock<Mutex<Sender<gdk::Texture>>> = OnceLock::new();

fn write_current_png(texture: &gdk::Texture) {
    let current_png = current_png_path();
    if let Some(parent) = current_png.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = current_png.with_extension("png.tmp");
    if texture.save_to_png(&tmp).is_ok() {
        #[cfg(windows)]
        let _ = std::fs::remove_file(&current_png);
        let _ = std::fs::rename(&tmp, &current_png);
    }
}

/// Queue a texture to be saved as Current.png on a background thread.
/// PNG encoding of a 2400×1350 frame is slow; doing it on the UI thread
/// stalled slide navigation. The worker drops stale frames so rapid
/// Prev/Next only encodes the last one.
pub fn save_current_png(texture: &gdk::Texture) {
    let tx = PNG_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<gdk::Texture>();
        std::thread::spawn(move || {
            while let Ok(mut tex) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    tex = newer;
                }
                write_current_png(&tex);
            }
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = tx.lock() {
        let _ = tx.send(texture.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credit() -> render_ly::Credit {
        render_ly::Credit {
            title: "How Long Will You Forget Me".into(),
            authors: "Christopher Idle".into(),
            copyright: "© 1990 Jubilate Hymns Ltd.".into(),
        }
    }

    #[test]
    fn credit_line_joins_the_scbp_parts_and_flags_a_missing_licence() {
        set_ccli_license(Some("12345678".into()));
        assert_eq!(
            credit_line(&credit()),
            "\u{201C}How Long Will You Forget Me,\u{201D} by Christopher Idle \u{B7} © 1990 Jubilate Hymns Ltd. \u{B7} CCLI # 12345678"
        );
        set_ccli_license(None);
        assert!(credit_line(&credit()).ends_with("CCLI # not set"));
    }

    #[test]
    fn a_long_footer_shrinks_to_fit_the_slide() {
        let footer = |text: &str| Annotations { tune: None, composer: None, footer: Some(text.into()) };
        let full = notice_font_size(2400);
        assert_eq!(footer("short").footer_font_size(2400), full);
        assert!(footer(&"long credit text ".repeat(20)).footer_font_size(2400) < full);
    }
}



