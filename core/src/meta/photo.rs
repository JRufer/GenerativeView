//! What a photo editor says about a picture no generator made: the camera,
//! lens and exposure, when and where it was taken, its caption and keywords,
//! how the file is encoded, and every EXIF, IPTC and XMP tag in it.
//!
//! Read only for the picture being looked at, never while indexing. Only the
//! parts of the file that hold metadata are read, not the pixels.

use super::container::{boxes_of_jxl, inflate, read_some, read_vec, text_from, user_comment, Rd};
use super::GenInfo;
use exif::{Context, Exif, Field, In, Rational, Tag, Value};
use serde::Serialize;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// The most read of any one block (an ICC profile can run to megabytes).
const MAX_BLOCK: u64 = 16 * 1024 * 1024;
/// The longest value shown, in characters, and the most tags of one kind.
const MAX_VALUE: usize = 1000;
const MAX_TAGS: usize = 500;

/// Named values in the order to show them.
#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct Group {
    pub name: String,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct PhotoInfo {
    /// The exposure at a glance: shutter, aperture, ISO, focal length.
    pub shot: Vec<(String, String)>,
    /// Camera, Exposure, Date, Description, Location and Image, those with
    /// anything in them.
    pub groups: Vec<Group>,
    /// Every tag as the file has it, by where it is kept.
    pub tags: Vec<Group>,
    /// Whether the file carries any EXIF at all.
    pub exif: bool,
    /// Whether it is shown turned a quarter, so its width is its height.
    pub turned: bool,
}

/// The metadata blocks of a file and what its headers say of the pixels.
#[derive(Default)]
struct Blocks {
    format: String,
    color: String,
    bits: u32,
    /// Pixels per inch, across and down.
    ppi: Option<(f64, f64)>,
    srgb: bool,
    exif: Vec<u8>,
    xmp: Vec<u8>,
    iptc: Vec<u8>,
    icc: Vec<u8>,
}

/// What there is to say about the picture at `path`, whose size and texts
/// `info` has. None when it is not a picture or cannot be read.
pub fn read(path: &Path, info: &GenInfo) -> Option<PhotoInfo> {
    let blocks = read_blocks(path).ok().filter(|b| !b.format.is_empty())?;
    Some(describe(&blocks, info))
}

// ------------------------------------------------------------- the files

fn read_blocks(path: &Path) -> io::Result<Blocks> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut r = BufReader::with_capacity(16 * 1024, file);
    let mut head = [0u8; 64];
    let n = read_some(&mut r, &mut head)?;
    let head = &head[..n];
    let mut b = Blocks::default();
    // A file cut short keeps what was read before the cut.
    let _ = if head.starts_with(&[0xFF, 0xD8]) {
        jpeg(&mut r, &mut b)
    } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(&mut r, &mut b)
    } else if n >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        webp(&mut r, len, &mut b)
    } else if crate::jxl::is_jxl(head) {
        b.format = "JPEG XL".into();
        boxes_of_jxl(&mut r, len, &mut |kind, body| match kind {
            b"Exif" if body.len() > 4 => {
                // Four bytes say where in the box the TIFF stream starts.
                let skip = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize;
                b.exif = skip.checked_add(4).and_then(|at| body.get(at..)).unwrap_or_default().to_vec();
            }
            b"xml " => b.xmp = body,
            _ => {}
        })
    } else if head.starts_with(b"GIF8") {
        b.format = "GIF".into();
        b.color = "Indexed".into();
        b.bits = 8;
        Ok(())
    } else if head.starts_with(b"BM") && n >= 46 {
        b.format = "BMP".into();
        let le = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        (b.color, b.bits) = match le(28) & 0xFFFF {
            k @ (1 | 4 | 8) => ("Indexed".into(), k),
            16 => ("RGB".into(), 5),
            32 => ("RGB with alpha".into(), 8),
            _ => ("RGB".into(), 8),
        };
        b.ppi = per_metre(le(38), le(42));
        Ok(())
    } else {
        Ok(())
    };
    Ok(b)
}

fn per_metre(x: u32, y: u32) -> Option<(f64, f64)> {
    (x > 0 && y > 0).then(|| (f64::from(x) * 0.0254, f64::from(y) * 0.0254))
}

fn jpeg(r: &mut Rd, b: &mut Blocks) -> io::Result<()> {
    b.format = "JPEG".into();
    r.seek(SeekFrom::Start(2))?;
    // An ICC profile over 64 KB comes in numbered parts.
    let mut icc: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if r.read_exact(&mut byte).is_err() {
            break;
        }
        if byte[0] != 0xFF {
            continue;
        }
        while byte[0] == 0xFF {
            r.read_exact(&mut byte)?;
        }
        let marker = byte[0];
        match marker {
            0x00 | 0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => break,
            _ => {}
        }
        let mut size = [0u8; 2];
        if r.read_exact(&mut size).is_err() {
            break;
        }
        let Some(size) = u64::from(u16::from_be_bytes(size)).checked_sub(2) else { break };
        let wanted = matches!(marker, 0xE0..=0xE2 | 0xED) || (matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC));
        if !wanted {
            r.seek_relative(size as i64)?;
            continue;
        }
        let Ok(d) = read_vec(r, size) else { break };
        match marker {
            0xE0 if d.starts_with(b"JFIF\0") && d.len() >= 12 => {
                let (x, y) = (f64::from(u16::from_be_bytes([d[8], d[9]])), f64::from(u16::from_be_bytes([d[10], d[11]])));
                if x > 0.0 && y > 0.0 {
                    b.ppi = match d[7] {
                        1 => Some((x, y)),
                        2 => Some((x * 2.54, y * 2.54)),
                        _ => None,
                    };
                }
            }
            0xE1 if d.starts_with(b"Exif\0\0") && b.exif.is_empty() => b.exif = d[6..].to_vec(),
            0xE1 => {
                if let Some(x) = d.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
                    b.xmp = x.to_vec();
                }
            }
            0xE2 if d.starts_with(b"ICC_PROFILE\0") && d.len() > 14 => icc.push((d[12], d[14..].to_vec())),
            0xED => {
                if let Some(resources) = d.strip_prefix(b"Photoshop 3.0\0") {
                    b.iptc.extend(photoshop_iptc(resources).unwrap_or_default());
                }
            }
            0xC0..=0xCF if d.len() >= 6 => {
                if matches!(marker, 0xC2 | 0xC6 | 0xCA | 0xCE) {
                    b.format = "JPEG, progressive".into();
                }
                b.bits = d[0].into();
                b.color = match d[5] {
                    1 => "Grayscale".into(),
                    4 => "CMYK".into(),
                    _ => match (d.get(7), d.get(10)) {
                        // How finely color is kept next to brightness.
                        (Some(0x11), Some(0x11)) | (Some(0x22), Some(0x22)) => "RGB (4:4:4)".into(),
                        (Some(0x21), Some(0x11)) | (Some(0x22), Some(0x12)) => "RGB (4:2:2)".into(),
                        (Some(0x22), Some(0x11)) => "RGB (4:2:0)".into(),
                        (Some(0x12), Some(0x11)) => "RGB (4:4:0)".into(),
                        (Some(0x41), Some(0x11)) => "RGB (4:1:1)".into(),
                        _ => "RGB".into(),
                    },
                };
            }
            _ => {}
        }
    }
    icc.sort_by_key(|(n, _)| *n);
    b.icc = icc.into_iter().flat_map(|(_, d)| d).collect();
    Ok(())
}

/// The IPTC block among Photoshop's image resources.
fn photoshop_iptc(mut d: &[u8]) -> Option<Vec<u8>> {
    while d.len() >= 12 && d.starts_with(b"8BIM") {
        let id = u16::from_be_bytes([d[4], d[5]]);
        // The name, its length first, padded to an even size.
        let data = 6 + (usize::from(d[6]) + 2) / 2 * 2;
        let size = u32::from_be_bytes(d.get(data..data + 4)?.try_into().ok()?) as usize;
        let body = d.get(data + 4..(data + 4).checked_add(size)?)?;
        if id == 0x0404 {
            return Some(body.to_vec());
        }
        d = d.get(data + 4 + size + size % 2..)?;
    }
    None
}

fn png(r: &mut Rd, b: &mut Blocks) -> io::Result<()> {
    b.format = "PNG".into();
    r.seek(SeekFrom::Start(8))?;
    let mut h = [0u8; 8];
    while r.read_exact(&mut h).is_ok() {
        let size = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
        let kind = &h[4..8];
        if kind == b"IEND" {
            break;
        }
        if !matches!(kind, b"IHDR" | b"pHYs" | b"iCCP" | b"sRGB" | b"eXIf" | b"iTXt") || size > MAX_BLOCK {
            r.seek_relative(size as i64 + 4)?;
            continue;
        }
        let d = read_vec(r, size)?;
        r.seek_relative(4)?;
        match kind {
            b"IHDR" if d.len() >= 13 => {
                b.bits = d[8].into();
                b.color = match d[9] {
                    0 => "Grayscale",
                    3 => "Indexed",
                    4 => "Grayscale with alpha",
                    6 => "RGB with alpha",
                    _ => "RGB",
                }
                .into();
                if d[12] == 1 {
                    b.format = "PNG, interlaced".into();
                }
            }
            b"pHYs" if d.len() >= 9 && d[8] == 1 => {
                b.ppi = per_metre(u32::from_be_bytes([d[0], d[1], d[2], d[3]]), u32::from_be_bytes([d[4], d[5], d[6], d[7]]));
            }
            b"sRGB" => b.srgb = true,
            b"iCCP" => {
                // Its name, a zero, how it is packed, and the packed profile.
                let name = d.iter().position(|&c| c == 0).unwrap_or(d.len());
                b.icc = d.get(name + 2..).and_then(inflate).unwrap_or_default();
            }
            b"eXIf" => b.exif = d.strip_prefix(b"Exif\0\0").unwrap_or(&d).to_vec(),
            b"iTXt" if d.starts_with(b"XML:com.adobe.xmp\0") => {
                let mut texts = Vec::new();
                super::container::png_text(b"iTXt", &d, &mut texts);
                b.xmp = texts.pop().map(|(_, v)| v.into_bytes()).unwrap_or_default();
            }
            _ => {}
        }
    }
    Ok(())
}

fn webp(r: &mut Rd, len: u64, b: &mut Blocks) -> io::Result<()> {
    b.format = "WebP".into();
    b.color = "RGB".into();
    b.bits = 8;
    let mut at = 12u64;
    while at + 8 <= len {
        r.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 8];
        r.read_exact(&mut h)?;
        let size = u64::from(u32::from_le_bytes([h[4], h[5], h[6], h[7]]));
        match &h[..4] {
            b"VP8X" => {
                let mut flags = [0u8; 1];
                r.read_exact(&mut flags)?;
                if flags[0] & 0x10 != 0 {
                    b.color = "RGB with alpha".into();
                }
            }
            b"VP8 " => b.format = "WebP, lossy".into(),
            b"VP8L" => b.format = "WebP, lossless".into(),
            b"EXIF" if size <= MAX_BLOCK => {
                let d = read_vec(r, size)?;
                b.exif = d.strip_prefix(b"Exif\0\0").unwrap_or(&d).to_vec();
            }
            b"XMP " if size <= MAX_BLOCK => b.xmp = read_vec(r, size)?,
            b"ICCP" if size <= MAX_BLOCK => b.icc = read_vec(r, size)?,
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    Ok(())
}

// ------------------------------------------------------- what it all says

fn describe(b: &Blocks, info: &GenInfo) -> PhotoInfo {
    let exif = read_exif(&b.exif);
    let x = Values(exif.as_ref());
    let xmp = xmp_tags(&b.xmp);
    let iptc = iptc_tags(&b.iptc);
    let find = |tags: &[(String, String)], key: &str| tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    let xmp_of = |key: &str| find(&xmp, key);
    let iptc_of = |key: &str| find(&iptc, key);
    let text_of = |key: &str| info.raw.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| clip(v.trim())).filter(|v| !v.is_empty());

    let mut shot = Fields::default();
    let shutter = x.real(Tag::ExposureTime).or_else(|| x.real(Tag::ShutterSpeedValue).map(|v| (-v).exp2())).filter(|t| *t > 0.0);
    shot.add("Shutter", shutter.map(shutter_text));
    let aperture = x.real(Tag::FNumber).or_else(|| x.real(Tag::ApertureValue).map(|v| (v / 2.0).exp2())).filter(|f| *f > 0.0);
    shot.add("Aperture", aperture.map(|f| format!("f/{}", num(f, 1))));
    shot.add("ISO", x.uint(Tag::PhotographicSensitivity).or_else(|| x.uint(Tag::ISOSpeed)).filter(|v| *v > 0).map(|v| v.to_string()));
    shot.add("Focal length", x.real(Tag::FocalLength).filter(|f| *f > 0.0).map(|f| format!("{} mm", num(f, 1))));

    let mut camera = Fields::default();
    camera.add("Camera", camera_name(x.text(Tag::Make).or_else(|| xmp_of("tiff:Make")), x.text(Tag::Model).or_else(|| xmp_of("tiff:Model"))));
    camera.add(
        "Lens",
        x.text(Tag::LensModel).or_else(|| xmp_of("exifEX:LensModel")).or_else(|| xmp_of("aux:Lens")).or_else(|| x.lens_spec()),
    );
    camera.add("Camera serial", x.text(Tag::BodySerialNumber).or_else(|| xmp_of("aux:SerialNumber")));
    camera.add("Lens serial", x.text(Tag::LensSerialNumber).or_else(|| xmp_of("aux:LensSerialNumber")));
    camera.add("Owner", x.text(Tag::CameraOwnerName).or_else(|| xmp_of("aux:OwnerName")));

    let mut exposure = Fields::default();
    exposure.add("35 mm equivalent", x.uint(Tag::FocalLengthIn35mmFilm).filter(|v| *v > 0).map(|v| format!("{v} mm")));
    exposure.add("Exposure bias", x.real(Tag::ExposureBiasValue).map(|v| if v == 0.0 { "0 EV".into() } else { format!("{}{} EV", if v > 0.0 { "+" } else { "" }, num(v, 2)) }));
    exposure.add("Program", x.said(Tag::ExposureProgram, &[0]));
    exposure.add("Exposure mode", x.said(Tag::ExposureMode, &[]));
    exposure.add("Metering", x.said(Tag::MeteringMode, &[0]));
    exposure.add("Flash", x.uint(Tag::Flash).map(flash_text));
    exposure.add("White balance", x.said(Tag::WhiteBalance, &[]).map(|v| v.replace(" white balance", "")));
    exposure.add("Light source", x.said(Tag::LightSource, &[0]));
    exposure.add("Focus distance", x.real(Tag::SubjectDistance).filter(|d| *d > 0.0).map(|d| if d > 1e6 { "Infinity".into() } else { format!("{} m", num(d, 2)) }));
    exposure.add("Widest aperture", x.real(Tag::MaxApertureValue).filter(|v| *v > 0.0).map(|v| format!("f/{}", num((v / 2.0).exp2(), 1))));
    exposure.add("Digital zoom", x.real(Tag::DigitalZoomRatio).filter(|z| *z > 1.0).map(|z| format!("{}×", num(z, 2))));
    exposure.add("Brightness", x.real(Tag::BrightnessValue).map(|v| format!("{} EV", num(v, 2))));
    exposure.add("Scene", x.said(Tag::SceneCaptureType, &[0]));
    exposure.add("Contrast", x.said(Tag::Contrast, &[0]));
    exposure.add("Saturation", x.said(Tag::Saturation, &[0]));
    exposure.add("Sharpness", x.said(Tag::Sharpness, &[0]));

    let mut date = Fields::default();
    let taken = x.date(Tag::DateTimeOriginal, Tag::SubSecTimeOriginal, Tag::OffsetTimeOriginal).or_else(|| iso_date(xmp_of("exif:DateTimeOriginal").or_else(|| xmp_of("photoshop:DateCreated"))));
    let digitized = x.date(Tag::DateTimeDigitized, Tag::SubSecTimeDigitized, Tag::OffsetTimeDigitized);
    let edited = x.date(Tag::DateTime, Tag::SubSecTime, Tag::OffsetTime).or_else(|| iso_date(xmp_of("xmp:ModifyDate")));
    // Cameras write the same moment three times: say it once.
    let moment = |d: &Option<String>| d.as_ref().map(|d| d.chars().take(19).collect::<String>());
    date.add("Taken", taken.clone());
    if moment(&digitized) != moment(&taken) {
        date.add("Digitized", digitized);
    }
    if moment(&edited) != moment(&taken) {
        date.add("Edited", edited);
    }

    let mut about = Fields::default();
    about.add("Title", xmp_of("dc:title").or_else(|| iptc_of("ObjectName")).or_else(|| x.text(XP_TITLE)).or_else(|| text_of("Title")));
    about.add("Headline", xmp_of("photoshop:Headline").or_else(|| iptc_of("Headline")));
    let caption = xmp_of("dc:description").or_else(|| iptc_of("Caption-Abstract")).or_else(|| x.text(Tag::ImageDescription)).or_else(|| text_of("Description"));
    about.add("Caption", caption.clone());
    about.add("Comment", x.comment().or_else(|| x.text(XP_COMMENT)).or_else(|| text_of("Comment")).filter(|c| Some(c) != caption.as_ref()));
    about.add("Keywords", xmp_of("dc:subject").or_else(|| iptc_of("Keywords")).or_else(|| x.text(XP_KEYWORDS)));
    about.add("Rating in file", xmp_of("xmp:Rating").or_else(|| x.uint(RATING).map(|v| v.to_string())).filter(|r| r != "0"));
    about.add("Label", xmp_of("xmp:Label"));
    about.add("Creator", xmp_of("dc:creator").or_else(|| iptc_of("By-line")).or_else(|| x.text(Tag::Artist)).or_else(|| x.text(XP_AUTHOR)).or_else(|| text_of("Author")));
    about.add("Credit", xmp_of("photoshop:Credit").or_else(|| iptc_of("Credit")));
    about.add("Source", xmp_of("photoshop:Source").or_else(|| iptc_of("Source")));
    about.add("Copyright", xmp_of("dc:rights").or_else(|| iptc_of("CopyrightNotice")).or_else(|| x.text(Tag::Copyright)).or_else(|| text_of("Copyright")));
    about.add("Instructions", xmp_of("photoshop:Instructions").or_else(|| iptc_of("SpecialInstructions")));

    let mut place = Fields::default();
    let parts = [
        xmp_of("Iptc4xmpCore:Location").or_else(|| iptc_of("Sub-location")),
        xmp_of("photoshop:City").or_else(|| iptc_of("City")),
        xmp_of("photoshop:State").or_else(|| iptc_of("Province-State")),
        xmp_of("photoshop:Country").or_else(|| iptc_of("Country")),
    ];
    let named = parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
    place.add("Place", Some(named));
    place.add("Coordinates", x.coordinates());
    place.add(
        "Altitude",
        x.real(Tag::GPSAltitude).map(|m| format!("{} m {} sea level", num(m, 1), if x.uint(Tag::GPSAltitudeRef) == Some(1) { "below" } else { "above" })),
    );
    place.add("Facing", x.real(Tag::GPSImgDirection).map(|d| format!("{}° {}", num(d, 1), compass(d))));
    place.add("Accuracy", x.real(Tag::GPSHPositioningError).map(|m| format!("± {} m", num(m, 1))));

    let mut image = Fields::default();
    let orientation = x.uint(Tag::Orientation).unwrap_or(1);
    let turned = (5..=8).contains(&orientation);
    let (w, h) = if turned { (info.height, info.width) } else { (info.width, info.height) };
    if w > 0 && h > 0 {
        let mp = f64::from(w) * f64::from(h) / 1e6;
        image.add("Dimensions", Some(format!("{w} × {h} ({} MP)", num(mp, if mp < 10.0 { 2 } else { 1 }))));
    }
    image.add("Format", Some(b.format.clone()));
    image.add("Color", Some(b.color.clone()));
    image.add("Bit depth", (b.bits > 0).then(|| format!("{} bits per channel", b.bits)));
    let profile = icc_name(&b.icc).or_else(|| match (b.srgb, x.uint(Tag::ColorSpace), x.text(Tag::InteroperabilityIndex).as_deref()) {
        (true, ..) | (_, Some(1), _) => Some("sRGB".into()),
        (_, Some(2), _) | (_, _, Some("R03")) => Some("Adobe RGB".into()),
        _ => Some("None embedded".into()),
    });
    image.add("Color profile", profile);
    let unit = if x.uint(Tag::ResolutionUnit) == Some(3) { 2.54 } else { 1.0 };
    let ppi = match (x.real(Tag::XResolution), x.real(Tag::YResolution)) {
        (Some(a), Some(b)) if a > 0.0 && b > 0.0 && x.uint(Tag::ResolutionUnit) != Some(1) => Some((a * unit, b * unit)),
        _ => b.ppi,
    };
    image.add("Resolution", ppi.map(|(a, b)| if a.round() == b.round() { format!("{} ppi", a.round()) } else { format!("{} × {} ppi", a.round(), b.round()) }));
    image.add("Orientation", orientation_text(orientation).map(String::from));
    image.add("Software", x.text(Tag::Software).or_else(|| xmp_of("xmp:CreatorTool")).or_else(|| text_of("Software")));

    let mut tags = exif.as_ref().map(exif_tags).unwrap_or_default();
    for (name, fields) in [("IPTC", iptc), ("XMP", xmp)] {
        if !fields.is_empty() {
            tags.push(Group { name: name.into(), fields });
        }
    }
    let groups = [("Camera", camera), ("Exposure", exposure), ("Date", date), ("Description", about), ("Location", place), ("Image", image)];
    PhotoInfo {
        shot: shot.0,
        groups: groups.into_iter().filter(|(_, f)| !f.0.is_empty()).map(|(name, f)| Group { name: name.into(), fields: f.0 }).collect(),
        tags,
        exif: exif.is_some_and(|e| e.fields().len() > 0),
        turned,
    }
}

#[derive(Default)]
struct Fields(Vec<(String, String)>);

impl Fields {
    fn add(&mut self, name: &str, value: Option<String>) {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            self.0.push((name.into(), v));
        }
    }
}

/// `v` with at most `places` decimals, and no trailing zeros.
fn num(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}

/// `1/250 s`, `0.3 s`, `2.5 s`.
fn shutter_text(t: f64) -> String {
    let over = 1.0 / t;
    if t >= 1.0 || (t > 0.25 && (over - over.round()).abs() > 0.1) {
        format!("{} s", num(t, 1))
    } else {
        format!("1/{} s", over.round())
    }
}

fn flash_text(v: u32) -> String {
    if v & 0x20 != 0 {
        return "No flash".into();
    }
    let mut s = String::from(if v & 1 != 0 { "Fired" } else { "Did not fire" });
    s.push_str(match v >> 3 & 3 {
        1 => ", forced on",
        2 => ", forced off",
        3 => ", auto",
        _ => "",
    });
    if v & 6 == 6 {
        s.push_str(", return light seen");
    }
    if v & 0x40 != 0 {
        s.push_str(", red-eye reduction");
    }
    s
}

fn orientation_text(v: u32) -> Option<&'static str> {
    Some(match v {
        2 => "Mirrored",
        3 => "Rotated 180°",
        4 => "Mirrored, rotated 180°",
        5 => "Mirrored, rotated 90° left",
        6 => "Rotated 90° right",
        7 => "Mirrored, rotated 90° right",
        8 => "Rotated 90° left",
        _ => return None,
    })
}

fn compass(degrees: f64) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    POINTS[(degrees.rem_euclid(360.0) / 45.0).round() as usize % 8]
}

/// Maker and model as one name, the maker said once: many cameras repeat it
/// in the model ("Canon", "Canon EOS R5").
fn camera_name(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) => {
            let first = make.split_whitespace().next().unwrap_or("").to_lowercase();
            Some(if model.to_lowercase().starts_with(&first) { model } else { format!("{make} {model}") })
        }
        (make, model) => model.or(make),
    }
}

/// `2024-05-03T14:22:10+02:00` as `2024-05-03 14:22:10 +02:00`.
fn iso_date(date: Option<String>) -> Option<String> {
    let d = date?;
    let Some((day, time)) = d.split_once('T') else { return Some(d) };
    Some(match time.find(['+', '-', 'Z']) {
        Some(zone) => format!("{day} {} {}", &time[..zone], &time[zone..]),
        None => format!("{day} {time}"),
    })
}

/// Control characters out, and cut where it gets too long to show.
fn clip(s: &str) -> String {
    let clean: String = s.chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_VALUE + 1).collect();
    if clean.chars().count() > MAX_VALUE {
        let mut cut: String = clean.chars().take(MAX_VALUE).collect();
        cut.push('…');
        return cut;
    }
    clean
}

// ------------------------------------------------------------------ EXIF

// Tags Windows and others write that the standard does not name.
const RATING: Tag = Tag(Context::Tiff, 0x4746);
const XP_TITLE: Tag = Tag(Context::Tiff, 0x9c9b);
const XP_COMMENT: Tag = Tag(Context::Tiff, 0x9c9c);
const XP_AUTHOR: Tag = Tag(Context::Tiff, 0x9c9d);
const XP_KEYWORDS: Tag = Tag(Context::Tiff, 0x9c9e);
const XP_SUBJECT: Tag = Tag(Context::Tiff, 0x9c9f);

fn read_exif(tiff: &[u8]) -> Option<Exif> {
    if tiff.is_empty() {
        return None;
    }
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    // Damaged in places (an editor that moved things, say): what can be read.
    reader.read_raw(tiff.to_vec()).or_else(|e| e.distill_partial_result(|_| {})).ok()
}

/// The main picture's values (not those of the thumbnail inside the file).
struct Values<'a>(Option<&'a Exif>);

impl Values<'_> {
    fn field(&self, tag: Tag) -> Option<&Field> {
        self.0?.get_field(tag, In::PRIMARY)
    }

    fn text(&self, tag: Tag) -> Option<String> {
        field_text(&self.field(tag)?.value, tag).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    fn uint(&self, tag: Tag) -> Option<u32> {
        self.field(tag)?.value.get_uint(0)
    }

    fn real(&self, tag: Tag) -> Option<f64> {
        let v = match &self.field(tag)?.value {
            Value::Rational(v) => v.first()?.to_f64(),
            Value::SRational(v) => v.first()?.to_f64(),
            Value::Float(v) => f64::from(*v.first()?),
            Value::Double(v) => *v.first()?,
            v => f64::from(v.get_uint(0)?),
        };
        v.is_finite().then_some(v)
    }

    /// An enumerated value in words, unless it is one of `dull`.
    fn said(&self, tag: Tag, dull: &[u32]) -> Option<String> {
        let f = self.field(tag)?;
        let v = f.value.get_uint(0)?;
        let words = f.display_value().to_string();
        // Beyond the standard: only the number, with nothing to say.
        (!dull.contains(&v) && !words.starts_with('[')).then(|| capital(&words))
    }

    fn comment(&self) -> Option<String> {
        let Value::Undefined(bytes, _) = &self.field(Tag::UserComment)?.value else { return None };
        let s = clip(user_comment(bytes, self.0?.little_endian()).trim());
        (!s.is_empty()).then_some(s)
    }

    fn date(&self, tag: Tag, sub: Tag, offset: Tag) -> Option<String> {
        let raw = self.text(tag)?;
        let mut d = exif::DateTime::from_ascii(raw.as_bytes()).ok().filter(|d| d.year > 0)?.to_string();
        if let Some(sub) = self.text(sub).filter(|s| s.bytes().all(|b| b.is_ascii_digit()) && s.bytes().any(|b| b != b'0')) {
            d = format!("{d}.{sub}");
        }
        match self.text(offset) {
            Some(zone) => Some(format!("{d} {zone}")),
            None => Some(d),
        }
    }

    /// `24–70 mm f/2.8`, for a lens that gives its range but no name.
    fn lens_spec(&self) -> Option<String> {
        let Value::Rational(v) = &self.field(Tag::LensSpecification)?.value else { return None };
        let [near, far, wide, tele] = <[Rational; 4]>::try_from(v.get(..4)?).ok()?.map(|r| r.to_f64());
        let span = |a: f64, b: f64| if !b.is_finite() || a == b { num(a, 1) } else { format!("{}–{}", num(a, 1), num(b, 1)) };
        if !(near.is_finite() && near > 0.0) {
            return None;
        }
        let mut s = format!("{} mm", span(near, far));
        if wide.is_finite() && wide > 0.0 {
            s.push_str(&format!(" f/{}", span(wide, tele)));
        }
        Some(s)
    }

    /// Decimal degrees, as maps take them.
    fn coordinates(&self) -> Option<String> {
        let one = |tag: Tag, reference: Tag, negative: char| -> Option<f64> {
            let Value::Rational(v) = &self.field(tag)?.value else { return None };
            let part = |i: usize| v.get(i).map(|r| r.to_f64()).filter(|x| x.is_finite());
            let d = part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
            let flip = self.text(reference).is_some_and(|r| r.to_ascii_uppercase().starts_with(negative));
            Some(if flip { -d } else { d })
        };
        let lat = one(Tag::GPSLatitude, Tag::GPSLatitudeRef, 'S')?;
        let lon = one(Tag::GPSLongitude, Tag::GPSLongitudeRef, 'W')?;
        // Exactly nowhere is a camera that had no fix.
        if (lat == 0.0 && lon == 0.0) || lat.abs() > 90.0 || lon.abs() > 180.0 {
            return None;
        }
        Some(format!("{lat:.6}, {lon:.6}"))
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A value that is text, as text.
fn field_text(value: &Value, tag: Tag) -> Option<String> {
    match value {
        Value::Ascii(parts) => Some(parts.iter().map(|p| text_from(p)).filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("; ")),
        Value::Byte(b) if matches!(tag, XP_TITLE | XP_COMMENT | XP_AUTHOR | XP_KEYWORDS | XP_SUBJECT) => {
            let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&units).trim_end_matches('\0').to_string())
        }
        _ => None,
    }
    .map(|s| clip(&s))
}

fn tag_name(tag: Tag) -> String {
    if tag.description().is_some() {
        return tag.to_string();
    }
    match tag {
        RATING => "Rating".into(),
        XP_TITLE => "XPTitle".into(),
        XP_COMMENT => "XPComment".into(),
        XP_AUTHOR => "XPAuthor".into(),
        XP_KEYWORDS => "XPKeywords".into(),
        XP_SUBJECT => "XPSubject".into(),
        Tag(Context::Tiff, 0x000b) => "ProcessingSoftware".into(),
        Tag(Context::Tiff, 0x013c) => "HostComputer".into(),
        Tag(Context::Tiff, 0x4749) => "RatingPercent".into(),
        Tag(Context::Tiff, 0xc4a5) => "PrintImageMatching".into(),
        Tag(_, n) => format!("0x{n:04x}"),
    }
}

fn tag_value(f: &Field, exif: &Exif) -> String {
    if let Some(s) = field_text(&f.value, f.tag) {
        return s;
    }
    if let (Tag::UserComment, Value::Undefined(b, _)) = (f.tag, &f.value) {
        return clip(user_comment(b, exif.little_endian()).trim());
    }
    if let (Tag::Orientation, Some(v @ 1..=8)) = (f.tag, f.value.get_uint(0)) {
        return orientation_text(v).unwrap_or("Normal").into();
    }
    let size = match &f.value {
        Value::Undefined(b, _) | Value::Byte(b) => b.len(),
        _ => 0,
    };
    // The maker's own notes and the like: nothing to read in them.
    if size > 64 || f.tag == Tag::MakerNote {
        return format!("{size} bytes");
    }
    clip(&short_fractions(&f.display_value().with_unit(exif).to_string()))
}

/// Numbers cut to four decimals: a third is stored as 1/3, and prints as
/// sixteen of them.
fn short_fractions(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut decimals = None;
    for c in s.chars() {
        decimals = match decimals {
            _ if c == '.' => Some(0),
            Some(n) if c.is_ascii_digit() => Some(n + 1),
            _ => None,
        };
        if decimals.is_none_or(|n| n <= 4) {
            out.push(c);
        }
    }
    out
}

fn exif_tags(exif: &Exif) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for f in exif.fields() {
        let name = match (f.ifd_num, f.tag.context()) {
            (In::PRIMARY, Context::Tiff) => "EXIF: image",
            (In::PRIMARY, Context::Exif) => "EXIF: camera",
            (In::PRIMARY, Context::Gps) => "EXIF: GPS",
            (In::PRIMARY, _) => "EXIF: interoperability",
            _ => "EXIF: thumbnail",
        };
        let at = groups.iter().position(|g| g.name == name).unwrap_or_else(|| {
            groups.push(Group { name: name.into(), fields: Vec::new() });
            groups.len() - 1
        });
        let value = tag_value(f, exif);
        if !value.trim().is_empty() && groups[at].fields.len() < MAX_TAGS {
            groups[at].fields.push((tag_name(f.tag), value));
        }
    }
    groups.retain(|g| !g.fields.is_empty());
    groups
}

// ------------------------------------------------------------------ IPTC

/// The editorial record: captions, keywords, credits and places.
fn iptc_tags(mut d: &[u8]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    while d.len() >= 5 && d[0] == 0x1C {
        let (record, set) = (d[1], d[2]);
        let size = usize::from(u16::from_be_bytes([d[3], d[4]]));
        // A set top bit is a size too big for any text.
        let Some(body) = d.get(5..5 + size).filter(|_| size < 0x8000) else { break };
        d = &d[5 + size..];
        if record != 2 {
            continue;
        }
        let name = match set {
            5 => "ObjectName",
            10 => "Urgency",
            15 => "Category",
            20 => "SupplementalCategories",
            25 => "Keywords",
            40 => "SpecialInstructions",
            55 => "DateCreated",
            60 => "TimeCreated",
            62 => "DigitalCreationDate",
            63 => "DigitalCreationTime",
            65 => "OriginatingProgram",
            70 => "ProgramVersion",
            80 => "By-line",
            85 => "By-lineTitle",
            90 => "City",
            92 => "Sub-location",
            95 => "Province-State",
            100 => "CountryCode",
            101 => "Country",
            103 => "OriginalTransmissionReference",
            105 => "Headline",
            110 => "Credit",
            115 => "Source",
            116 => "CopyrightNotice",
            118 => "Contact",
            120 => "Caption-Abstract",
            122 => "Writer-Editor",
            _ => continue,
        };
        let value = clip(text_from(body).trim());
        if value.is_empty() {
            continue;
        }
        // Said once for each keyword, creator or category.
        match out.iter_mut().find(|(k, _)| k == name) {
            Some((_, v)) if v.len() < MAX_VALUE * 4 => {
                v.push_str(", ");
                v.push_str(&value);
            }
            Some(_) => {}
            None => out.push((name.into(), value)),
        }
    }
    out
}

// ------------------------------------------------------------------- XMP

/// Every property of an XMP packet, as `dc:title`, with those inside others
/// as `xmpMM:DerivedFrom/stRef:documentID`.
fn xmp_tags(packet: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(packet);
    let text = text.trim_matches(|c: char| c == '\0' || c == '\u{feff}' || c.is_whitespace());
    let options = roxmltree::ParsingOptions { nodes_limit: 50_000, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else { return Vec::new() };
    let mut out = Vec::new();
    let Some(rdf) = doc.descendants().find(|n| n.tag_name().name() == "RDF") else { return out };
    for d in rdf.children().filter(|n| n.tag_name().name() == "Description") {
        xmp_properties(d, "", 0, &mut out);
    }
    out
}

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

fn xmp_properties(node: roxmltree::Node, path: &str, depth: usize, out: &mut Vec<(String, String)>) {
    // `prefix:name`, as the packet itself calls it.
    let named = |ns: Option<&str>, name: &str| match ns.and_then(|ns| node.lookup_prefix(ns)) {
        Some(prefix) => format!("{path}{prefix}:{name}"),
        None => format!("{path}{name}"),
    };
    let add = |out: &mut Vec<(String, String)>, name: String, value: &str| {
        let value = clip(value.trim());
        if !value.is_empty() && out.len() < MAX_TAGS {
            out.push((name, value));
        }
    };
    for a in node.attributes() {
        if !matches!(a.namespace(), Some(RDF | "http://www.w3.org/XML/1998/namespace")) {
            add(out, named(a.namespace(), a.name()), a.value());
        }
    }
    for p in node.children().filter(|n| n.is_element()) {
        let ns = p.tag_name().namespace();
        // Declared on the element itself, as some writers do.
        let name = match ns.and_then(|ns| p.lookup_prefix(ns)) {
            Some(prefix) => format!("{path}{prefix}:{}", p.tag_name().name()),
            None => named(ns, p.tag_name().name()),
        };
        let nests = |n: roxmltree::Node| n.children().any(|c| c.is_element()) || n.attributes().any(|a| !matches!(a.namespace(), Some(RDF | "http://www.w3.org/XML/1998/namespace")));
        let list = p.children().find(|n| n.tag_name().namespace() == Some(RDF) && matches!(n.tag_name().name(), "Alt" | "Bag" | "Seq"));
        if let Some(list) = list {
            let items: Vec<_> = list.children().filter(|n| n.is_element()).collect();
            if list.tag_name().name() == "Alt" && !items.iter().any(|n| nests(*n)) {
                // The same words in several languages: the default first.
                let pick = items.iter().find(|n| n.attributes().any(|a| a.name() == "lang" && a.value() == "x-default")).or(items.first());
                add(out, name, pick.and_then(|n| n.text()).unwrap_or(""));
            } else if !items.iter().any(|n| nests(*n)) {
                add(out, name, &items.iter().filter_map(|n| n.text()).map(str::trim).collect::<Vec<_>>().join(", "));
            } else if depth < 4 {
                for (i, item) in items.into_iter().enumerate() {
                    xmp_properties(described(item), &format!("{name}[{}]/", i + 1), depth + 1, out);
                }
            }
        } else if !nests(p) {
            add(out, name, p.text().unwrap_or(""));
        } else if depth < 4 {
            xmp_properties(described(p), &format!("{name}/"), depth + 1, out);
        }
    }
}

/// Where a structure's own properties are: in a Description inside it, or on
/// the element itself.
fn described<'a, 'i>(n: roxmltree::Node<'a, 'i>) -> roxmltree::Node<'a, 'i> {
    n.children().find(|c| c.tag_name().namespace() == Some(RDF) && c.tag_name().name() == "Description").unwrap_or(n)
}

// ------------------------------------------------------------------- ICC

/// What a color profile calls itself.
fn icc_name(icc: &[u8]) -> Option<String> {
    let be = |at: usize| icc.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let count = be(128)?.min(200);
    let entry = (0..count).map(|i| 132 + i * 12).find(|at| icc.get(*at..at + 4) == Some(b"desc"))?;
    let (at, size) = (be(entry + 4)?, be(entry + 8)?);
    let d = icc.get(at..at.checked_add(size)?)?;
    let name = if d.starts_with(b"mluc") {
        let long = |at: usize| d.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let (len, at) = (long(20)?, long(24)?);
        let units: Vec<u16> = d.get(at..at.checked_add(len)?)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        let len = d.get(8..12).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)?;
        text_from(d.get(12..12usize.checked_add(len)?)?)
    };
    let name = clip(name.trim_matches(|c: char| c == '\0' || c.is_whitespace()));
    (!name.is_empty()).then_some(name)
}
