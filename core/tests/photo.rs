//! What the metadata panel says of pictures no generator made.

mod common;
use common::*;
use gvcore::meta::photo::PhotoInfo;
use gvcore::meta::{extract, extract_shown};
use std::path::Path;

const PHOTO: &[u8] = include_bytes!("fixtures/photo.jpg");

fn value<'a>(p: &'a PhotoInfo, group: &str, key: &str) -> Option<&'a str> {
    let g = p.groups.iter().chain(&p.tags).find(|g| g.name == group)?;
    g.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn shown(name: &str, bytes: &[u8]) -> gvcore::meta::GenInfo {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    extract_shown(&path)
}

fn at(bytes: &[u8], what: &[u8]) -> usize {
    bytes.windows(what.len()).position(|w| w == what).unwrap()
}

#[test]
fn a_camera_photo() {
    let info = shown("photo.jpg", PHOTO);
    assert_eq!(info.source, "");
    let p = info.photo.unwrap();
    assert!(p.exif && !p.turned);
    let shot: Vec<_> = p.shot.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(shot, [("Shutter", "1/250 s"), ("Aperture", "f/2.8"), ("ISO", "400"), ("Focal length", "50 mm")]);
    let names: Vec<_> = p.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Camera", "Exposure", "Date", "Description", "Location", "Image"]);
    for (group, key, want) in [
        ("Camera", "Camera", "Halden M50"),
        ("Camera", "Lens", "Halden 24-70mm F2.8 S"),
        ("Exposure", "35 mm equivalent", "75 mm"),
        ("Exposure", "Exposure bias", "-0.33 EV"),
        ("Exposure", "Program", "Aperture priority"),
        ("Exposure", "Flash", "Did not fire, forced off"),
        ("Date", "Taken", "2026-05-03 19:42:07.37 +02:00"),
        ("Date", "Edited", "2026-05-04 09:12:40"),
        ("Description", "Title", "Last light"),
        ("Description", "Caption", "The range from the lake road."),
        ("Description", "Keywords", "mountains, dusk"),
        ("Description", "Copyright", "Sam Field 2026"),
        ("Location", "Place", "Queenstown, New Zealand"),
        ("Location", "Coordinates", "-45.031217, 168.662533"),
        ("Image", "Dimensions", "960 × 640 (0.61 MP)"),
        ("Image", "Color", "RGB (4:2:0)"),
        ("Image", "Color profile", "sRGB built-in"),
        ("Image", "Resolution", "300 ppi"),
        ("EXIF: camera", "MakerNote", "200 bytes"),
        ("EXIF: camera", "ExposureBiasValue", "-0.3333 EV"),
        ("IPTC", "City", "Queenstown"),
        ("XMP", "xmpMM:History[1]/stEvt:action", "saved"),
    ] {
        assert_eq!(value(&p, group, key), Some(want), "{group} / {key}");
    }
}

#[test]
fn taken_upright() {
    // The orientation tag, big endian: 0112, SHORT, one of them, 1.
    let mut turned = PHOTO.to_vec();
    let tag = at(&turned, &[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 1]);
    turned[tag + 9] = 6;
    let info = shown("photo.jpg", &turned);
    assert_eq!((info.width, info.height), (640, 960));
    let p = info.photo.unwrap();
    assert_eq!(value(&p, "Image", "Dimensions"), Some("640 × 960 (0.61 MP)"));
    assert_eq!(value(&p, "Image", "Orientation"), Some("Rotated 90° right"));
}

#[test]
fn pictures_without_a_camera_and_generated_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("screenshot.png");
    write_png(&path, 1, &[("Software", "Screenshot tool")]);
    let p = extract_shown(&path).photo.unwrap();
    assert!(!p.exif && p.shot.is_empty() && p.tags.is_empty());
    assert_eq!(p.groups.len(), 1);
    assert_eq!(value(&p, "Image", "Format"), Some("PNG"));
    assert_eq!(value(&p, "Image", "Software"), Some("Screenshot tool"));
    // Indexing does not look.
    assert!(extract(&path).photo.is_none());

    write_png(&path, 1, &[("parameters", A1111_TEXT)]);
    let made = extract_shown(&path);
    assert_eq!(made.source, "a1111");
    assert!(made.photo.is_none());
    // What is not a picture has nothing to say.
    assert!(extract_shown(Path::new("/nowhere/at/all.jpg")).photo.is_none());
    assert!(shown("broken.jpg", b"not a picture").photo.is_none());
}

/// The photo's EXIF as it sits in a PNG, a WebP and a JPEG XL.
#[test]
fn other_containers() {
    let exif = at(PHOTO, b"Exif\0\0") + 6;
    let len = u16::from_be_bytes([PHOTO[exif - 8], PHOTO[exif - 7]]) as usize - 8;
    let tiff = &PHOTO[exif..exif + len];

    let mut webp = b"RIFF\0\0\0\0WEBPEXIF".to_vec();
    webp.extend_from_slice(&(len as u32).to_le_bytes());
    webp.extend_from_slice(tiff);

    let mut jxl = b"\0\0\0\x0cJXL \r\n\x87\n".to_vec();
    jxl.extend_from_slice(&(len as u32 + 12).to_be_bytes());
    jxl.extend_from_slice(b"Exif\0\0\0\0");
    jxl.extend_from_slice(tiff);

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&(len as u32).to_be_bytes());
    png.extend_from_slice(b"eXIf");
    png.extend_from_slice(tiff);
    png.extend_from_slice(&[0; 4]);

    for (name, bytes) in [("a.webp", webp), ("a.jxl", jxl), ("a.png", png)] {
        let p = shown(name, &bytes).photo.unwrap();
        assert_eq!(value(&p, "Camera", "Camera"), Some("Halden M50"), "{name}");
        assert_eq!(p.shot.len(), 4, "{name}");
    }
}

/// Files cut short or with bytes changed, as downloads and bad cards leave
/// them, say what they can and never stop the app.
#[test]
fn damaged_files() {
    let header = at(PHOTO, &[0xFF, 0xDA]);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("photo.jpg");
    for cut in (2..header).step_by(37) {
        std::fs::write(&path, &PHOTO[..cut]).unwrap();
        extract_shown(&path);
    }
    let mut seed = 7u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    for _ in 0..3000 {
        let mut bytes = PHOTO[..header].to_vec();
        for _ in 0..4 {
            let i = random() as usize % header;
            bytes[i] = random() as u8;
        }
        std::fs::write(&path, &bytes).unwrap();
        extract_shown(&path);
    }

    // XMP nested far deeper than any real one.
    let deep = format!("http://ns.adobe.com/xap/1.0/\0{}", "<a>".repeat(20_000));
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE1];
    bytes.extend_from_slice(&(deep.len() as u16 + 2).to_be_bytes());
    bytes.extend_from_slice(deep.as_bytes());
    std::fs::write(&path, &bytes).unwrap();
    extract_shown(&path);
}
