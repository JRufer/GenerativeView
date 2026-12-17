//! Generation-metadata extraction.
//!
//! Two layers:
//!  * `container` pulls dimensions and raw text blobs out of the file format
//!    (PNG text chunks, EXIF in JPEG/WebP, tags in MP4/WebM) without decoding
//!    any pixels.
//!  * the per-tool parsers (`comfy`, `a1111`, `invoke`) turn those blobs into
//!    one normalised [`GenInfo`].

pub mod a1111;
pub mod comfy;
pub mod container;
pub mod invoke;
mod novelai;
pub mod photo;
mod stealth;
mod json;

use serde::Serialize;
use std::path::Path;

pub use container::{read_raw, RawMeta};

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct ModelRef {
    /// checkpoint, unet, vae, clip, controlnet, upscaler, refiner, ...
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct Lora {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight_clip: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

/// One character of a NovelAI V4+ prompt: its own caption, and where in
/// the picture it stands (0..1 across and down) when that was set.
#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct Character {
    pub prompt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub negative: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

/// One node of a ComfyUI graph, flattened for display.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Node {
    pub id: String,
    pub class: String,
    pub title: String,
    /// (input name, value). Links are rendered as "→ Title #id".
    pub inputs: Vec<(String, String)>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct GenInfo {
    /// comfyui | invokeai | a1111 | novelai | swarmui | fooocus | "" (none found)
    pub source: String,
    pub prompt: String,
    pub negative: String,
    pub seed: String,
    /// Main model (checkpoint / diffusion model) name.
    pub model: String,
    pub models: Vec<ModelRef>,
    pub loras: Vec<Lora>,
    /// Everything else worth showing, in display order: Steps, CFG, Sampler...
    pub params: Vec<(String, String)>,
    /// ComfyUI graph, one entry per node.
    pub nodes: Vec<Node>,
    /// NovelAI V4+: each character's own prompt, beside the base [prompt].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub characters: Vec<Character>,
    /// The prompt and negative as other programs' servers read them, where
    /// the maker's own syntax differs (NovelAI's emphasis and characters).
    /// Empty when [prompt] and [negative] serve as they are.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server_prompt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server_negative: String,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    /// Raw text blobs exactly as stored in the file (workflow JSON etc.).
    pub raw: Vec<(String, String)>,
    /// For a picture no generator made: what a photo editor says of it.
    /// Only [`extract_shown`] fills it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo: Option<photo::PhotoInfo>,
    /// Additional searchable text that is not shown as a field of its own.
    #[serde(skip)]
    pub extra: String,
}

impl GenInfo {
    pub fn param(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if value.is_empty() {
            return;
        }
        if let Some(p) = self.params.iter_mut().find(|p| p.0 == key) {
            p.1 = value;
        } else {
            self.params.push((key.to_string(), value));
        }
    }

    pub fn add_model(&mut self, kind: &str, name: &str, hash: &str) {
        let name = name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("none") {
            return;
        }
        if let Some(m) = self.models.iter_mut().find(|m| m.name == name && m.kind == kind) {
            if m.hash.is_empty() {
                m.hash = hash.to_string();
            }
            return;
        }
        self.models.push(ModelRef { kind: kind.into(), name: name.into(), hash: hash.into() });
    }

    pub fn add_lora(&mut self, name: &str, weight: Option<f64>, weight_clip: Option<f64>) {
        let name = name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("none") {
            return;
        }
        if let Some(l) = self.loras.iter_mut().find(|l| l.name == name) {
            if l.weight.is_none() {
                l.weight = weight;
            }
            if l.weight_clip.is_none() {
                l.weight_clip = weight_clip;
            }
            return;
        }
        self.loras.push(Lora { name: name.into(), weight, weight_clip, hash: String::new() });
    }

    /// The prompt with every character's caption after it: what search,
    /// audience ratings and prompt checks read.
    pub fn whole_prompt(&self) -> std::borrow::Cow<'_, str> {
        if self.characters.is_empty() {
            return std::borrow::Cow::Borrowed(&self.prompt);
        }
        let mut s = self.prompt.clone();
        for c in &self.characters {
            if !c.prompt.is_empty() {
                s.push('\n');
                s.push_str(&c.prompt);
            }
        }
        std::borrow::Cow::Owned(s)
    }

    /// The prompt to send to another program's server: [server_prompt]
    /// where the maker's syntax needed converting, else the prompt itself.
    pub fn prompt_for_server(&self) -> &str {
        if self.server_prompt.is_empty() { &self.prompt } else { &self.server_prompt }
    }

    /// The same for the negative prompt.
    pub fn whole_negative(&self) -> std::borrow::Cow<'_, str> {
        if self.characters.iter().all(|c| c.negative.is_empty()) {
            return std::borrow::Cow::Borrowed(&self.negative);
        }
        let mut s = self.negative.clone();
        for c in &self.characters {
            if !c.negative.is_empty() {
                s.push('\n');
                s.push_str(&c.negative);
            }
        }
        std::borrow::Cow::Owned(s)
    }

    /// Space-joined model names, for the search index.
    pub fn models_text(&self) -> String {
        let mut s = String::new();
        if !self.model.is_empty() {
            s.push_str(&self.model);
        }
        for m in &self.models {
            if m.name != self.model {
                if !s.is_empty() {
                    s.push('\n');
                }
                s.push_str(&m.name);
            }
        }
        s
    }

    pub fn loras_text(&self) -> String {
        self.loras.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join("\n")
    }

    /// Everything else that should be findable by search.
    pub fn extra_text(&self) -> String {
        let mut s = String::new();
        if !self.source.is_empty() {
            s.push_str(&self.source);
            s.push('\n');
        }
        if !self.seed.is_empty() {
            s.push_str(&self.seed);
            s.push('\n');
        }
        for (k, v) in &self.params {
            s.push_str(k);
            s.push_str(": ");
            s.push_str(v);
            s.push('\n');
        }
        s.push_str(&self.extra);
        s
    }

    /// What this image was made with, as the index stores it: one line per
    /// model, LoRA and setting worth counting or filtering by exactly.
    ///
    /// ```text
    /// \n kind \t lower-cased value \t value as written \t role \n ...
    /// ```
    ///
    /// Kinds: `model` (the main one), `aux` (every other model, with what it
    /// was used as for a role), `lora`, `sampler`, `scheduler`, `steps`,
    /// `cfg`, `size` and `source`.
    pub fn facets_text(&self) -> String {
        let mut out = String::from("\n");
        let mut add = |kind: &str, value: &str, role: &str| {
            let value = facet_value(kind, value);
            if value.is_empty() {
                return;
            }
            let line = format!("{kind}\t{}\t{value}\t{role}\n", value.to_lowercase());
            // Listed twice (two LoRA loaders, say) still counts once.
            if !out.contains(&format!("\n{line}")) {
                out.push_str(&line);
            }
        };
        add("model", &self.model, "");
        for m in &self.models {
            if m.name != self.model {
                add("aux", &m.name, &m.kind);
            }
        }
        for l in &self.loras {
            add("lora", &l.name, "");
        }
        // Each LoRA at the strength it was used at, as `name@0.8`: what
        // What Works counts, and `loraweight:` searches.
        for l in &self.loras {
            if let Some(w) = l.weight.filter(|w| w.is_finite()) {
                add("loraw", &format!("{}@{}", l.name, (w * 100.0).round() / 100.0), "");
            }
        }
        for (key, value) in &self.params {
            let kind = match key.to_ascii_lowercase().as_str() {
                "sampler" => "sampler",
                "scheduler" => "scheduler",
                "steps" => "steps",
                "cfg" | "cfg scale" => "cfg",
                _ => continue,
            };
            add(kind, value, "");
        }
        if self.width > 0 && self.height > 0 {
            add("size", &format!("{}x{}", self.width, self.height), "");
        }
        add("source", &self.source, "");
        out
    }

    fn finish(&mut self) {
        if self.model.is_empty() {
            let pick = ["checkpoint", "unet", "model"]
                .iter()
                .find_map(|k| self.models.iter().find(|m| m.kind == *k));
            if let Some(m) = pick {
                self.model = m.name.clone();
            }
        }
        // Main model first, then the supporting cast.
        let rank = |kind: &str| match kind {
            "checkpoint" => 0,
            "unet" | "model" => 1,
            "refiner" => 2,
            "vae" => 3,
            "clip" => 4,
            _ => 5,
        };
        self.models.sort_by_key(|m| rank(&m.kind));
        self.prompt = self.prompt.trim().to_string();
        self.negative = self.negative.trim().to_string();
    }
}

/// A facet value as it is stored and compared: on one line, single-spaced,
/// free of the quote character the search box uses for phrases, and with
/// numbers written one way (`7.0` and `7` are the same CFG).
pub fn facet_value(kind: &str, value: &str) -> String {
    let mut clean = value.split_whitespace().collect::<Vec<_>>().join(" ");
    clean.retain(|c| c != '"');
    match kind {
        "steps" | "cfg" => match clean.parse::<f64>() {
            Ok(n) if n.is_finite() => format!("{n}"),
            _ => clean,
        },
        "size" => clean.replace(['×', '*', 'X'], "x").replace(' ', ""),
        _ => clean,
    }
}

/// Turn raw container text into normalised generation info.
pub fn parse(raw: RawMeta) -> GenInfo {
    let mut info = GenInfo {
        width: raw.width,
        height: raw.height,
        duration_ms: raw.duration_ms,
        ..Default::default()
    };
    let mut texts = raw.texts;
    // NovelAI's Comment JSON has a `prompt` too: not one to lift out.
    let novelai = novelai::comment(&texts);
    if novelai.is_none() {
        expand_embedded(&mut texts);
    }

    let get = |texts: &[(String, String)], key: &str| -> Option<String> {
        texts.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())
    };

    // NovelAI first: in a WebP its JSON sits in UserComment, where the
    // A1111 reader below would otherwise take it for generic settings.
    if let Some(map) = &novelai {
        novelai::parse(&texts, map, &mut info);
    }

    // InvokeAI: it never co-exists with the others.
    if info.source.is_empty() {
        if let Some(m) = get(&texts, "invokeai_metadata") {
            invoke::parse_v3(&m, &mut info);
        } else if let Some(m) = get(&texts, "sd-metadata") {
            invoke::parse_legacy(&m, &mut info);
        }
    }

    // ComfyUI: API-format graph in `prompt`, UI graph in `workflow`.
    if info.source.is_empty() {
        let prompt = get(&texts, "prompt").filter(|p| p.trim_start().starts_with('{'));
        let workflow = get(&texts, "workflow").filter(|p| p.trim_start().starts_with('{'));
        if prompt.is_some() || workflow.is_some() {
            comfy::parse(prompt.as_deref(), workflow.as_deref(), &mut info);
        }
    }

    // A1111 / Forge and friends: the `parameters` blob (PNG) or EXIF
    // UserComment (JPEG/WebP).
    if info.source.is_empty() {
        let params = get(&texts, "parameters")
            .or_else(|| get(&texts, "UserComment"))
            .or_else(|| get(&texts, "ImageDescription").filter(|d| a1111::looks_like(d)));
        if let Some(p) = params {
            let t = p.trim_start();
            if t.starts_with('{') {
                a1111::parse_json_params(t, &mut info);
            } else if !t.is_empty() {
                a1111::parse(&p, &mut info);
            }
        }
    }

    info.raw = texts;
    info.finish();
    info
}

/// Some writers nest everything in one tag: VideoHelperSuite stores
/// `comment = {"prompt": "...", "workflow": {...}}` in MP4/WebM. Lift those
/// members up so the normal parsers see them.
fn expand_embedded(texts: &mut Vec<(String, String)>) {
    let has = |texts: &[(String, String)], key: &str| texts.iter().any(|(k, _)| k.eq_ignore_ascii_case(key));
    if has(texts, "prompt") || has(texts, "workflow") {
        return;
    }
    let mut lifted = Vec::new();
    for (key, value) in texts.iter() {
        if !key.eq_ignore_ascii_case("comment") && !key.eq_ignore_ascii_case("description") {
            continue;
        }
        let t = value.trim_start();
        if !t.starts_with('{') {
            continue;
        }
        let Some(serde_json::Value::Object(map)) = json::parse_lenient(t) else { continue };
        for name in ["prompt", "workflow"] {
            match map.get(name) {
                Some(serde_json::Value::String(s)) => lifted.push((name.to_string(), s.clone())),
                Some(v @ serde_json::Value::Object(_)) => lifted.push((name.to_string(), v.to_string())),
                _ => {}
            }
        }
        if !lifted.is_empty() {
            break;
        }
    }
    texts.extend(lifted);
}

/// Read and parse a file in one go.
pub fn extract(path: &Path) -> GenInfo {
    match read_raw(path) {
        Ok(raw) => parse(raw),
        Err(_) => GenInfo::default(),
    }
}

/// [`extract`], for the picture being looked at: one with no generation data
/// comes with its camera, exposure and file details instead.
pub fn extract_shown(path: &Path) -> GenInfo {
    let mut info = extract(path);
    if info.source.is_empty() {
        info.photo = photo::read(path, &info);
        // The size it is shown at, a photo taken upright being stored on
        // its side.
        if info.photo.as_ref().is_some_and(|p| p.turned) {
            std::mem::swap(&mut info.width, &mut info.height);
        }
    }
    info
}

/// Media kind by file extension: Some(false) image, Some(true) video.
pub fn media_kind(path: &Path) -> Option<bool> {
    // Hidden files are not pictures to show: Android's trash keeps deleted
    // ones beside the rest as `.trashed-…`, macOS leaves `._…` copies.
    if path.file_name()?.to_str()?.starts_with('.') {
        return None;
    }
    let ext = path.extension()?.to_str()?;
    let mut buf = [0u8; 8];
    if ext.len() > buf.len() {
        return None;
    }
    let lower = &mut buf[..ext.len()];
    lower.copy_from_slice(ext.as_bytes());
    lower.make_ascii_lowercase();
    match &*lower {
        b"png" | b"jpg" | b"jpeg" | b"webp" | b"gif" | b"bmp" | b"jxl" => Some(false),
        b"mp4" | b"webm" | b"mov" | b"mkv" | b"m4v" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facets() {
        let mut info = GenInfo { source: "comfyui".into(), model: "Flux Dev.safetensors".into(), width: 832, height: 1216, ..Default::default() };
        info.add_model("unet", "Flux Dev.safetensors", "");
        info.add_model("vae", "ae.safetensors", "");
        info.add_lora("style/Ink \"Wash\"\tv2", Some(0.8), None);
        info.param("Steps", "24");
        info.param("CFG", "7.0");
        info.param("Sampler", "euler");
        info.param("Denoise", "1");
        assert_eq!(
            info.facets_text(),
            "\nmodel\tflux dev.safetensors\tFlux Dev.safetensors\t\n\
             aux\tae.safetensors\tae.safetensors\tvae\n\
             lora\tstyle/ink wash v2\tstyle/Ink Wash v2\t\n\
             loraw\tstyle/ink wash v2@0.8\tstyle/Ink Wash v2@0.8\t\n\
             steps\t24\t24\t\n\
             cfg\t7\t7\t\n\
             sampler\teuler\teuler\t\n\
             size\t832x1216\t832x1216\t\n\
             source\tcomfyui\tcomfyui\t\n"
        );
        assert_eq!(GenInfo::default().facets_text(), "\n");

        assert_eq!(facet_value("cfg", " 6.50 "), "6.5");
        assert_eq!(facet_value("steps", "20"), "20");
        assert_eq!(facet_value("steps", "twenty"), "twenty");
        assert_eq!(facet_value("size", "1024 × 1024"), "1024x1024");
        assert_eq!(facet_value("model", "  a \"b\"\n c "), "a b c");
    }
}
