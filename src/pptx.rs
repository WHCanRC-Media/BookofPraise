use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use regex::Regex;
use zip::write::SimpleFileOptions;

pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// Fraction of the image trimmed from each edge.
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Text in the template's text colour; each run carries its opacity in percent.
pub struct TextBox {
    pub rect: Rect,
    pub size_pt: f32,
    pub align: Align,
    pub runs: Vec<(String, u8)>,
}

pub struct Slide {
    pub name: String,
    pub svg: String,
    pub png: Vec<u8>,
    pub crop: Crop,
    pub picture: Rect,
    pub texts: Vec<TextBox>,
}

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const XML_DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CONTENT_TYPES: &str = "[Content_Types].xml";
const EMPTY_GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn capture(text: &str, pattern: &str) -> Option<String> {
    Regex::new(pattern).ok()?.captures(text).map(|c| c[1].to_string())
}

fn attr(tag: &str, name: &str) -> Option<String> {
    capture(tag, &format!(r#"\b{name}="([^"]*)""#))
}

struct Relation {
    tag: String,
    kind: String,
    target: String,
}

fn relations(rels_xml: &str) -> Vec<Relation> {
    Regex::new(r"<Relationship\b[^>]*>")
        .unwrap()
        .find_iter(rels_xml)
        .map(|m| m.as_str())
        .filter(|tag| attr(tag, "TargetMode").as_deref() != Some("External"))
        .filter_map(|tag| {
            Some(Relation {
                tag: tag.to_string(),
                kind: attr(tag, "Type")?,
                target: attr(tag, "Target")?,
            })
        })
        .collect()
}

fn rels(entries: &[(&str, &str, &str)]) -> String {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| relation(id, kind, target))
        .collect();
    format!(r#"{XML_DECL}<Relationships xmlns="{PKG_REL_NS}">{body}</Relationships>"#)
}

fn relation(id: &str, kind: &str, target: &str) -> String {
    let ty = if kind.contains("://") { kind.to_string() } else { format!("{REL_NS}/{kind}") };
    format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{target}"/>"#)
}

fn dir_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

fn resolve(from_part: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut segments: Vec<&str> = dir_of(from_part).split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                segments.pop();
            }
            "." | "" => {}
            s => segments.push(s),
        }
    }
    segments.join("/")
}

fn relative(from_dir: &str, to_part: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = to_part.split('/').collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = vec![".."; from.len() - common];
    out.extend(&to[common..]);
    out.join("/")
}

fn plain_content_types() -> String {
    format!(
        r#"{XML_DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/ppt/presProps.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presProps+xml"/><Override PartName="/ppt/tableStyles.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#
    )
}

fn plain_presentation() -> String {
    format!(
        r#"{XML_DECL}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#
    )
}

fn plain_slide_master() -> String {
    format!(
        r#"{XML_DECL}<p:sldMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{EMPTY_GROUP}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#
    )
}

fn plain_slide_layout() -> String {
    format!(
        r#"{XML_DECL}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="Blank"><p:spTree>{EMPTY_GROUP}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
    )
}

fn plain_theme() -> String {
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let line = r#"<a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>"#;
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    let fonts = r#"<a:latin typeface="Times New Roman"/><a:ea typeface=""/><a:cs typeface=""/>"#;
    format!(
        r#"{XML_DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Book of Praise"><a:themeElements><a:clrScheme name="Book of Praise"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="444444"/></a:dk2><a:lt2><a:srgbClr val="EEEEEE"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Book of Praise"><a:majorFont>{fonts}</a:majorFont><a:minorFont>{fonts}</a:minorFont></a:fontScheme><a:fmtScheme name="Book of Praise"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{line}{line}{line}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
    )
}

fn plain_parts() -> BTreeMap<String, Vec<u8>> {
    let parts: [(&str, String); 13] = [
        (CONTENT_TYPES, plain_content_types()),
        ("_rels/.rels", rels(&[
            ("rId1", "officeDocument", "ppt/presentation.xml"),
            ("rId2", &format!("{PKG_REL_NS}/metadata/core-properties"), "docProps/core.xml"),
            ("rId3", "extended-properties", "docProps/app.xml"),
        ])),
        ("docProps/core.xml", format!(
            r#"{XML_DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"/>"#
        )),
        ("docProps/app.xml", format!(
            r#"{XML_DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Book of Praise</Application></Properties>"#
        )),
        ("ppt/presentation.xml", plain_presentation()),
        ("ppt/_rels/presentation.xml.rels", rels(&[
            ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
            ("rId2", "theme", "theme/theme1.xml"),
            ("rId3", "presProps", "presProps.xml"),
            ("rId4", "tableStyles", "tableStyles.xml"),
        ])),
        ("ppt/presProps.xml", format!(r#"{XML_DECL}<p:presentationPr {NS}/>"#)),
        ("ppt/tableStyles.xml", format!(
            r#"{XML_DECL}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>"#
        )),
        ("ppt/theme/theme1.xml", plain_theme()),
        ("ppt/slideMasters/slideMaster1.xml", plain_slide_master()),
        ("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(&[
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("rId2", "theme", "../theme/theme1.xml"),
        ])),
        ("ppt/slideLayouts/slideLayout1.xml", plain_slide_layout()),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(&[
            ("rId1", "slideMaster", "../slideMasters/slideMaster1.xml"),
        ])),
    ];
    parts.into_iter().map(|(name, xml)| (name.to_string(), xml.into_bytes())).collect()
}

/// A deck to add slides to: the user's PowerPoint template, or plain white slides.
pub struct Template {
    parts: BTreeMap<String, Vec<u8>>,
    presentation: String,
    layout: String,
    pub width: i64,
    pub height: i64,
    /// The colour of text on the template's slides, as `RRGGBB`.
    pub text_color: String,
}

impl Template {
    pub fn plain() -> Self {
        Self::from_parts(plain_parts()).expect("the built-in template is valid")
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|_| "not a PowerPoint file".to_string())?;
        let mut parts = BTreeMap::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
            parts.insert(entry.name().to_string(), data);
        }
        Self::from_parts(parts)
    }

    fn from_parts(mut parts: BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let text = |parts: &BTreeMap<String, Vec<u8>>, name: &str| -> Result<String, String> {
            parts
                .get(name)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .ok_or_else(|| "not a PowerPoint file".to_string())
        };
        let related = |parts: &BTreeMap<String, Vec<u8>>, part: &str, kind: &str| -> Vec<String> {
            parts
                .get(&rels_path(part))
                .map(|b| relations(&String::from_utf8_lossy(b)))
                .unwrap_or_default()
                .into_iter()
                .filter(|r| r.kind.ends_with(kind))
                .map(|r| resolve(part, &r.target))
                .collect()
        };

        let presentation = related(&parts, "", "/officeDocument")
            .into_iter()
            .next()
            .ok_or("not a PowerPoint file")?;
        if !text(&parts, &presentation)?.contains("<p:presentation") {
            return Err("not a PowerPoint file".into());
        }
        remove_slides(&mut parts, &presentation)?;

        let layouts: Vec<String> = related(&parts, &presentation, "/slideMaster")
            .iter()
            .flat_map(|master| related(&parts, master, "/slideLayout"))
            .collect();
        let blank = Regex::new(r#"<p:sldLayout\b[^>]*\btype="blank""#).unwrap();
        let layout = layouts
            .iter()
            .find(|l| parts.get(*l).is_some_and(|b| blank.is_match(&String::from_utf8_lossy(b))))
            .or(layouts.first())
            .ok_or("the template has no slide layouts")?
            .clone();

        let master = related(&parts, &layout, "/slideMaster").into_iter().next().ok_or("the template's layout has no master")?;
        let theme = related(&parts, &master, "/theme").into_iter().next();
        let text_color = match theme {
            Some(theme) => theme_text_color(&text(&parts, &master)?, &text(&parts, &theme)?),
            None => "000000".to_string(),
        };

        let pres = text(&parts, &presentation)?;
        let size = Regex::new(r"<p:sldSz\b[^>]*>").unwrap().find(&pres).map(|m| m.as_str().to_string()).unwrap_or_default();
        let dim = |name| attr(&size, name).and_then(|v| v.parse::<i64>().ok()).filter(|&v| v > 0);
        let (width, height) = (dim("cx").unwrap_or(12_192_000), dim("cy").unwrap_or(6_858_000));

        Ok(Self { parts, presentation, layout, width, height, text_color })
    }

    pub fn write(self, path: &Path, slides: Vec<Slide>) -> Result<(), String> {
        let mut parts = self.parts;
        let text = |parts: &BTreeMap<String, Vec<u8>>, name: &str| {
            String::from_utf8_lossy(parts.get(name).map(Vec::as_slice).unwrap_or_default()).into_owned()
        };
        let pres_rels_path = rels_path(&self.presentation);
        let mut pres = text(&parts, &self.presentation);
        let mut pres_rels = text(&parts, &pres_rels_path);
        let mut types = text(&parts, CONTENT_TYPES)
            .replace("presentationml.template.main+xml", "presentationml.presentation.main+xml");

        let layout_target = relative("ppt/slides", &self.layout);
        let (mut ids, mut new_rels, mut overrides) = (String::new(), String::new(), String::new());
        for (i, slide) in slides.into_iter().enumerate() {
            let n = i + 1;
            let part = format!("ppt/slides/slide{n}.xml");
            parts.insert(part.clone(), slide_xml(&slide).into_bytes());
            parts.insert(rels_path(&part), rels(&[
                ("rId1", "slideLayout", &layout_target),
                ("rId2", "image", &format!("../media/bop{n}.png")),
                ("rId3", "image", &format!("../media/bop{n}.svg")),
            ]).into_bytes());
            parts.insert(format!("ppt/media/bop{n}.png"), slide.png);
            parts.insert(format!("ppt/media/bop{n}.svg"), slide.svg.into_bytes());

            let rel_id = format!("rIdBop{n}");
            new_rels += &relation(&rel_id, "slide", &relative(dir_of(&self.presentation), &part));
            ids += &format!(r#"<p:sldId id="{}" r:id="{rel_id}"/>"#, 256 + i);
            overrides += &format!(r#"<Override PartName="/{part}" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#);
        }
        for (ext, mime) in [("png", "image/png"), ("svg", "image/svg+xml")] {
            if !Regex::new(&format!(r#"(?i)<Default\b[^>]*\bExtension="{ext}""#)).unwrap().is_match(&types) {
                overrides += &format!(r#"<Default Extension="{ext}" ContentType="{mime}"/>"#);
            }
        }

        pres = pres.replacen("<p:sldSz", &format!("<p:sldIdLst>{ids}</p:sldIdLst><p:sldSz"), 1);
        pres_rels = pres_rels.replacen("</Relationships>", &format!("{new_rels}</Relationships>"), 1);
        types = types.replacen("</Types>", &format!("{overrides}</Types>"), 1);
        parts.insert(self.presentation, pres.into_bytes());
        parts.insert(pres_rels_path, pres_rels.into_bytes());
        parts.insert(CONTENT_TYPES.to_string(), types.into_bytes());

        let write = || -> zip::result::ZipResult<()> {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(path)?);
            let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in &parts {
                zip.start_file(name.as_str(), opts)?;
                zip.write_all(data)?;
            }
            zip.finish()?;
            Ok(())
        };
        write().map_err(|e| e.to_string())
    }
}

fn remove_slides(parts: &mut BTreeMap<String, Vec<u8>>, presentation: &str) -> Result<(), String> {
    let pres_rels_path = rels_path(presentation);
    let mut pres_rels = parts
        .get(&pres_rels_path)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .ok_or("not a PowerPoint file")?;
    for rel in relations(&pres_rels).into_iter().filter(|r| r.kind.ends_with("/slide")) {
        pres_rels = pres_rels.replace(&rel.tag, "");
    }
    parts.insert(pres_rels_path, pres_rels.into_bytes());

    let mut pres = String::from_utf8_lossy(&parts[presentation]).into_owned();
    for pattern in [
        r"(?s)<p:sldIdLst\s*/>|<p:sldIdLst>.*?</p:sldIdLst>",
        r"(?s)<p:custShowLst\s*/>|<p:custShowLst>.*?</p:custShowLst>",
        r#"(?s)<p:ext uri="[^"]*">\s*<p14:sectionLst.*?</p:ext>"#,
    ] {
        pres = Regex::new(pattern).unwrap().replace_all(&pres, "").into_owned();
    }
    parts.insert(presentation.to_string(), pres.into_bytes());

    drop_unreachable(parts);
    Ok(())
}

/// Every part must be reachable through relationships, so drop what only the removed slides used.
fn drop_unreachable(parts: &mut BTreeMap<String, Vec<u8>>) {
    let mut keep: HashSet<String> = HashSet::from([CONTENT_TYPES.to_string()]);
    let mut pending = vec![String::new()];
    while let Some(part) = pending.pop() {
        let Some(rels_xml) = parts.get(&rels_path(&part)) else { continue };
        keep.insert(rels_path(&part));
        for rel in relations(&String::from_utf8_lossy(rels_xml)) {
            let target = resolve(&part, &rel.target);
            if parts.contains_key(&target) && keep.insert(target.clone()) {
                pending.push(target);
            }
        }
    }
    parts.retain(|name, _| keep.contains(name));

    let types = String::from_utf8_lossy(&parts[CONTENT_TYPES]).into_owned();
    let types = Regex::new(r"<Override\b[^>]*>").unwrap().replace_all(&types, |c: &regex::Captures| {
        let gone = attr(&c[0], "PartName").is_some_and(|p| !keep.contains(p.trim_start_matches('/')));
        if gone { String::new() } else { c[0].to_string() }
    });
    parts.insert(CONTENT_TYPES.to_string(), types.into_owned().into_bytes());
}

fn theme_text_color(master: &str, theme: &str) -> String {
    let slot = capture(master, r#"<p:clrMap\b[^>]*\btx1="(\w+)""#).unwrap_or_else(|| "dk1".into());
    capture(
        theme,
        &format!(r#"<a:{slot}>\s*<a:(?:srgbClr\b[^>]*\bval|sysClr\b[^>]*\blastClr)="([0-9A-Fa-f]{{6}})""#),
    )
    .unwrap_or_else(|| "000000".into())
}

fn xfrm(r: &Rect) -> String {
    format!(r#"<a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#, r.x, r.y, r.w, r.h)
}

fn thousandths_of_percent(fraction: f32) -> i64 {
    (fraction * 100_000.0).round() as i64
}

fn picture(slide: &Slide) -> String {
    let c = &slide.crop;
    format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="Music" descr="{name}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"><a:extLst><a:ext uri="{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}"><asvg:svgBlip xmlns:asvg="http://schemas.microsoft.com/office/drawing/2016/SVG/main" r:embed="rId3"/></a:ext></a:extLst></a:blip><a:srcRect l="{l}" t="{t}" r="{r}" b="{b}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#,
        name = esc(&slide.name),
        l = thousandths_of_percent(c.left),
        t = thousandths_of_percent(c.top),
        r = thousandths_of_percent(c.right),
        b = thousandths_of_percent(c.bottom),
        xfrm = xfrm(&slide.picture),
    )
}

fn text_box(id: usize, text: &TextBox) -> String {
    let (algn, anchor) = match text.align {
        Align::Left => ("l", "b"),
        Align::Center => ("ctr", "t"),
        Align::Right => ("r", "b"),
    };
    let sz = (text.size_pt * 100.0).round() as i64;
    let runs: String = text
        .runs
        .iter()
        .map(|(t, opacity)| {
            let alpha = if *opacity < 100 { format!(r#"<a:alpha val="{}"/>"#, *opacity as u32 * 1000) } else { String::new() };
            format!(
                r#"<a:r><a:rPr lang="en-US" sz="{sz}" dirty="0"><a:solidFill><a:schemeClr val="tx1">{alpha}</a:schemeClr></a:solidFill><a:latin typeface="+mn-lt"/></a:rPr><a:t>{}</a:t></a:r>"#,
                esc(t)
            )
        })
        .collect();
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Text {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="0" tIns="0" rIns="0" bIns="0" anchor="{anchor}"><a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:pPr algn="{algn}"/>{runs}</a:p></p:txBody></p:sp>"#,
        xfrm = xfrm(&text.rect),
    )
}

fn slide_xml(slide: &Slide) -> String {
    let texts: String = slide
        .texts
        .iter()
        .enumerate()
        .map(|(i, t)| text_box(i + 3, t))
        .collect();
    format!(
        r#"{XML_DECL}<p:sld {NS}><p:cSld><p:spTree>{EMPTY_GROUP}{pic}{texts}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#,
        pic = picture(slide),
    )
}
