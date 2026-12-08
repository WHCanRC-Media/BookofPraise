use std::io::Write;
use std::path::Path;

use zip::write::SimpleFileOptions;

pub const SLIDE_W: i64 = 12_192_000;
pub const SLIDE_H: i64 = 6_858_000;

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
    Center,
    Right,
}

pub struct TextBox {
    pub rect: Rect,
    pub size_pt: f32,
    pub align: Align,
    pub runs: Vec<(String, &'static str)>,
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
const EMPTY_GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn rels(entries: &[(&str, &str, &str)]) -> String {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            let ty = if kind.contains("://") { kind.to_string() } else { format!("{REL_NS}/{kind}") };
            format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{target}"/>"#)
        })
        .collect();
    format!(r#"{XML_DECL}<Relationships xmlns="{PKG_REL_NS}">{body}</Relationships>"#)
}

fn content_types(n_slides: usize) -> String {
    let slides: String = (1..=n_slides)
        .map(|i| format!(r#"<Override PartName="/ppt/slides/slide{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#))
        .collect();
    format!(
        r#"{XML_DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="svg" ContentType="image/svg+xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/ppt/presProps.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presProps+xml"/><Override PartName="/ppt/tableStyles.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>{slides}</Types>"#
    )
}

fn presentation(n_slides: usize) -> String {
    let ids: String = (0..n_slides)
        .map(|i| format!(r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, i + 5))
        .collect();
    format!(
        r#"{XML_DECL}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="{SLIDE_W}" cy="{SLIDE_H}"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#
    )
}

fn presentation_rels(n_slides: usize) -> String {
    let slide_targets: Vec<(String, String)> = (1..=n_slides)
        .map(|i| (format!("rId{}", i + 4), format!("slides/slide{i}.xml")))
        .collect();
    let mut entries = vec![
        ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
        ("rId2", "theme", "theme/theme1.xml"),
        ("rId3", "presProps", "presProps.xml"),
        ("rId4", "tableStyles", "tableStyles.xml"),
    ];
    entries.extend(slide_targets.iter().map(|(id, t)| (id.as_str(), "slide", t.as_str())));
    rels(&entries)
}

fn slide_master() -> String {
    format!(
        r#"{XML_DECL}<p:sldMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{EMPTY_GROUP}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#
    )
}

fn slide_layout() -> String {
    format!(
        r#"{XML_DECL}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="Blank"><p:spTree>{EMPTY_GROUP}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
    )
}

fn theme() -> String {
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let line = r#"<a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>"#;
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    let fonts = r#"<a:latin typeface="Times New Roman"/><a:ea typeface=""/><a:cs typeface=""/>"#;
    format!(
        r#"{XML_DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Book of Praise"><a:themeElements><a:clrScheme name="Book of Praise"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="444444"/></a:dk2><a:lt2><a:srgbClr val="EEEEEE"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Book of Praise"><a:majorFont>{fonts}</a:majorFont><a:minorFont>{fonts}</a:minorFont></a:fontScheme><a:fmtScheme name="Book of Praise"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{line}{line}{line}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
    )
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
        Align::Center => ("ctr", "t"),
        Align::Right => ("r", "b"),
    };
    let sz = (text.size_pt * 100.0).round() as i64;
    let runs: String = text
        .runs
        .iter()
        .map(|(t, color)| {
            format!(
                r#"<a:r><a:rPr lang="en-US" sz="{sz}" dirty="0"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:latin typeface="Times New Roman"/></a:rPr><a:t>{}</a:t></a:r>"#,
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

pub fn write(path: &Path, title: &str, slides: &[Slide]) -> zip::result::ZipResult<()> {
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let n = slides.len();

    let put = |zip: &mut zip::ZipWriter<std::fs::File>, name: &str, data: &[u8]| -> zip::result::ZipResult<()> {
        zip.start_file(name, opts)?;
        zip.write_all(data)?;
        Ok(())
    };

    put(&mut zip, "[Content_Types].xml", content_types(n).as_bytes())?;
    put(&mut zip, "_rels/.rels", rels(&[
        ("rId1", "officeDocument", "ppt/presentation.xml"),
        ("rId2", &format!("{PKG_REL_NS}/metadata/core-properties"), "docProps/core.xml"),
        ("rId3", "extended-properties", "docProps/app.xml"),
    ]).as_bytes())?;
    put(&mut zip, "docProps/core.xml", format!(
        r#"{XML_DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title></cp:coreProperties>"#,
        esc(title)
    ).as_bytes())?;
    put(&mut zip, "docProps/app.xml", format!(
        r#"{XML_DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Book of Praise</Application><Slides>{n}</Slides></Properties>"#
    ).as_bytes())?;
    put(&mut zip, "ppt/presentation.xml", presentation(n).as_bytes())?;
    put(&mut zip, "ppt/_rels/presentation.xml.rels", presentation_rels(n).as_bytes())?;
    put(&mut zip, "ppt/presProps.xml", format!(r#"{XML_DECL}<p:presentationPr {NS}/>"#).as_bytes())?;
    put(&mut zip, "ppt/tableStyles.xml", format!(
        r#"{XML_DECL}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>"#
    ).as_bytes())?;
    put(&mut zip, "ppt/theme/theme1.xml", theme().as_bytes())?;
    put(&mut zip, "ppt/slideMasters/slideMaster1.xml", slide_master().as_bytes())?;
    put(&mut zip, "ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(&[
        ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
        ("rId2", "theme", "../theme/theme1.xml"),
    ]).as_bytes())?;
    put(&mut zip, "ppt/slideLayouts/slideLayout1.xml", slide_layout().as_bytes())?;
    put(&mut zip, "ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(&[
        ("rId1", "slideMaster", "../slideMasters/slideMaster1.xml"),
    ]).as_bytes())?;

    for (i, slide) in slides.iter().enumerate() {
        let i = i + 1;
        put(&mut zip, &format!("ppt/slides/slide{i}.xml"), slide_xml(slide).as_bytes())?;
        put(&mut zip, &format!("ppt/slides/_rels/slide{i}.xml.rels"), rels(&[
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("rId2", "image", &format!("../media/image{i}.png")),
            ("rId3", "image", &format!("../media/image{i}.svg")),
        ]).as_bytes())?;
        put(&mut zip, &format!("ppt/media/image{i}.png"), &slide.png)?;
        put(&mut zip, &format!("ppt/media/image{i}.svg"), slide.svg.as_bytes())?;
    }

    zip.finish()?;
    Ok(())
}
