//! The engine: everything the UI can ask for, independent of how it asks.
//! `ffi` wraps this for Dart; tests and the CLI tools call it directly.

use crate::clip::ContentSearch;
use crate::db::{Db, Query};
use crate::fsnav;
use crate::index::{normalize, EventSink, Indexer};
use crate::meta;
use crate::notes::{Change, Flag, Notes};
use crate::thumbs::Thumbs;
use serde_json::{json, Value};
use std::path::Path;
use rayon::prelude::*;
use std::sync::Arc;

/// A reply is JSON text, except where the UI wants raw bytes.
pub enum Reply {
    Json(String),
    Bytes(Vec<u8>),
}

pub struct Engine {
    pub db: Arc<Db>,
    pub thumbs: Arc<Thumbs>,
    pub indexer: Indexer,
    pub content: ContentSearch,
    pub notes: Arc<Notes>,
    pub dupes: crate::dupes::Duplicates,
    data_dir: std::path::PathBuf,
    sink: crate::index::EventSink,
    /// Upscales under way; one that is taken out of here stops.
    upscales: Arc<parking_lot::Mutex<Vec<u64>>>,
    /// The model of the user's taste, with a fingerprint of the ratings it
    /// learned from: fitted again only when they change.
    taste: parking_lot::Mutex<Option<(u64, Arc<Taste>)>>,
    /// The face and hand finder, loaded the first time it is asked for.
    finder: parking_lot::Mutex<Option<Arc<crate::detect::Finder>>>,
    /// Tap to select: the model once loaded, and the pictures lately made
    /// ready for it (newest last), so each tap is quick.
    sam: parking_lot::Mutex<Option<Arc<crate::sam::Sam>>>,
    prepared: parking_lot::Mutex<Vec<(String, Arc<crate::sam::Prepared>)>>,
}

/// The taste model, or why there is none yet, with how many of the
/// pictures the user judged have been looked at by content search.
pub struct Taste {
    pub model: Result<crate::taste::Model, crate::taste::NotYet>,
    pub judged: usize,
    pub seen: usize,
}

static NEXT_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("missing argument: {key}"))
}

/// A model as the index keys it (see `GenInfo::facets_text`).
fn model_key(name: &str) -> String {
    meta::facet_value("model", name).to_lowercase()
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn u32_arg(args: &Value, key: &str) -> Result<u32, String> {
    args.get(key).and_then(Value::as_u64).map(|v| v as u32).ok_or_else(|| format!("missing number {key}"))
}

impl Engine {
    /// The picture at `path` made ready to tap: encoded once, then kept
    /// (the last two).
    fn select_prepared(&self, path: &str) -> Result<Arc<crate::sam::Prepared>, String> {
        if let Some((_, p)) = self.prepared.lock().iter().find(|(k, _)| k == path) {
            return Ok(p.clone());
        }
        let sam = {
            let mut slot = self.sam.lock();
            match slot.as_ref() {
                Some(s) => s.clone(),
                None => {
                    let s = Arc::new(crate::sam::Sam::load(&crate::sam::model_dir(&self.data_dir).join(crate::sam::FILE))?);
                    *slot = Some(s.clone());
                    s
                }
            }
        };
        let picture = crate::jxl::open(Path::new(path))?;
        let p = Arc::new(sam.prepare(&picture)?);
        let mut list = self.prepared.lock();
        list.retain(|(k, _)| k != path);
        list.push((path.to_string(), p.clone()));
        if list.len() > 2 {
            list.remove(0);
        }
        Ok(p)
    }
}

fn bool_arg(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

impl Engine {
    pub fn open(data_dir: &Path, cache_dir: &Path, sink: EventSink) -> Result<Engine, String> {
        let db = Arc::new(Db::open(data_dir).map_err(|e| format!("cannot open index database: {e}"))?);
        let thumbs = Thumbs::start(cache_dir);
        let content = ContentSearch::start(data_dir, db.clone(), thumbs.clone(), sink.clone())?;
        let notes = Arc::new(Notes::new());
        let indexer = Indexer::start(db.clone(), notes.clone(), sink.clone());
        let dupes = crate::dupes::Duplicates::open(data_dir);
        Ok(Engine { db, thumbs, indexer, content, notes, dupes, data_dir: data_dir.to_path_buf(), sink, upscales: Default::default(), taste: Default::default(), finder: Default::default(), sam: Default::default(), prepared: Default::default() })
    }

    pub fn close(&self) {
        self.content.close();
        self.indexer.close();
        self.thumbs.close();
    }

    fn query_args(args: &Value) -> Result<Query, String> {
        Ok(Query {
            dir: normalize(str_arg(args, "dir")?),
            recursive: bool_arg(args, "recursive"),
            text: args.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            sort: args.get("sort").and_then(Value::as_str).unwrap_or("newest").to_string(),
            then: args.get("then").and_then(Value::as_str).unwrap_or("").to_string(),
        })
    }

    /// A metadata search; with a `similar:<path>` term in it, only the
    /// matches that look like that picture, most alike first; with
    /// `is:duplicate`, only those that have a near-duplicate among the
    /// matches, each group together.
    fn search(&self, args: &Value) -> Result<crate::db::QueryResult, String> {
        let found = self.search_plain(args)?;
        let text = args.get("text").and_then(Value::as_str).unwrap_or("");
        let sort = args.get("sort").and_then(Value::as_str).unwrap_or("newest");
        if crate::db::wants_duplicates(text) {
            // Duplicates stay in their groups, whatever the order asked for.
            let groups = self.dupes.only_duplicates(&self.thumbs, &found);
            return Ok(self.with_audience(self.by_taste(groups, "", text), text));
        }
        Ok(self.with_audience(self.by_taste(found, sort, text), text))
    }

    fn audience_source(&self) -> crate::audience::Source {
        crate::audience::Source::parse(self.db.get_setting(crate::audience::SOURCE_SETTING).as_deref())
    }

    /// The picture reading of each row of `found`: None for a picture
    /// content search has not looked at, or when there is no model.
    fn image_audience(&self, found: &crate::db::QueryResult) -> Vec<Option<(crate::audience::Level, Vec<(&'static str, crate::audience::Level, f32)>)>> {
        let phrases: Vec<String> = crate::audience::IMAGE_PHRASES.iter().map(|p| p.0.to_string()).collect();
        self.content.fits(found, &phrases).into_iter().map(|fits| fits.map(|f| crate::audience::from_fits(&f))).collect()
    }

    /// Each row's audience level, as the user has chosen to judge it, with
    /// any level they set by hand winning.
    fn audience_levels(&self, found: &crate::db::QueryResult) -> Vec<crate::audience::Level> {
        use crate::audience::{decide, Level, Source};
        let source = self.audience_source();
        let ids: Vec<i64> = found.rows.iter().map(|r| r.0).collect();
        let marks = self.db.audience_of(&ids).unwrap_or_default();
        let image: Vec<Option<Level>> =
            if source == Source::Prompt { vec![None; ids.len()] } else { self.image_audience(found).into_iter().map(|i| i.map(|i| i.0)).collect() };
        ids.iter()
            .zip(image)
            .map(|(id, image)| {
                let (prompt, own) = marks.get(id).copied().unwrap_or_default();
                decide(source, image, Level::from_u8(prompt), (own > 0).then(|| Level::from_u8(own)))
            })
            .collect()
    }

    /// What the audience level of the picture at `path` rests on: both
    /// readings and the user's own say. `prompt` is its positive prompt.
    fn audience_info(&self, path: &str, prompt: &str) -> Result<String, String> {
        let (dir, name) = split_path(path)?;
        let own = self.db.note(&dir, &name).audience;
        let all = self.db.query(&Query { dir: dir.clone(), ..Default::default() }).map_err(|e| e.to_string())?;
        let image = match all.rows.iter().position(|r| r.2 == name) {
            Some(i) => self.image_audience(&all.pick([i])).into_iter().next().flatten(),
            None => None,
        };
        let own = (own > 0).then(|| crate::audience::Level::from_u8(own));
        Ok(crate::audience::explain(self.audience_source(), prompt, image, own, self.content.installed()).to_string())
    }

    /// `found` with each row's audience level in its mark (bits 5 to 7),
    /// narrowed by an `audience:` term in `text`.
    fn with_audience(&self, mut found: crate::db::QueryResult, text: &str) -> crate::db::QueryResult {
        let levels = self.audience_levels(&found);
        found.marks.resize(found.rows.len(), 0);
        for (m, l) in found.marks.iter_mut().zip(&levels) {
            *m = (*m & 0x1f) | (*l as u8) << 5;
        }
        match crate::db::audience_term(text) {
            Some(want) => {
                let keep: Vec<usize> = (0..found.rows.len()).filter(|&i| want.takes(levels[i])).collect();
                found.pick(keep)
            }
            None => found,
        }
    }

    /// The taste model, fitted to what the user has rated and flagged
    /// across every folder, kept until that changes.
    pub fn taste(&self) -> Arc<Taste> {
        use std::hash::{Hash, Hasher};
        let all = self.db.query(&Query { dir: String::new(), recursive: true, ..Default::default() }).unwrap_or_default();
        let mut samples: Vec<crate::taste::Sample> = Vec::new();
        let mut print = std::collections::hash_map::DefaultHasher::new();
        let mut judged = 0;
        for (i, row) in all.rows.iter().enumerate() {
            let mark = all.marks.get(i).copied().unwrap_or(0);
            let Some(target) = crate::taste::target(mark & 7, (mark >> 3) & 3) else { continue };
            judged += 1;
            let Some(vector) = self.content.vector(&all.dirs[row.1 as usize], row) else { continue };
            (row.0, mark, row.6, row.7).hash(&mut print);
            samples.push(crate::taste::Sample { vector, target });
        }
        // Vectors from another model, should there ever be one, are left out.
        if let Some(dim) = samples.first().map(|s| s.vector.len()) {
            samples.retain(|s| s.vector.len() == dim);
        }
        let print = print.finish();
        if let Some((known, taste)) = &*self.taste.lock() {
            if *known == print {
                return taste.clone();
            }
        }
        let taste = Arc::new(Taste { seen: samples.len(), judged, model: crate::taste::fit(&samples) });
        *self.taste.lock() = Some((print, taste.clone()));
        taste
    }

    /// `found` narrowed by a `taste:` term in `text` (to the pictures not
    /// yet judged that the model suggests keeping or rejecting) and, when
    /// `sort` is "taste", best liked first; pictures not looked at yet last.
    fn by_taste(&self, found: crate::db::QueryResult, sort: &str, text: &str) -> crate::db::QueryResult {
        let want = crate::db::taste_term(text);
        if want.is_none() && sort != "taste" {
            return found;
        }
        let taste = self.taste();
        let Ok(model) = &taste.model else {
            // No model yet: nothing to suggest, and the order as it was.
            return if want.is_some() { found.pick(std::iter::empty()) } else { found };
        };
        let scores: Vec<f32> = found
            .rows
            .iter()
            .map(|row| self.content.vector(&found.dirs[row.1 as usize], row).map_or(f32::NAN, |v| model.score(&v)))
            .collect();
        let mut keep: Vec<usize> = (0..found.rows.len()).collect();
        if let Some(want) = want {
            keep.retain(|&i| found.marks.get(i).copied().unwrap_or(0) == 0 && model.verdict(scores[i]) == want);
        }
        if sort == "taste" {
            keep.sort_by(|&a, &b| match (scores[a].is_nan(), scores[b].is_nan()) {
                (false, false) => scores[b].total_cmp(&scores[a]).then(a.cmp(&b)),
                (true, false) => std::cmp::Ordering::Greater,
                (false, true) => std::cmp::Ordering::Less,
                (true, true) => a.cmp(&b),
            });
        }
        found.pick(keep)
    }

    /// What the taste model is, for the UI: how much it learned from and
    /// how far to trust it, or what it still needs.
    fn taste_status(&self) -> Value {
        let taste = self.taste();
        let mut out = match &taste.model {
            Ok(m) => json!({
                "ready": true,
                "useful": m.useful(),
                "learned_from": m.learned_from,
                "liked": m.liked,
                "disliked": m.disliked,
                "agreement": m.agreement,
            }),
            Err(n) => json!({ "ready": false, "liked": n.liked, "disliked": n.disliked }),
        };
        out["needs"] = json!(crate::taste::AT_LEAST);
        out["judged"] = json!(taste.judged);
        out["seen"] = json!(taste.seen);
        out
    }

    /// What the taste model makes of the picture at `path`: stars it would
    /// likely get and whether it looks like a keeper or a reject. Null when
    /// there is no model yet or the picture has not been looked at.
    fn taste_score(&self, path: &str) -> Value {
        let path = normalize(path);
        let (dir, name) = match path.rfind('/') {
            Some(0) => ("/".to_string(), path[1..].to_string()),
            Some(i) => (path[..i].to_string(), path[i + 1..].to_string()),
            None => return Value::Null,
        };
        let taste = self.taste();
        let Ok(model) = &taste.model else { return Value::Null };
        let Ok(found) = self.db.query(&Query { dir: dir.clone(), recursive: false, ..Default::default() }) else { return Value::Null };
        let Some(row) = found.rows.iter().find(|row| row.2 == name) else { return Value::Null };
        let Some(vector) = self.content.vector(&dir, row) else { return Value::Null };
        let score = model.score(&vector);
        if score.is_nan() {
            return Value::Null;
        }
        let verdict = match model.verdict(score) {
            crate::taste::Verdict::Keep => "keep",
            crate::taste::Verdict::Reject => "reject",
            crate::taste::Verdict::Unsure => "unsure",
        };
        json!({ "stars": model.stars(score), "verdict": verdict, "useful": model.useful() })
    }

    /// Every indexed picture's recipe, across all folders: the user's
    /// ratings are theirs wherever the pictures are.
    fn all_recipes(&self) -> Vec<crate::works::Recipe> {
        self.db.recipes("", true, "").unwrap_or_default()
    }

    /// The phrases of the user's prompts that turn up in at least two of
    /// them, most used first.
    fn own_phrases(recipes: &[crate::works::Recipe], top: usize) -> Vec<String> {
        let mut counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
        for r in recipes {
            for p in crate::clip::prompt_phrases(&r.prompt) {
                *counts.entry(p.to_lowercase()).or_insert(0) += 1;
            }
        }
        let mut list: Vec<(String, u32)> = counts.into_iter().filter(|(p, n)| *n >= 2 && !crate::clip::is_quality_phrase(p)).collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        list.into_iter().take(top).map(|(p, _)| p).collect()
    }

    fn describe_groups(&self, path: &str) -> Result<String, String> {
        let own = Self::own_phrases(&self.all_recipes(), 300);
        Ok(self.content.describe_groups(&normalize(path), &own)?.to_string())
    }

    fn prompt_doctor(&self, args: &Value) -> Result<String, String> {
        let path = normalize(str_arg(args, "path")?);
        let prompt = str_arg(args, "prompt")?;
        let check = if self.content.installed() { self.content.check_prompt(&path, prompt, false).unwrap_or(Value::Null) } else { Value::Null };
        let model = model_key(args.get("model").and_then(Value::as_str).unwrap_or(""));
        Ok(crate::works::doctor(prompt, &check, &self.all_recipes(), &model).to_string())
    }

    /// Every judged picture content search has looked at, as (its vector,
    /// how liked 0 to 1).
    /// How many pictures anywhere are rated or flagged.
    fn judged_count(&self) -> usize {
        let all = self.db.query(&Query { dir: String::new(), recursive: true, ..Default::default() }).unwrap_or_default();
        (0..all.rows.len())
            .filter(|&i| {
                let mark = all.marks.get(i).copied().unwrap_or(0);
                crate::taste::target(mark & 7, (mark >> 3) & 3).is_some()
            })
            .count()
    }

    fn judged_vectors(&self) -> Vec<(Vec<f32>, f32)> {
        let all = self.db.query(&Query { dir: String::new(), recursive: true, ..Default::default() }).unwrap_or_default();
        all.rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let mark = all.marks.get(i).copied().unwrap_or(0);
                let target = crate::taste::target(mark & 7, (mark >> 3) & 3)?;
                Some((self.content.vector(&all.dirs[row.1 as usize], row)?, target))
            })
            .collect()
    }

    /// Why no candidate could be given likely stars although `samples`
    /// (rated pictures' vectors) are there: what was compared with what.
    fn why_unscored(&self, prompt: String, samples: &[(Vec<f32>, f32)]) -> String {
        let text = match self.content.text_vectors(&[prompt]) {
            Ok(v) => v.into_iter().next(),
            Err(e) => return e,
        };
        let Some(text) = text else { return "the prompt could not be read".into() };
        let bad_text = text.iter().filter(|v| !v.is_finite()).count();
        let mut lengths: Vec<usize> = samples.iter().map(|(v, _)| v.len()).collect();
        lengths.sort_unstable();
        lengths.dedup();
        let alike = samples.iter().filter(|(v, _)| v.len() == text.len()).count();
        let bad_samples = samples.iter().filter(|(v, t)| !t.is_finite() || v.iter().any(|x| !x.is_finite())).count();
        format!(
            "the prompts' vectors ({} numbers{}) could not be compared with the {} rated pictures' ({} of length {:?}, {} the same length{})",
            text.len(),
            if bad_text > 0 { format!(", {bad_text} not numbers") } else { String::new() },
            samples.len(),
            lengths.len(),
            lengths,
            alike,
            if bad_samples > 0 { format!(", {bad_samples} with values that are not numbers") } else { String::new() },
        )
    }

    /// New recipes mixed from two to four pictures, the likeliest liked
    /// first (see [`crate::works::breed`]).
    fn breed(&self, args: &Value) -> Result<String, String> {
        let paths: Vec<String> = args.get("paths").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(normalize).collect()).unwrap_or_default();
        if paths.len() < 2 {
            return Err("pick two to four pictures to breed".into());
        }
        let mut infos: Vec<meta::GenInfo> = paths.iter().map(|p| meta::extract(Path::new(p))).collect();
        // A picture with no prompt of its own (no generation data) may come
        // with one described from the picture: `prompts`, in the order of
        // `paths`, an empty string where the file's own is used.
        if let Some(given) = args.get("prompts").and_then(Value::as_array) {
            for (info, prompt) in infos.iter_mut().zip(given) {
                let prompt = prompt.as_str().unwrap_or("").trim();
                if info.prompt.trim().is_empty() && !prompt.is_empty() {
                    info.prompt = prompt.to_string();
                }
            }
        }
        let parents: Vec<crate::works::Parent> = infos
            .iter()
            .map(|info| {
                let param = |names: &[&str]| info.params.iter().find(|(k, _)| names.contains(&k.to_ascii_lowercase().as_str())).and_then(|(_, v)| v.trim().parse::<f64>().ok());
                crate::works::Parent {
                    phrases: crate::clip::prompt_phrases(info.prompt_for_server()),
                    loras: info.loras.iter().filter_map(|l| l.weight.map(|w| (l.name.clone(), w))).collect(),
                    steps: param(&["steps"]),
                    cfg: param(&["cfg", "cfg scale"]),
                }
            })
            .collect();
        let mix = args.get("mix").cloned().unwrap_or(Value::Null);
        let flag = |name: &str, default: bool| mix.get(name).and_then(Value::as_bool).unwrap_or(default);
        let mix = crate::works::Mix { phrases: flag("phrases", true), loras: flag("loras", true), settings: flag("settings", true), model: flag("model", false) };
        let change = args.get("change").and_then(Value::as_f64).unwrap_or(0.35) as f32;
        let count = args.get("count").and_then(Value::as_u64).unwrap_or(6).clamp(1, 12) as usize;
        let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(1);
        // New phrases come only from what the rated pictures in the parents'
        // folders, the folders above and the folders below them say.
        let recipes = crate::works::rated_near(self.all_recipes(), &paths);
        let model = model_key(&infos[0].model);
        let works = crate::works::what_works(&recipes, &model);
        let mut fresh: Vec<String> = works["groups"][0]["items"].as_array().map(|a| a.iter().filter_map(|i| i["label"].as_str().map(str::to_string)).collect()).unwrap_or_default();
        if fresh.len() < 6 {
            let liked: Vec<crate::works::Recipe> = recipes.iter().filter(|r| r.liked()).cloned().collect();
            let more: Vec<String> = Self::own_phrases(&liked, 40).into_iter().filter(|p| !fresh.contains(p)).take(12).collect();
            fresh.extend(more);
        }
        // Make more than asked for, and keep the likeliest liked.
        let children = crate::works::breed(&parents, mix, change, &fresh, count * 2, seed);
        // How the user would likely rate each: from the rated and flagged
        // pictures content search has looked at. When that cannot be told,
        // `likely` says why, with how many are judged and looked at.
        let installed = self.content.installed();
        let judged = self.judged_count();
        let samples = if installed { self.judged_vectors() } else { Vec::new() };
        let mut why: Option<String> = None;
        let likely: Vec<Option<f32>> = if !installed {
            why = Some("no_model".into());
            vec![None; children.len()]
        } else if samples.is_empty() {
            why = Some(if judged == 0 { "none_judged" } else { "not_seen" }.into());
            vec![None; children.len()]
        } else {
            match self.content.likely(&children.iter().map(|c| c.prompt()).collect::<Vec<_>>(), &samples) {
                // Rated pictures looked at, and still no star for any: say
                // why rather than show a dash on every one without a word.
                Ok(likely) if !likely.is_empty() && likely.iter().all(Option::is_none) => {
                    why = Some(format!("error: {}", self.why_unscored(children.first().map(|c| c.prompt()).unwrap_or_default(), &samples)));
                    likely
                }
                Ok(likely) => likely,
                Err(e) => {
                    why = Some(format!("error: {e}"));
                    vec![None; children.len()]
                }
            }
        };
        let mut ranked: Vec<(Option<f32>, &crate::works::Child)> = likely.into_iter().zip(&children).collect();
        ranked.sort_by(|a, b| b.0.unwrap_or(-1.0).total_cmp(&a.0.unwrap_or(-1.0)));
        ranked.truncate(count);
        Ok(json!({
            "paths": paths,
            "rated": !samples.is_empty() && why.is_none(),
            "likely": why.unwrap_or_else(|| "ok".into()),
            "judged": judged,
            "seen": samples.len(),
            "children": ranked.iter().map(|(l, c)| c.to_json(*l)).collect::<Vec<_>>(),
        })
        .to_string())
    }

    /// The groups of near-duplicates a duplicates search shows, each with
    /// the one to keep and why (see [`crate::works::best_of`]).
    /// With `only` (a list of paths), those pictures are taken as one group,
    /// whatever they look like: the best of a batch.
    fn duplicate_groups(&self, args: &Value) -> Result<String, String> {
        let only: Option<Vec<String>> = args.get("only").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(normalize).collect());
        let (found, groups) = match &only {
            Some(paths) => {
                let mut plain = args.clone();
                plain["text"] = json!("");
                let found = self.search_plain(&plain)?;
                let group: Vec<usize> = (0..found.rows.len()).filter(|&i| paths.contains(&join(&found.dirs[found.rows[i].1 as usize], &found.rows[i].2))).collect();
                (found, if group.len() >= 2 { vec![group] } else { Vec::new() })
            }
            None => {
                let found = self.search_plain(args)?;
                let groups = self.dupes.groups(&self.thumbs, &found);
                (found, groups)
            }
        };
        let taste = self.taste();
        let installed = self.content.installed();
        let out: Vec<Value> = groups
            .iter()
            .map(|group| {
                let members: Vec<crate::works::Member> = group
                    .par_iter()
                    .map(|&i| {
                        let row = &found.rows[i];
                        let dir = &found.dirs[row.1 as usize];
                        let path = join(dir, &row.2);
                        let mark = found.marks.get(i).copied().unwrap_or(0);
                        let likely = taste.model.as_ref().ok().and_then(|m| {
                            let v = self.content.vector(dir, row)?;
                            let s = m.score(&v);
                            (!s.is_nan()).then(|| m.stars(s))
                        });
                        let seen = if installed {
                            let prompt = meta::extract(Path::new(&path)).whole_prompt().into_owned();
                            self.content.check_prompt(&path, &prompt, false).ok().filter(|c| !c.is_null()).and_then(|c| Some((c["seen"].as_u64()? as u32, c["checked"].as_u64()? as u32)))
                        } else {
                            None
                        };
                        let sharpness = self.thumbs.get(&path, row.6, row.7, 0).ok().and_then(|jpeg| image::load_from_memory(&jpeg).ok()).map(|img| crate::works::sharpness(&img));
                        crate::works::Member { rating: Some(mark & 7), kept: (mark >> 3) & 3 == 1, rejected: (mark >> 3) & 3 == 2, likely, seen, sharpness }
                    })
                    .collect();
                let (best, why) = crate::works::best_of(&members);
                let paths: Vec<String> = group.iter().map(|&i| join(&found.dirs[found.rows[i].1 as usize], &found.rows[i].2)).collect();
                json!({ "paths": paths, "best": best, "why": why })
            })
            .collect();
        Ok(Value::Array(out).to_string())
    }

    fn search_plain(&self, args: &Value) -> Result<crate::db::QueryResult, String> {
        let query = Self::query_args(args)?;
        let similar = crate::db::similar_target(&query.text);
        let Some(target) = similar else {
            return self.db.query(&query).map_err(|e| e.to_string());
        };
        // Everything else in the search, in the order asked for; then the
        // look-alikes among it.
        let sort = query.sort.clone();
        let plain = Query { sort: if sort == "relevance" { query.then.clone() } else { sort.clone() }, ..query };
        let all = self.db.query(&plain).map_err(|e| e.to_string())?;
        let bar = args.get("bar").and_then(Value::as_f64).map(|bar| bar as f32);
        self.content.similar(&target, &all, &sort, bar)
    }

    /// Upscale the picture at `path` with `model` by `factor` (over 1, within
    /// [crate::sr::upscaled_size]'s limits) in the
    /// background, and save it beside the original with its `metadata`
    /// (strip or copy). Answers at once with a job number; how it goes is
    /// told as `upscale` events with that number.
    fn start_upscale(&self, args: &Value) -> Result<String, String> {
        use crate::sr::enhance::{Detail, Options};
        let path = std::path::PathBuf::from(str_arg(args, "path")?);
        let info = crate::sr::model_info(str_arg(args, "model")?).ok_or("unknown upscale model")?;
        let factor = args.get("factor").and_then(Value::as_f64).unwrap_or(4.0);
        // Too large is said now, not after the model has run.
        let (w, h) = crate::jxl::size(&path).map_err(|e| format!("cannot read the picture: {e}"))?;
        crate::sr::upscaled_size(w, h, factor)?;
        let jxl = args.get("jxl").and_then(Value::as_str).map(|q| crate::jxl::quality(Some(q)));
        let metadata = crate::upscale::Metadata::parse(args.get("metadata").and_then(Value::as_str).unwrap_or("copy")).ok_or("metadata is strip or copy")?;
        // The steps around the model: how much of its size the picture's
        // detail is (measured unless said), how strongly the General model
        // denoises (1 = as published), and how much to sharpen after.
        let detail = match args.get("detail").and_then(Value::as_str) {
            Some(text) => Detail::parse(text).ok_or("detail is auto, full, or 2 to 4")?,
            None => Detail::Auto,
        };
        let options = Options { detail, sharpen: args.get("sharpen").and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 1.0) as f32 };
        let denoise = args.get("denoise").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.0, 1.0) as f32;
        let dir = crate::sr::model_dir(&self.data_dir);
        let run_note = self.data_dir.join(GPU_RUN_NOTE);
        let job = NEXT_JOB.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.upscales.lock().push(job);
        let (sink, jobs) = (self.sink.clone(), self.upscales.clone());
        let source = path.to_string_lossy().into_owned();
        std::thread::Builder::new()
            .name("gv-upscale".into())
            .spawn(move || {
                let emit = |state: &str, extra: Value| {
                    let mut event = json!({ "t": "upscale", "job": job, "source": source, "state": state });
                    if let (Value::Object(e), Value::Object(x)) = (&mut event, extra) {
                        e.extend(x);
                    }
                    sink(event.to_string());
                };
                // A model on the graphics card can take the whole app down
                // (a driver that falls over cannot be caught). A note of
                // how far it got is kept while it runs and removed when it
                // comes back, whatever the answer: one found later says
                // where the app died, and the card is left alone until the
                // user asks for it again (see `gpu_probe`).
                let on_gpu = info.runs != crate::sr::Runs::Processor;
                // The note: which model, on which card, what it is doing, and
                // how much memory the app holds (and in how many mappings),
                // where that can be read.
                let write_note = {
                    let run_note = run_note.clone();
                    move |text: &str| {
                        let rss = std::fs::read_to_string("/proc/self/statm")
                            .ok()
                            .and_then(|t| t.split_whitespace().nth(1).and_then(|pages| pages.parse::<u64>().ok()))
                            .map_or(String::new(), |pages| format!(", {} MB in use", pages * 4096 / 1_048_576));
                        let maps = std::fs::read_to_string("/proc/self/maps").map_or(String::new(), |t| format!(" in {} mappings", t.lines().count()));
                        #[cfg(feature = "gpu")]
                        let card = crate::gpu::adapter().map_or(String::new(), |a| format!(" on {a}"));
                        #[cfg(not(feature = "gpu"))]
                        let card = String::new();
                        let _ = std::fs::write(&run_note, format!("{} ({}){card}: {text}{rss}{maps}", info.name, info.files[0].file));
                    }
                };
                // The tile being run, for the steps within it to add to.
                let tile = std::sync::Arc::new(parking_lot::Mutex::new(String::new()));
                let stage = |text: &str| {
                    if on_gpu {
                        *tile.lock() = text.to_string();
                        write_note(text);
                    }
                };
                #[cfg(feature = "gpu")]
                if on_gpu {
                    let (tile, write_note) = (tile.clone(), write_note.clone());
                    crate::gpu::watch(Some(Box::new(move |step| write_note(&format!("{}, past {step}", tile.lock())))));
                }
                let run = || -> Result<(std::path::PathBuf, crate::sr::enhance::Report), String> {
                    stage("loading the model onto the graphics card");
                    let model = load_enlarger(&dir, info, denoise)?;
                    let picture = crate::jxl::open(Path::new(&path))?;
                    stage(&format!("measuring the detail of a {} × {} picture", picture.width(), picture.height()));
                    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
                    let mut told = usize::MAX;
                    let (big, report) = crate::sr::enhance::enhance(model.as_ref(), &picture, factor, options, &mut |done, total| {
                        if done != told {
                            told = done;
                            stage(&format!("running tile {} of {total} of a {} × {} picture", (done + 1).min(total), picture.width(), picture.height()));
                        }
                        if last.elapsed().as_millis() >= 200 || done == total {
                            last = std::time::Instant::now();
                            emit("running", json!({ "done": done, "total": total }));
                        }
                        jobs.lock().contains(&job)
                    })?;
                    Ok((crate::upscale::save_as(&path, &big, metadata, jxl)?, report))
                };
                let outcome = run();
                if on_gpu {
                    #[cfg(feature = "gpu")]
                    crate::gpu::watch(None);
                    let _ = std::fs::remove_file(&run_note);
                }
                match outcome {
                    Ok((dest, report)) => emit("done", json!({ "path": dest.to_string_lossy(), "detail": report.detail, "passes": report.passes })),
                    Err(e) if !jobs.lock().contains(&job) => emit("cancelled", json!({ "error": e })),
                    Err(e) => emit("error", json!({ "error": e })),
                }
                jobs.lock().retain(|j| *j != job);
            })
            .map_err(|e| e.to_string())?;
        Ok(json!({ "job": job }).to_string())
    }

    /// Whether a graphics card answers here, for the models that need one.
    ///
    /// Asking can end the app outright on a device whose driver falls over
    /// (nothing can catch that), so a note is left in the data folder
    /// while asking and removed after: a note found there means the last
    /// time asked never came back, and the card is taken as not there
    /// until asked again with `retry`.
    fn gpu_probe(&self, args: &Value) -> Result<String, String> {
        #[cfg(feature = "gpu")]
        {
            let note = self.data_dir.join("gpu-probe.pending");
            let run_note = self.data_dir.join(GPU_RUN_NOTE);
            let retry = args.get("retry").and_then(Value::as_bool).unwrap_or(false);
            if retry {
                let _ = std::fs::remove_file(&run_note);
            }
            // A run on the card that never came back says how far it got.
            if let Ok(stage) = std::fs::read_to_string(&run_note) {
                return Ok(json!({ "built": true, "available": false, "crashed": true, "stage": stage }).to_string());
            }
            if note.exists() && !retry {
                return Ok(json!({ "built": true, "available": false, "crashed": true, "stage": "asking whether a graphics card answers" }).to_string());
            }
            let _ = std::fs::write(&note, b"asking the graphics card");
            let available = crate::gpu::available();
            let _ = std::fs::remove_file(&note);
            Ok(json!({ "built": true, "available": available, "crashed": false }).to_string())
        }
        #[cfg(not(feature = "gpu"))]
        {
            let _ = args;
            Ok(json!({ "built": false, "available": false, "crashed": false }).to_string())
        }
    }

    /// Change the notes of the pictures at `paths`: `rating` (0 to 5),
    /// `flag` (keep, reject or none), collections to `add` and `remove`.
    /// Answers with each picture's notes as they now are.
    fn set_notes(&self, args: &Value) -> Result<String, String> {
        let paths: Vec<&str> = args.get("paths").and_then(Value::as_array).ok_or("missing argument: paths")?.iter().filter_map(Value::as_str).collect();
        let names = |key: &str| -> Vec<String> {
            args.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
        };
        let change = Change {
            rating: args.get("rating").and_then(Value::as_u64).map(|r| r.min(crate::notes::MAX_RATING as u64) as u8),
            flag: match args.get("flag").and_then(Value::as_str) {
                Some(text) => Some(Flag::parse(text).ok_or_else(|| format!("not a flag: {text}"))?),
                None => None,
            },
            add: names("add"),
            remove: names("remove"),
            audience: args.get("audience").and_then(Value::as_u64).map(|a| a.min(5) as u8),
        };
        // One write per folder.
        let mut by_dir: Vec<(String, Vec<String>, Vec<usize>)> = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            let (dir, name) = split_path(path)?;
            match by_dir.iter_mut().find(|(d, ..)| *d == dir) {
                Some((_, names, at)) => {
                    names.push(name);
                    at.push(i);
                }
                None => by_dir.push((dir, vec![name], vec![i])),
            }
        }
        let mut out = vec![Value::Null; paths.len()];
        for (dir, names, at) in by_dir {
            let notes = self.notes.change(&self.db, &dir, &names, &change)?;
            for (i, note) in at.into_iter().zip(notes) {
                out[i] = note.to_json();
            }
        }
        Ok(Value::Array(out).to_string())
    }

    /// A picture was deleted (or moved to the trash): drop it from the
    /// index, and its stars, flag and collections from its folder's notes,
    /// so it stops counting anywhere.
    fn forget(&self, path: &str) -> Result<String, String> {
        let (dir, name) = split_path(path)?;
        let note = self.db.note(&dir, &name);
        if !note.is_empty() {
            let change = Change { rating: Some(0), flag: Some(Flag::None), add: Vec::new(), remove: note.collections.clone(), audience: Some(0) };
            self.notes.change(&self.db, &dir, std::slice::from_ref(&name), &change)?;
        }
        self.db.delete_path(&dir, &name).map_err(|e| e.to_string())?;
        Ok("null".into())
    }

    /// Move pictures into the folder `to`, each with what the app keeps
    /// about it: its stars, flag and collections (from its folder's notes
    /// file to the target's), its place in the index, its thumbnails and
    /// what content search made of it. A name already taken there gets a
    /// number, as a paste does. One result per path, in order: where it
    /// went, or why it did not.
    fn move_files(&self, args: &Value) -> Result<String, String> {
        let to_dir = normalize(str_arg(args, "to")?);
        let paths: Vec<&str> = args.get("paths").and_then(Value::as_array).ok_or("missing argument: paths")?.iter().filter_map(Value::as_str).collect();
        if !Path::new(&to_dir).is_dir() {
            return Err(format!("{to_dir} is not a folder"));
        }
        let mut out = Vec::with_capacity(paths.len());
        for path in paths {
            out.push(match self.move_one(path, &to_dir) {
                Ok((to, None)) => json!({ "from": path, "to": to }),
                Ok((to, Some(warning))) => json!({ "from": path, "to": to, "warning": warning }),
                Err(e) => json!({ "from": path, "error": e }),
            });
        }
        Ok(Value::Array(out).to_string())
    }

    /// Move one file. Once the file has moved this succeeds, with a warning
    /// if its note could not follow it.
    fn move_one(&self, path: &str, to_dir: &str) -> Result<(String, Option<String>), String> {
        let (from_dir, name) = split_path(path)?;
        let from = join_path(&from_dir, &name);
        if from_dir == to_dir {
            return Ok((from, None));
        }
        let (mtime, size) = file_stamp(Path::new(path)).ok_or_else(|| format!("{name} is no longer there"))?;
        let to_name = free_name(to_dir, &name);
        let to = join_path(to_dir, &to_name);
        move_file(Path::new(path), Path::new(&to))?;
        let (new_mtime, new_size) = file_stamp(Path::new(&to)).unwrap_or((mtime, size));
        // The file has moved; from here on nothing undoes that, so what
        // follows only keeps the app's records in step, as best it can.
        let _ = self.db.move_path(&from_dir, &name, to_dir, &to_name, new_mtime, new_size);
        let warning = self
            .notes
            .transfer(&self.db, &from_dir, &name, to_dir, &to_name)
            .err()
            .map(|e| format!("Moved {name}, but its stars, flags and collections stayed in the old folder: {e}"));
        self.thumbs.moved(&from, mtime, size, &to, new_mtime, new_size);
        self.dupes.moved(&from, mtime, size, &to, new_mtime, new_size);
        self.content.moved(&from, mtime, size, &to, new_mtime, new_size);
        Ok((to, warning))
    }

    /// Take every picture out of the collection `name`, which then no
    /// longer exists. The pictures themselves are left alone. Returns how
    /// many were in it.
    fn delete_collection(&self, name: &str) -> Result<String, String> {
        let members = self.db.collection_members(name).map_err(|e| e.to_string())?;
        let count = members.len();
        // One write per folder, removing each spelling found there.
        let mut by_dir: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
        for (dir, file, spelt) in members {
            let at = match by_dir.iter().position(|(d, ..)| *d == dir) {
                Some(at) => at,
                None => {
                    by_dir.push((dir, Vec::new(), Vec::new()));
                    by_dir.len() - 1
                }
            };
            let (_, files, spellings) = &mut by_dir[at];
            files.push(file);
            if !spellings.contains(&spelt) {
                spellings.push(spelt);
            }
        }
        for (dir, files, spellings) in by_dir {
            let change = Change { remove: spellings, ..Change::default() };
            self.notes.change(&self.db, &dir, &files, &change)?;
        }
        Ok(json!({ "removed": count }).to_string())
    }

    /// The pictures that match a description. `sort` is as for `query`, and
    /// "relevance" (best match first) if left out; `bar` overrides how well
    /// a picture has to fit (see `clip::BAR`).
    fn content_query(&self, args: &Value) -> Result<crate::db::QueryResult, String> {
        let dir = normalize(str_arg(args, "dir")?);
        let sort = args.get("sort").and_then(Value::as_str).unwrap_or("relevance");
        let bar = args.get("bar").and_then(Value::as_f64).map(|bar| bar as f32);
        let found = self.content.search(&dir, bool_arg(args, "recursive"), str_arg(args, "text")?, sort, bar)?;
        // A description is not search terms: only the order can be taste's.
        Ok(self.by_taste(found, sort, ""))
    }

    /// The smart collections that apply to the folder being viewed: those
    /// saved in it and in every folder above it, the nearest first when two
    /// share a name. Each comes with where it is saved and how many of the
    /// pictures in view (`dir`, `recursive`) it matches now.
    fn smart_list(&self, args: &Value) -> Result<String, String> {
        let dir = normalize(str_arg(args, "dir")?);
        let recursive = bool_arg(args, "recursive");
        let mut out: Vec<Value> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for place in Path::new(&dir).ancestors() {
            let Some(place) = place.to_str().filter(|p| !p.is_empty()) else { continue };
            let place = normalize(place);
            for smart in self.notes.smart(&place) {
                let key = smart.name.to_lowercase();
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                let count = self
                    .search(&json!({ "dir": dir, "recursive": recursive, "text": smart.query }))
                    .map(|found| found.rows.len() as i64)
                    .unwrap_or(-1);
                out.push(json!({ "name": smart.name, "query": smart.query, "dir": place, "count": count }));
            }
        }
        Ok(Value::Array(out).to_string())
    }

    /// Handle one request. `query` answers in the packed binary layout
    /// (see `QueryResult::pack`); everything else is JSON.
    pub fn request(&self, method: &str, args: &Value) -> Result<Reply, String> {
        if method == "query" {
            return Ok(Reply::Bytes(self.search(args)?.pack()));
        }
        if method == "content_query" {
            // The same packed rows as `query`.
            return Ok(Reply::Bytes(self.with_audience(self.content_query(args)?, "").pack()));
        }
        if method == "jxl_pixels" {
            return crate::jxl::pixels(Path::new(str_arg(args, "path")?)).map(Reply::Bytes);
        }
        self.call(method, args).map(Reply::Json)
    }

    /// Handle one request, returning JSON text.
    pub fn call(&self, method: &str, args: &Value) -> Result<String, String> {
        let db_err = |e: rusqlite::Error| e.to_string();
        match method {
            "settings" => Ok(serde_json::to_string(&self.db.all_settings()).unwrap_or_default()),
            "set_setting" => {
                self.db.set_setting(str_arg(args, "key")?, str_arg(args, "value")?).map_err(db_err)?;
                Ok("null".into())
            }
            "roots" => Ok(serde_json::to_string(&fsnav::roots()).unwrap_or_default()),
            "list_dirs" => {
                let dirs = fsnav::list_dirs(str_arg(args, "path")?).map_err(|e| e.to_string())?;
                Ok(serde_json::to_string(&dirs).unwrap_or_default())
            }
            "set_folder" => {
                let poll = args.get("poll_ms").and_then(Value::as_u64).unwrap_or(0);
                self.thumbs.warm(Vec::new());
                self.indexer.set_folder(str_arg(args, "dir")?, bool_arg(args, "recursive"), poll);
                Ok("null".into())
            }
            "rescan" => {
                self.indexer.rescan();
                Ok("null".into())
            }
            "query" | "query_json" => Ok(serde_json::to_string(&self.search(args)?).unwrap_or_default()),
            "content_status" => Ok(self.content.status(&normalize(str_arg(args, "dir")?), bool_arg(args, "recursive")).to_string()),
            "content_prepare" => Ok(json!({ "installed": self.content.prepare()? }).to_string()),
            "content_index_judged" => {
                self.content.index_judged();
                Ok("null".into())
            }
            "content_index" => {
                self.content.index(&normalize(str_arg(args, "dir")?), bool_arg(args, "recursive"));
                Ok("null".into())
            }
            "content_query_json" => Ok(serde_json::to_string(&self.content_query(args)?).unwrap_or_default()),
            "usage" => {
                let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                let usage = self.db.usage(&normalize(str_arg(args, "dir")?), bool_arg(args, "recursive"), text).map_err(db_err)?;
                Ok(serde_json::to_string(&usage).unwrap_or_default())
            }
            "vocabulary" => {
                let words = self.db.vocabulary(&normalize(str_arg(args, "dir")?), bool_arg(args, "recursive"), 2, 20_000).map_err(db_err)?;
                Ok(serde_json::to_string(&words).unwrap_or_default())
            }
            "notes_get" => {
                let (dir, name) = split_path(str_arg(args, "path")?)?;
                Ok(self.db.note(&dir, &name).to_json().to_string())
            }
            "notes_set" => self.set_notes(args),
            "collections" => {
                let names = self.db.collection_names().map_err(db_err)?;
                Ok(Value::Array(names.into_iter().map(|(name, count)| json!({ "name": name, "count": count })).collect()).to_string())
            }
            "smart_list" => self.smart_list(args),
            "smart_set" => {
                let old = args.get("old_name").and_then(Value::as_str);
                self.notes.set_smart(&normalize(str_arg(args, "dir")?), str_arg(args, "name")?, str_arg(args, "query")?, old)?;
                Ok("null".into())
            }
            "smart_delete" => {
                self.notes.delete_smart(&normalize(str_arg(args, "dir")?), str_arg(args, "name")?)?;
                Ok("null".into())
            }
            "count" => {
                // How many pictures a search would list, without listing them.
                let found = self.search(args)?;
                Ok(json!({ "count": found.rows.len() }).to_string())
            }
            "forget" => self.forget(str_arg(args, "path")?),
            "move" => self.move_files(args),
            "collection_delete" => self.delete_collection(str_arg(args, "name")?),
            "describe" => Ok(self.content.describe(str_arg(args, "path")?)?.to_string()),
            "check_prompt" => {
                let make = args.get("make").and_then(Value::as_bool).unwrap_or(false);
                Ok(self.content.check_prompt(&normalize(str_arg(args, "path")?), str_arg(args, "prompt")?, make)?.to_string())
            }
            "phrases_in_parts" => {
                let boxes: Vec<[f32; 4]> = serde_json::from_value(args.get("boxes").cloned().unwrap_or_default()).map_err(|e| format!("boxes: {e}"))?;
                Ok(self.content.phrases_in_parts(str_arg(args, "path")?, args.get("prompt").and_then(Value::as_str).unwrap_or(""), &boxes)?.to_string())
            }
            "taste_status" => Ok(self.taste_status().to_string()),
            "audience_info" => self.audience_info(str_arg(args, "path")?, args.get("prompt").and_then(Value::as_str).unwrap_or("")),
            "audience_set" => {
                // A level 1 to 5, or 0 to go back to the app's own reading;
                // kept in the folder's notes file with the stars and flags.
                let (dir, name) = split_path(str_arg(args, "path")?)?;
                let level = args.get("level").and_then(Value::as_u64).unwrap_or(0).min(5) as u8;
                self.notes.change(&self.db, &dir, &[name], &Change { audience: Some(level), ..Change::default() })?;
                Ok("null".into())
            }
            "audience_steer" => {
                let target = crate::audience::Level::from_u8(args.get("target").and_then(Value::as_u64).unwrap_or(0) as u8);
                let negative = args.get("negative").and_then(Value::as_str).unwrap_or("");
                Ok(crate::audience::steer(str_arg(args, "prompt")?, negative, target).to_string())
            }
            "describe_groups" => self.describe_groups(str_arg(args, "path")?),
            "what_works" => {
                let recipes = self.db.recipes(&normalize(args.get("dir").and_then(Value::as_str).unwrap_or("")), bool_arg(args, "recursive"), args.get("text").and_then(Value::as_str).unwrap_or("")).map_err(db_err)?;
                Ok(crate::works::what_works(&recipes, &model_key(args.get("model").and_then(Value::as_str).unwrap_or(""))).to_string())
            }
            "prompt_doctor" => self.prompt_doctor(args),
            "phrase_heat" => Ok(self.content.heat(&normalize(str_arg(args, "path")?), str_arg(args, "phrase")?)?.to_string()),
            "breed" => self.breed(args),
            "duplicate_groups" => self.duplicate_groups(args),
            "taste_score" => Ok(self.taste_score(str_arg(args, "path")?).to_string()),
            "upscale_models" => {
                let dir = crate::sr::model_dir(&self.data_dir);
                let models: Vec<Value> = crate::sr::MODELS
                    .iter()
                    // A build without the graphics-card engine (Android)
                    // does not offer the models that need it.
                    .filter(|m| cfg!(feature = "gpu") || m.runs == crate::sr::Runs::Processor)
                    .map(|m| {
                        let here = |f: &crate::sr::ModelFile| std::fs::metadata(dir.join(f.file)).map_or(false, |md| md.len() == f.bytes);
                        let files: Vec<Value> = m.files.iter().map(|f| json!({ "file": f.file, "bytes": f.bytes, "installed": here(f) })).collect();
                        json!({
                            "id": m.id,
                            "name": m.name,
                            "detail": m.detail,
                            "source": m.source,
                            // The model itself; `files` has what goes with it too.
                            "file": m.files[0].file,
                            "bytes": m.files[0].bytes,
                            "installed": here(&m.files[0]),
                            "files": files,
                            "gpu": m.runs != crate::sr::Runs::Processor,
                            "version_of": m.version_of.map(|v| v.0),
                            "version": m.version_of.map(|v| v.1),
                            "credit": m.credit,
                        })
                    })
                    .collect();
                Ok(json!({
                    "dir": dir.to_string_lossy(),
                    "source": crate::sr::MODELS[0].source,
                    "models": models,
                    // Whether this build can use a graphics card at all;
                    // whether one answers is `gpu_probe`.
                    "gpu_built": cfg!(feature = "gpu"),
                    // How large an upscale may be, so the panel offers only
                    // sizes that will be made.
                    "max_side": crate::sr::MAX_SIDE,
                    "max_pixels": crate::sr::MAX_PIXELS,
                    "max_factor": crate::sr::MAX_FACTOR,
                    "max_shrink": crate::sr::enhance::MAX_SHRINK,
                })
                .to_string())
            }
            "gpu_probe" => self.gpu_probe(args),
            "detail_scale" => {
                // How much of its size a picture's detail is, for the panel
                // to say before anything runs.
                let picture = crate::jxl::open(Path::new(str_arg(args, "path")?))?.to_rgb8();
                Ok(json!({ "detail": crate::sr::enhance::detail_scale(&picture) }).to_string())
            }
            "thumbs_size" => Ok(json!({ "bytes": self.thumbs.disk_size() }).to_string()),
            "thumbs_clear" => {
                self.thumbs.clear_disk()?;
                Ok("{}".to_string())
            }
            "notes_prune" => {
                let apply = args.get("apply").and_then(Value::as_bool).unwrap_or(false);
                let (entries, folders) = self.notes.prune(&self.db, apply)?;
                Ok(json!({ "entries": entries, "folders": folders }).to_string())
            }
            "jxl_convert" => {
                let quality = crate::jxl::quality(args.get("quality").and_then(Value::as_str));
                crate::jxl::convert(Path::new(str_arg(args, "path")?), Path::new(str_arg(args, "dest")?), quality)?;
                Ok("{}".to_string())
            }
            "jxl_png" => {
                crate::jxl::to_png(Path::new(str_arg(args, "path")?), Path::new(str_arg(args, "dest")?))?;
                Ok("{}".to_string())
            }
            "notes_transfer" => {
                let (from, to) = (str_arg(args, "from")?, str_arg(args, "to")?);
                let split = |p: &str| {
                    let path = Path::new(p);
                    Some((path.parent()?.to_string_lossy().into_owned(), path.file_name()?.to_string_lossy().into_owned()))
                };
                let ((from_dir, from_name), (to_dir, to_name)) =
                    (split(from).ok_or("bad path")?, split(to).ok_or("bad path")?);
                self.notes.transfer(&self.db, &from_dir, &from_name, &to_dir, &to_name)?;
                Ok("{}".to_string())
            }
            "upscale" => self.start_upscale(args),
            "detail_crop" => {
                let boxes: Vec<[f32; 4]> = serde_json::from_value(args.get("boxes").cloned().unwrap_or_default()).map_err(|e| format!("boxes: {e}"))?;
                let side = u32_arg(args, "side").unwrap_or(1024);
                let crops = crate::tiles::crop_regions(Path::new(str_arg(args, "path")?), &boxes, side, Path::new(str_arg(args, "dir")?))?;
                Ok(Value::Array(
                    crops
                        .iter()
                        .map(|(p, t, (w, h))| json!({ "path": p.to_string_lossy(), "x": t.x, "y": t.y, "w": t.w, "h": t.h, "sent_w": w, "sent_h": h }))
                        .collect(),
                )
                .to_string())
            }
            "detail_paste" => {
                #[derive(serde::Deserialize)]
                struct Placed {
                    path: String,
                    #[serde(flatten)]
                    tile: crate::tiles::Tile,
                }
                let placed: Vec<Placed> = serde_json::from_value(args.get("pieces").cloned().unwrap_or_default()).map_err(|e| format!("pieces: {e}"))?;
                let pieces: Vec<_> = placed.into_iter().map(|p| (std::path::PathBuf::from(p.path), p.tile)).collect();
                let base = Path::new(str_arg(args, "path")?);
                let out = crate::tiles::paste_regions(base, &pieces, 0.15)?;
                // With the picture's own metadata.
                let png = crate::upscale::png_with_metadata_of(base, &image::DynamicImage::ImageRgb8(out))?;
                let dest = str_arg(args, "dest")?;
                std::fs::write(dest, png).map_err(|e| format!("cannot write {dest}: {e}"))?;
                Ok(json!({ "path": dest }).to_string())
            }
            "select_status" => {
                let dir = crate::sam::model_dir(&self.data_dir);
                Ok(json!({ "installed": dir.join(crate::sam::FILE).is_file(), "dir": dir.to_string_lossy() }).to_string())
            }
            "select_prepare" => {
                let path = normalize(str_arg(args, "path")?);
                self.select_prepared(&path)?;
                Ok("{}".into())
            }
            "select_outline" => {
                let path = normalize(str_arg(args, "path")?);
                let p = self.select_prepared(&path)?;
                let x = args.get("x").and_then(Value::as_f64).ok_or("missing number x")? as f32;
                let y = args.get("y").and_then(Value::as_f64).ok_or("missing number y")? as f32;
                let sam = self.sam.lock().clone().ok_or("the selection model is not loaded")?;
                let outline = sam.outline(&p, x, y);
                Ok(Value::Array(outline.iter().map(|(x, y)| json!([x, y])).collect()).to_string())
            }
            "detail_status" => {
                let dir = crate::detect::model_dir(&self.data_dir);
                Ok(json!({ "installed": crate::detect::Finder::installed(&dir), "dir": dir.to_string_lossy() }).to_string())
            }
            "detail_find" => {
                let finder = {
                    let mut slot = self.finder.lock();
                    match slot.as_ref() {
                        Some(f) => f.clone(),
                        None => {
                            let f = Arc::new(crate::detect::Finder::load(&crate::detect::model_dir(&self.data_dir))?);
                            *slot = Some(f.clone());
                            f
                        }
                    }
                };
                let picture = crate::jxl::open(Path::new(str_arg(args, "path")?))?;
                let found = finder.find(&picture)?;
                Ok(Value::Array(
                    found
                        .iter()
                        .map(|r| json!({ "kind": r.kind, "box": [r.x0, r.y0, r.x1, r.y1], "score": r.score }))
                        .collect(),
                )
                .to_string())
            }
            "tiles_split" => {
                let tiles: Vec<crate::tiles::Tile> = serde_json::from_value(args.get("tiles").cloned().unwrap_or_default()).map_err(|e| format!("tiles: {e}"))?;
                let paths = crate::tiles::split(
                    Path::new(str_arg(args, "path")?),
                    u32_arg(args, "width")?,
                    u32_arg(args, "height")?,
                    &tiles,
                    Path::new(str_arg(args, "dir")?),
                )?;
                Ok(json!({ "paths": paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() }).to_string())
            }
            "tiles_merge" => {
                #[derive(serde::Deserialize)]
                struct Placed {
                    path: String,
                    /// The tile as it was cut, which the redraw is held to.
                    #[serde(default)]
                    before: Option<String>,
                    #[serde(flatten)]
                    tile: crate::tiles::Tile,
                }
                let placed: Vec<Placed> = serde_json::from_value(args.get("tiles").cloned().unwrap_or_default()).map_err(|e| format!("tiles: {e}"))?;
                let tiles: Vec<_> = placed
                    .into_iter()
                    .map(|p| crate::tiles::Redrawn { after: p.path.into(), before: p.before.map(Into::into), tile: p.tile })
                    .collect();
                let merged = crate::tiles::merge(&tiles, u32_arg(args, "width")?, u32_arg(args, "height")?)?;
                // With the original's metadata, as an upscale keeps it.
                let png = crate::upscale::png_with_metadata_of(Path::new(str_arg(args, "source")?), &image::DynamicImage::ImageRgb8(merged))?;
                let dest = str_arg(args, "dest")?;
                std::fs::write(dest, png).map_err(|e| format!("cannot write {dest}: {e}"))?;
                Ok(json!({ "path": dest }).to_string())
            }
            "upscale_cancel" => {
                let job = args.get("job").and_then(Value::as_u64).ok_or("missing argument: job")?;
                self.upscales.lock().retain(|j| *j != job);
                Ok("null".into())
            }
            "meta" => {
                let info = meta::extract(Path::new(str_arg(args, "path")?));
                Ok(serde_json::to_string(&info).unwrap_or_default())
            }
            "warm" => {
                // Pre-render small thumbnails for a whole view, in view order.
                let result = self.db.query(&Self::query_args(args)?).map_err(db_err)?;
                let items = result
                    .rows
                    .iter()
                    // Videos need the host on Android; leave them on demand.
                    .filter(|r| !(cfg!(target_os = "android") && r.3 == 1))
                    .map(|r| {
                        let dir = &result.dirs[r.1 as usize];
                        let path = if dir.ends_with('/') { format!("{dir}{}", r.2) } else { format!("{dir}/{}", r.2) };
                        (path, r.6, r.7)
                    })
                    .collect::<Vec<_>>();
                let n = items.len();
                self.thumbs.warm(items);
                Ok(json!({ "queued": n }).to_string())
            }
            "stop_warm" => {
                self.thumbs.warm(Vec::new());
                Ok("null".into())
            }
            "stats" => Ok(json!({
                "files": self.db.count(),
                "version": env!("CARGO_PKG_VERSION"),
                // The commit CI built it from (empty for a build by hand), so
                // the app can tell when it has loaded another build's core.
                "commit": option_env!("GV_COMMIT").unwrap_or(""),
            })
            .to_string()),
            other => Err(format!("unknown method: {other}")),
        }
    }
}

/// A file's folder and name.
/// `dir` and `name` joined as the index writes paths.
fn join_path(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// A file's modified time (in ms) and size, as the index keeps them.
fn file_stamp(path: &Path) -> Option<(i64, i64)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    Some((mtime, md.len() as i64))
}

/// `name`, or the first of "stem (2).ext", "stem (3).ext", … that is free
/// in `dir`: the same naming a paste uses.
fn free_name(dir: &str, name: &str) -> String {
    let taken = |n: &str| Path::new(dir).join(n).symlink_metadata().is_ok();
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|n| !taken(n)).unwrap_or_else(|| name.to_string())
}

/// Move a file. Within one drive that is a rename; across drives it is a
/// copy (keeping the modified time), then the original is removed, and
/// if that fails the copy is removed again so the file is in one place.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match std::fs::rename(from, to) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
        Err(e) => return Err(format!("cannot move {name}: {e}")),
    }
    let copy = || -> std::io::Result<()> {
        std::fs::copy(from, to)?;
        let modified = std::fs::metadata(from)?.modified()?;
        let file = std::fs::OpenOptions::new().write(true).open(to)?;
        file.set_modified(modified)?;
        file.sync_all()
    };
    if let Err(e) = copy() {
        let _ = std::fs::remove_file(to);
        return Err(format!("cannot move {name}: {e}"));
    }
    if let Err(e) = std::fs::remove_file(from) {
        let _ = std::fs::remove_file(to);
        return Err(format!("cannot move {name}: {e}"));
    }
    Ok(())
}

fn split_path(path: &str) -> Result<(String, String), String> {
    let path = Path::new(path);
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("not a file path")?;
    let dir = path.parent().and_then(|d| d.to_str()).ok_or("not a file path")?;
    Ok((normalize(dir), name.to_string()))
}

/// The note kept in the data folder while a model runs on the graphics
/// card: how far it has got.
const GPU_RUN_NOTE: &str = "gpu-run.pending";

/// The model `info` ready to run: a compact one on the processor (the
/// General model blended with its weak-denoise sibling when `denoise` is
/// under 1 and the sibling is here), or a photo model on the graphics card.
fn load_enlarger(dir: &Path, info: &crate::sr::ModelInfo, denoise: f32) -> Result<Box<dyn crate::sr::enhance::Enlarger>, String> {
    let path = dir.join(info.files[0].file);
    match info.runs {
        crate::sr::Runs::Processor => {
            let model = crate::sr::Upscaler::load(&path)?;
            let weak = info.files.iter().find(|f| f.file == crate::sr::WEAK_DENOISE).map(|f| dir.join(f.file));
            match weak {
                Some(weak) if denoise < 0.995 => {
                    if !weak.exists() {
                        return Err("the weak-denoise weights are not downloaded yet".into());
                    }
                    Ok(Box::new(model.blend(&crate::sr::Upscaler::load(&weak)?, denoise)?))
                }
                _ => Ok(Box::new(model)),
            }
        }
        #[cfg(feature = "gpu")]
        crate::sr::Runs::GpuDat => Ok(Box::new(crate::gpu::GpuModel::load(&path, crate::gpu::Kind::Dat)?)),
        #[cfg(feature = "gpu")]
        crate::sr::Runs::GpuRrdb => Ok(Box::new(crate::gpu::GpuModel::load(&path, crate::gpu::Kind::Rrdb)?)),
        #[cfg(not(feature = "gpu"))]
        _ => Err("This build has no graphics-card engine, so this model cannot run here.".into()),
    }
}
