//! The larger upscale models, on the graphics card.
//!
//! The compact models in [crate::sr] run anywhere on the processor. The
//! photo models here are far heavier (a transformer and a 23-block residual
//! network): they run on the graphics card through Burn's wgpu backend
//! (Vulkan on Android, Linux and Windows, Metal on a Mac), as RePixel runs
//! them, and are offered only where a card answers ([available]).
//!
//! - [`dat`]: DAT-2, Philip Hofmann's `4xBHI_dat2_real` (CC BY 4.0).
//! - [`rrdb`]: RRDBNet, Real-ESRGAN's `RealESRGAN_x4plus`.
//! - [`tiling`]: cutting a picture into overlapping tiles and blending
//!   them back across the overlap. Neither network's tiles join exactly
//!   (attention over the whole tile; a receptive field far wider than any
//!   context), so they are faded into one another.
//!
//! The networks and the tiling are RePixel's (MIT OR Apache-2.0), without
//! the Craft engine layer it runs them under. Every call into Burn is
//! guarded: the GPU layer panics on things no caller can foresee (a card
//! that goes away, a driver without a feature), and here that becomes an
//! error to show rather than the end of the app.

mod dat;
mod rrdb;
pub mod tiling;
mod weights;

use crate::sr::enhance::{resize_rgb, Enlarger};
use burn::prelude::*;
use burn::tensor::TensorData;
use cubecl_environment::stream::StreamId;
use image::RgbImage;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

/// Which network a model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// DAT-2: the most real detail, and the slowest.
    Dat,
    /// RRDBNet (x4plus): quicker, a little softer.
    Rrdb,
}

impl Kind {
    /// The largest tile the network takes on a side, in input pixels.
    /// DAT's attention holds 256 × 256 weights per head and window; x4plus
    /// holds 64 features for each of sixteen output pixels per input pixel.
    ///
    /// A phone or tablet's card shares its memory with everything else on
    /// the device, so tiles there are smaller.
    fn window(self) -> u32 {
        let mobile = mobile();
        match self {
            Kind::Dat if mobile => 128,
            Kind::Dat => 256,
            Kind::Rrdb if mobile => 256,
            Kind::Rrdb => 384,
        }
    }
}

/// The overlap tiles fade across, in input pixels.
const OVERLAP: u32 = 32;

/// Whether to run as on a phone or tablet, whose card shares the device's
/// memory with everything else on it: smaller tiles, and memory handed out
/// a buffer at a time. So on Android, and anywhere `GV_GPU_MOBILE` is set
/// (for trying those settings on a desk).
fn mobile() -> bool {
    cfg!(target_os = "android") || std::env::var_os("GV_GPU_MOBILE").is_some()
}

/// The card's name and driver, once it has been set up, for reports.
static ADAPTER: OnceLock<String> = OnceLock::new();

/// The card's name and driver, if it has been asked for yet.
pub fn adapter() -> Option<&'static str> {
    ADAPTER.get().map(String::as_str)
}

/// Set the card up, once, before anything else uses it. On a phone or
/// tablet the runtime's defaults do not hold: it sizes its memory pools
/// against the card's heap, which there is the whole device's memory, and
/// queues long runs of work before any of it is sent. There, each buffer
/// gets a page of its own and work is sent in short runs.
fn set_up() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        use burn::backend::wgpu::{graphics::AutoGraphicsApi, try_init_setup, MemoryConfiguration, RuntimeOptions, WgpuDevice};
        let options = if mobile() {
            RuntimeOptions { tasks_max: 8, memory_config: MemoryConfiguration::ExclusivePages }
        } else {
            match RuntimeOptions::try_default() {
                Ok(options) => options,
                Err(_) => return,
            }
        };
        if let Ok(setup) = try_init_setup::<AutoGraphicsApi>(&WgpuDevice::default(), options) {
            let info = setup.adapter.get_info();
            let _ = ADAPTER.set(format!("{} ({:?}, {} {})", info.name, info.backend, info.driver, info.driver_info));
        }
    });
}

/// Wait for the card to finish what has been queued and let it hand back
/// the memory that is no longer in use. A network queues its whole pass
/// far faster than a card runs it; left to, the buffers of every layer
/// can be alive at once. Called between a network's stages and between
/// tiles, this keeps what is alive to a stage's worth.
pub(crate) fn settle(device: &Device) {
    let _ = device.sync();
    device.memory_cleanup();
}

/// Who hears how far a network's pass has got (see [watch]).
static WATCHER: Mutex<Option<Box<dyn Fn(&str) + Send>>> = Mutex::new(None);

/// Have `watcher` told each step a network's pass reaches (which group and
/// block), until it is taken away with `None`. For the note that says
/// where a run was if the app does not survive it.
pub fn watch(watcher: Option<Box<dyn Fn(&str) + Send>>) {
    *WATCHER.lock().unwrap_or_else(PoisonError::into_inner) = watcher;
}

/// A network's pass has reached `text`.
pub(crate) fn step(text: &str) {
    if let Some(watcher) = WATCHER.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        watcher(text);
    }
}

/// What the last panic anywhere in the process said, and where. Burn and
/// the GPU layer report what went wrong only by panicking, sometimes on a
/// thread of their own, so the words are kept for the error that is shown.
static LAST_PANIC: Mutex<String> = Mutex::new(String::new());

/// Keep what panics say (see [LAST_PANIC]), once, on top of whatever is
/// already done with them.
fn keep_panics() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let said = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
            let at = info.location().map_or(String::new(), |l| format!(" ({}:{})", l.file().rsplit('/').next().unwrap_or(""), l.line()));
            // The start of it: a validation error can run to pages.
            let said: String = said.chars().take(600).collect();
            *LAST_PANIC.lock().unwrap_or_else(PoisonError::into_inner) = format!("{said}{at}");
            before(info);
        }));
    });
}

/// What went wrong on the card, in its own words, for the end of an error.
fn reason() -> String {
    let said = std::mem::take(&mut *LAST_PANIC.lock().unwrap_or_else(PoisonError::into_inner));
    if said.is_empty() { String::new() } else { format!(" The card said: {said}") }
}

/// Runs `work`, turning a panic inside Burn or the GPU layer into `None`
/// (what it said is kept for [reason]). Whoever gets `None` drops
/// everything the closure touched.
fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    keep_panics();
    catch_unwind(AssertUnwindSafe(work)).ok()
}

/// The streams of models that have been dropped. cubecl gives each thread
/// a stream of its own by default, with memory pools it keeps after the
/// thread ends; each upscale runs on a thread of its own, so a stream that
/// outlives threads is used instead, and handed on from model to model.
static FREE_STREAMS: Mutex<Vec<StreamId>> = Mutex::new(Vec::new());

/// A stream lent to one loaded model for its lifetime.
struct Lease(StreamId);

impl Lease {
    fn take() -> Lease {
        let free = FREE_STREAMS.lock().unwrap_or_else(PoisonError::into_inner).pop();
        Lease(free.unwrap_or_else(StreamId::allocate))
    }

    fn executes<T>(&self, work: impl FnOnce() -> T) -> T {
        self.0.executes(work)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        FREE_STREAMS.lock().unwrap_or_else(PoisonError::into_inner).push(self.0);
    }
}

/// Whether a graphics card answers one small sum. A device without a
/// usable card fails on the first operation rather than at start-up, so
/// one is tried, guarded, once; the answer is kept.
pub fn available() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| {
        // On a thread of its own: a GPU layer that aborts its thread, or
        // leaves thread-local state behind, does it there.
        std::thread::Builder::new()
            .name("gv-gpu-probe".into())
            .spawn(|| {
                let lease = Lease::take();
                lease
                    .executes(|| {
                        guarded(|| {
                            set_up();
                            let device = Device::default();
                            let probe = Tensor::<1>::from_data(TensorData::new(vec![1.0f32, 2.0], [2]), &device);
                            probe.sum().into_data().try_to_vec::<f32>().ok().and_then(|v| v.first().copied()) == Some(3.0)
                        })
                    })
                    .unwrap_or(false)
            })
            .ok()
            .and_then(|t| t.join().ok())
            .unwrap_or(false)
    })
}

enum Network {
    Dat(Box<dat::Dat>),
    Rrdb(Box<rrdb::Rrdb>),
}

/// A photo model loaded onto the graphics card.
pub struct GpuModel {
    net: Network,
    kind: Kind,
    device: Device,
    /// Last, so the network is dropped before its stream is handed back.
    stream: Lease,
}

/// The tensors of a `.pth` checkpoint as the bytes of a safetensors file,
/// which is what the networks read. Nothing in the checkpoint is run.
fn pth_to_safetensors(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let tensors = crate::sr::pth::load(bytes)?;
    let raw: Vec<(String, Vec<usize>, Vec<u8>)> = tensors.into_iter().map(|(name, t)| (name, t.shape, t.data.iter().flat_map(|v| v.to_le_bytes()).collect())).collect();
    let mut views = Vec::with_capacity(raw.len());
    for (name, shape, data) in &raw {
        let view = safetensors::tensor::TensorView::new(safetensors::Dtype::F32, shape.clone(), data).map_err(|e| format!("{name}: {e}"))?;
        views.push((name.as_str(), view));
    }
    safetensors::serialize(views, None).map_err(|e| e.to_string())
}

impl GpuModel {
    /// Load the `kind` network from the weights at `path` (a safetensors
    /// file, or a PyTorch checkpoint, which is read without running it).
    pub fn load(path: &Path, kind: Kind) -> Result<GpuModel, String> {
        if !available() {
            return Err("No graphics card answered on this device, so this model cannot run here.".into());
        }
        let mut bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if path.extension().is_some_and(|e| e == "pth") {
            bytes = pth_to_safetensors(&bytes)?;
        }
        let named = match kind {
            Kind::Dat => dat::Dat::recognises(&bytes),
            Kind::Rrdb => rrdb::Rrdb::recognises(&bytes),
        };
        if !named {
            return Err(format!("{} is not the model expected", path.display()));
        }
        let device = Device::default();
        let stream = Lease::take();
        let net = stream
            .executes(|| {
                guarded(|| match kind {
                    Kind::Dat => dat::Dat::from_safetensors(&bytes, &device).map(|n| Network::Dat(Box::new(n))),
                    Kind::Rrdb => rrdb::Rrdb::from_safetensors(&bytes, &device).map(|n| Network::Rrdb(Box::new(n))),
                })
            })
            .ok_or_else(|| format!("The graphics card stopped while loading the model.{}", reason()))?
            .map_err(|e| format!("{} is not the model expected: {e}", path.display()))?;
        Ok(GpuModel { net, kind, device, stream })
    }

    /// One tile through the network: RGB8 in, RGB8 at four times the size
    /// out.
    fn run(&self, rgb: &[u8], w: usize, h: usize) -> Result<Vec<u8>, String> {
        let out = self
            .stream
            .executes(|| {
                guarded(|| match &self.net {
                    Network::Dat(net) => net.upscale_rgb(rgb, w, h, &self.device),
                    Network::Rrdb(net) => net.upscale_rgb(rgb, w, h, &self.device),
                })
            })
            .flatten()
            .ok_or_else(|| format!("The graphics card stopped while upscaling.{}", reason()))?;
        let s = self.scale() as usize;
        if out.len() != w * s * h * s * 3 {
            return Err(format!("a {w} × {h} tile came back the wrong size"));
        }
        Ok(out)
    }

    fn plan(&self, width: u32, height: u32) -> Result<Vec<tiling::Tile>, String> {
        tiling::plan_uniform(width, height, self.kind.window(), OVERLAP).map_err(|e| e.to_string())
    }

    /// The whole picture at the network's own factor, tile by tile,
    /// blended across the overlaps. A picture that fits one tile runs
    /// whole, with no seams at all.
    pub fn upscale(&self, picture: &RgbImage, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<RgbImage, String> {
        let (w, h) = (picture.width(), picture.height());
        let s = self.scale();
        let tiles = self.plan(w, h)?;
        let total = tiles.len();
        let mut blend = tiling::Blend::new(w * s, h * s, 3).map_err(|e| e.to_string())?;
        for (done, tile) in tiles.iter().enumerate() {
            if !progress(done, total) {
                return Err("cancelled".into());
            }
            let input = tiling::extract(picture.as_raw(), w, h, 3, tile.input).map_err(|e| e.to_string())?;
            let output = self.run(&input, tile.input.w as usize, tile.input.h as usize)?;
            if self.stream.executes(|| guarded(|| settle(&self.device))).is_none() {
                return Err(format!("The graphics card stopped between tiles.{}", reason()));
            }
            blend.add(tile, s, OVERLAP, (w, h), &output).map_err(|e| e.to_string())?;
        }
        progress(total, total);
        RgbImage::from_raw(w * s, h * s, blend.finish()).ok_or_else(|| "the result is not the size planned".to_string())
    }
}

impl Enlarger for GpuModel {
    fn scale(&self) -> u32 {
        match &self.net {
            Network::Dat(net) => net.scale() as u32,
            Network::Rrdb(net) => net.scale() as u32,
        }
    }

    fn tiles(&self, width: u32, height: u32) -> usize {
        self.plan(width, height).map_or(1, |t| t.len())
    }

    fn enlarge_to(&self, picture: &RgbImage, width: u32, height: u32, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<RgbImage, String> {
        let s = self.scale();
        if width < picture.width() || height < picture.height() || width > picture.width() * s || height > picture.height() * s {
            return Err(format!("cannot upscale {} × {} to {width} × {height} in one pass", picture.width(), picture.height()));
        }
        let big = self.upscale(picture, progress)?;
        // Less than the network's factor: its picture brought down, which
        // keeps the detail it drew.
        resize_rgb(&big, width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The checkpoint reader's tensors survive the trip into safetensors.
    #[test]
    fn checkpoint_tensors_become_safetensors() {
        let data: Vec<u8> = [1.5f32, -2.0, 0.25, 8.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = safetensors::tensor::TensorView::new(safetensors::Dtype::F32, vec![2, 2], &data).unwrap();
        let bytes = safetensors::serialize([("a.weight", view)], None).unwrap();
        let st = safetensors::SafeTensors::deserialize(&bytes).unwrap();
        assert_eq!(st.tensor("a.weight").unwrap().shape(), &[2, 2]);
        // Neither network mistakes a file of another for its own.
        assert!(!dat::Dat::recognises(&bytes));
        assert!(!rrdb::Rrdb::recognises(&bytes));
    }

    /// Tiles of the size each network takes cover a picture, every tile
    /// the same size, with the overlap they fade across.
    #[test]
    fn tiles_cover_the_picture() {
        for (kind, w, h) in [(Kind::Dat, 1000u32, 700u32), (Kind::Rrdb, 1000, 700), (Kind::Dat, 200, 100)] {
            let tiles = tiling::plan_uniform(w, h, kind.window(), OVERLAP).unwrap();
            let mut covered = vec![false; (w * h) as usize];
            for t in &tiles {
                assert!(t.input.w <= kind.window() && t.input.h <= kind.window());
                assert_eq!((t.input.w, t.input.h), (tiles[0].input.w, tiles[0].input.h));
                for y in t.core.y..t.core.y + t.core.h {
                    for x in t.core.x..t.core.x + t.core.w {
                        assert!(!covered[(y * w + x) as usize]);
                        covered[(y * w + x) as usize] = true;
                    }
                }
            }
            assert!(covered.iter().all(|c| *c));
            if w <= kind.window() && h <= kind.window() {
                assert_eq!(tiles.len(), 1);
            }
        }
    }
}
