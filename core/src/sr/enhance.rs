//! The steps around the model that make an upscale a good one, after
//! RePixel's enhancement pipeline (MIT OR Apache-2.0; see
//! THIRD_PARTY_NOTICES.md):
//!
//! 1. **Detail check.** A picture that was enlarged before holds detail
//!    coarser than its pixels, and a model can do nothing with that. How
//!    much larger the picture is than its detail is measured, and it is
//!    shrunk by that much first, so the model works from what is really
//!    there.
//! 2. **Model passes**, as many as the size asked for takes.
//! 3. **Transparency**, which no model sees, enlarged from the original.
//! 4. **Sharpening**, an unsharp mask on the finished size, if asked for.
//!
//! Everything here works on 8-bit sRGB values as they are, as RePixel does.

use fast_image_resize as fr;
use image::{DynamicImage, RgbImage, RgbaImage};

/// How much of its size a picture's detail is taken to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// Measured: see [detail_scale].
    Auto,
    /// The picture is as sharp as its pixels.
    Full,
    /// The picture was enlarged this many times (2 to [MAX_SHRINK]) before.
    Shrink(u32),
}

impl Detail {
    pub fn parse(text: &str) -> Option<Detail> {
        match text {
            "auto" => Some(Detail::Auto),
            "full" | "1" => Some(Detail::Full),
            other => other.parse::<u32>().ok().filter(|k| (2..=MAX_SHRINK).contains(k)).map(Detail::Shrink),
        }
    }
}

/// What to do besides running the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub detail: Detail,
    /// 0 (off) to 1.
    pub sharpen: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options { detail: Detail::Auto, sharpen: 0.0 }
    }
}

/// What was done, for telling the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// How many times the picture was shrunk first (1 = not at all).
    pub detail: u32,
    /// How many times the model ran over it.
    pub passes: usize,
}

/// Something that makes a picture larger, a model's factor at a time.
pub trait Enlarger {
    /// How many times larger one run makes a picture.
    fn scale(&self) -> u32;
    /// How many tiles one run over a `width` × `height` picture is.
    fn tiles(&self, width: u32, height: u32) -> usize;
    /// One run: `picture` at `width` × `height`, at least its own size and
    /// at most [Enlarger::scale] times it. `progress` hears (tiles done,
    /// tiles in all) and returns false to stop.
    fn enlarge_to(&self, picture: &RgbImage, width: u32, height: u32, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<RgbImage, String>;
}

impl Enlarger for super::Upscaler {
    fn scale(&self) -> u32 {
        self.scale as u32
    }
    fn tiles(&self, width: u32, height: u32) -> usize {
        (width as usize).div_ceil(super::TILE) * (height as usize).div_ceil(super::TILE)
    }
    fn enlarge_to(&self, picture: &RgbImage, width: u32, height: u32, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<RgbImage, String> {
        self.upscale_to(picture, width, height, progress)
    }
}

/// The most a picture is shrunk before the model sees it.
pub const MAX_SHRINK: u32 = 4;
/// The centre region the detail is measured on, at most this on a side.
const DETAIL_SAMPLE: usize = 1024;
/// Shrinking and enlarging back may lose this many grey levels (RMS) and
/// still count as losing nothing. Sharp pictures lose 5 or more at 1.5×; an
/// enlarged one loses well under this.
const DETAIL_TOLERANCE: f64 = 1.5;

fn resize_options(filter: fr::FilterType) -> fr::ResizeOptions {
    fr::ResizeOptions::new().resize_alg(fr::ResizeAlg::Convolution(filter))
}

/// One plane of floats resampled to `tw` × `th` with Lanczos3.
fn resize_plane(data: &[f32], w: usize, h: usize, tw: usize, th: usize) -> Vec<f32> {
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let Ok(src) = fr::images::Image::from_vec_u8(w as u32, h as u32, bytes, fr::PixelType::F32) else { return vec![0.0; tw * th] };
    let mut dst = fr::images::Image::new(tw as u32, th as u32, fr::PixelType::F32);
    if fr::Resizer::new().resize(&src, &mut dst, &resize_options(fr::FilterType::Lanczos3)).is_err() {
        return vec![0.0; tw * th];
    }
    dst.buffer().chunks_exact(4).map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// `picture` resampled to `width` × `height` with Lanczos3.
pub fn resize_rgb(picture: &RgbImage, width: u32, height: u32) -> Result<RgbImage, String> {
    if (picture.width(), picture.height()) == (width, height) {
        return Ok(picture.clone());
    }
    let src = fr::images::Image::from_vec_u8(picture.width(), picture.height(), picture.as_raw().clone(), fr::PixelType::U8x3).map_err(|e| e.to_string())?;
    let mut dst = fr::images::Image::new(width, height, fr::PixelType::U8x3);
    fr::Resizer::new().resize(&src, &mut dst, &resize_options(fr::FilterType::Lanczos3)).map_err(|e| e.to_string())?;
    RgbImage::from_raw(width, height, dst.into_vec()).ok_or_else(|| "resize failed".to_string())
}

/// A picture's transparency alone, resampled to `width` × `height` with
/// Mitchell (which, unlike Lanczos, does not ring at a hard edge).
fn resize_alpha(picture: &RgbaImage, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let alpha: Vec<u8> = picture.pixels().map(|p| p.0[3]).collect();
    let src = fr::images::Image::from_vec_u8(picture.width(), picture.height(), alpha, fr::PixelType::U8).map_err(|e| e.to_string())?;
    let mut dst = fr::images::Image::new(width, height, fr::PixelType::U8);
    fr::Resizer::new().resize(&src, &mut dst, &resize_options(fr::FilterType::Mitchell)).map_err(|e| e.to_string())?;
    Ok(dst.into_vec())
}

/// How many times larger a picture is than the detail it holds: 1 for a
/// sharp picture, up to [MAX_SHRINK] for one that was enlarged before.
///
/// Shrinking by k and enlarging back loses almost nothing from a picture
/// with no detail finer than k pixels. The answer is the largest k, counting
/// up from 2 and stopping at the first that loses more than
/// [DETAIL_TOLERANCE], or 1 when even halving does. Measured on the
/// brightness of the middle of the picture.
pub fn detail_scale(picture: &RgbImage) -> u32 {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    if w < 64 || h < 64 {
        return 1;
    }
    let (sw, sh) = (w.min(DETAIL_SAMPLE), h.min(DETAIL_SAMPLE));
    let (x0, y0) = ((w - sw) / 2, (h - sh) / 2);
    let raw = picture.as_raw();
    let mut luma = Vec::with_capacity(sw * sh);
    for y in y0..y0 + sh {
        let row = &raw[(y * w + x0) * 3..(y * w + x0 + sw) * 3];
        luma.extend(row.chunks_exact(3).map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32));
    }
    let loss = |k: usize| -> f64 {
        let (kw, kh) = (sw.div_ceil(k), sh.div_ceil(k));
        let back = resize_plane(&resize_plane(&luma, sw, sh, kw, kh), kw, kh, sw, sh);
        let m = 8.min(sw / 4).min(sh / 4);
        let (mut sum, mut n) = (0.0f64, 0usize);
        for y in m..sh - m {
            for x in m..sw - m {
                let d = (back[y * sw + x] - luma[y * sw + x]) as f64;
                sum += d * d;
                n += 1;
            }
        }
        (sum / n.max(1) as f64).sqrt()
    };
    (2..=MAX_SHRINK).take_while(|&k| loss(k as usize) <= DETAIL_TOLERANCE).last().unwrap_or(1)
}

/// The most [sharpen] adds of the difference between the picture and its
/// blur.
const MAX_GAIN: f32 = 1.5;

/// Sharpen `picture` in place by `amount` (0 to 1): an unsharp mask with a
/// one-pixel Gaussian. Only a few rows of floats are held beside the
/// picture, however large it is.
pub fn sharpen(picture: &mut RgbImage, amount: f32) {
    let gain = amount.clamp(0.0, 1.0) * MAX_GAIN;
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    if gain <= 0.0 || w == 0 || h == 0 {
        return;
    }
    const R: usize = 3;
    let mut kernel = [0.0f32; 2 * R + 1];
    for (i, k) in kernel.iter_mut().enumerate() {
        let x = i as f32 - R as f32;
        *k = (-x * x / 2.0).exp();
    }
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let stride = w * 3;
    // Row `y` blurred across, from the picture as it was: rows are blurred
    // before any row within reach of them is written.
    let across = |raw: &[u8], y: usize, out: &mut [f32]| {
        let row = &raw[y * stride..(y + 1) * stride];
        for x in 0..w {
            for c in 0..3 {
                let mut acc = 0.0;
                for (i, k) in kernel.iter().enumerate() {
                    let sx = (x + i).saturating_sub(R).min(w - 1);
                    acc += k * row[sx * 3 + c] as f32;
                }
                out[x * 3 + c] = acc;
            }
        }
    };
    let raw: &mut [u8] = picture;
    // ring[y % 7] holds row y blurred across, for the rows y-3 to y+3
    // around the one being written.
    let mut ring = vec![vec![0.0f32; stride]; 2 * R + 1];
    for y in 0..=R.min(h - 1) {
        across(raw, y, &mut ring[y % (2 * R + 1)]);
    }
    for y in 0..h {
        if y > 0 && y + R < h {
            across(raw, y + R, &mut ring[(y + R) % (2 * R + 1)]);
        }
        for i in 0..stride {
            let mut blur = 0.0;
            for (j, k) in kernel.iter().enumerate() {
                let sy = (y + j).saturating_sub(R).min(h - 1);
                blur += k * ring[sy % (2 * R + 1)][i];
            }
            let p = raw[y * stride + i] as f32;
            raw[y * stride + i] = (p + gain * (p - blur)).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// The size a picture is brought to before the model sees it, when its
/// detail is `k` times coarser than its pixels.
pub fn start_size(width: u32, height: u32, k: u32) -> (u32, u32) {
    (width.div_ceil(k).max(1), height.div_ceil(k).max(1))
}

/// Upscale `picture` by `factor` with `model`, with the steps in `options`
/// around it. `progress` hears (tiles done, tiles in all), over every run
/// of the model together, and returns false to stop.
pub fn enhance(model: &dyn Enlarger, picture: &DynamicImage, factor: f64, options: Options, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<(DynamicImage, Report), String> {
    let (tw, th) = super::upscaled_size(picture.width(), picture.height(), factor)?;
    let source = picture.to_rgb8();
    let k = match options.detail {
        Detail::Full => 1,
        Detail::Shrink(k) => k.clamp(1, MAX_SHRINK),
        Detail::Auto => detail_scale(&source),
    };
    let mut big = if k > 1 {
        let (sw, sh) = start_size(source.width(), source.height(), k);
        resize_rgb(&source, sw, sh)?
    } else {
        source
    };
    let steps = super::passes((big.width(), big.height()), (tw, th), model.scale());
    // Progress over every run of the model together.
    let mut sizes = vec![(big.width(), big.height())];
    sizes.extend(steps.iter().take(steps.len() - 1));
    let tiles: Vec<usize> = sizes.iter().map(|&(w, h)| model.tiles(w, h)).collect();
    let all: usize = tiles.iter().sum();
    let mut before = 0;
    for (i, &(w, h)) in steps.iter().enumerate() {
        big = model.enlarge_to(&big, w, h, &mut |done, _| progress(before + done, all))?;
        before += tiles[i];
    }
    sharpen(&mut big, options.sharpen);
    let report = Report { detail: k, passes: steps.len() };
    if picture.color().has_alpha() {
        let original = picture.to_rgba8();
        if original.pixels().any(|p| p.0[3] != 255) {
            let alpha = resize_alpha(&original, tw, th)?;
            let mut out = RgbaImage::new(tw, th);
            for ((p, c), a) in out.pixels_mut().zip(big.pixels()).zip(alpha) {
                *p = image::Rgba([c.0[0], c.0[1], c.0[2], a]);
            }
            return Ok((DynamicImage::ImageRgba8(out), report));
        }
    }
    Ok((DynamicImage::ImageRgb8(big), report))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with detail as fine as its pixels can hold, as a sharp
    /// photograph has: waves of several sizes and directions over a slow
    /// gradient, the finest three and a half pixels long.
    fn sharp(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let (x, y) = (x as f32, y as f32);
            let wave = |period: f32, dx: f32, dy: f32| (std::f32::consts::TAU * (x * dx + y * dy) / period).sin();
            let v = 128.0 + 30.0 * wave(3.5, 1.0, 0.0) + 25.0 * wave(3.7, 0.0, 1.0) + 20.0 * wave(5.0, 1.0, 0.3) + 15.0 * wave(6.5, -0.4, 1.0) + 10.0 * wave(17.0, 0.7, 0.7) + 10.0 * wave(41.0, 1.0, -0.2) + x * 0.1;
            let v = v.clamp(0.0, 255.0) as u8;
            image::Rgb([v, v.saturating_add(10), 255 - v])
        })
    }

    /// Enlarges by repeating nothing and inventing nothing: Lanczos to the
    /// size asked, as a model that adds no detail would.
    struct Plain(u32);
    impl Enlarger for Plain {
        fn scale(&self) -> u32 {
            self.0
        }
        fn tiles(&self, _: u32, _: u32) -> usize {
            1
        }
        fn enlarge_to(&self, picture: &RgbImage, width: u32, height: u32, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<RgbImage, String> {
            if !progress(0, 1) {
                return Err("cancelled".into());
            }
            assert!(width <= picture.width() * self.0 && height <= picture.height() * self.0);
            let out = resize_rgb(picture, width, height);
            progress(1, 1);
            out
        }
    }

    #[test]
    fn detail_of_sharp_and_enlarged_pictures() {
        let original = sharp(200, 160);
        assert_eq!(detail_scale(&original), 1);
        // Enlarged 2× and 3× before: that is what is measured.
        assert_eq!(detail_scale(&resize_rgb(&original, 400, 320).unwrap()), 2);
        assert_eq!(detail_scale(&resize_rgb(&original, 600, 480).unwrap()), 3);
        // Past four times, four is the most.
        assert_eq!(detail_scale(&resize_rgb(&original, 1200, 960).unwrap()), 4);
        // Too small to tell.
        assert_eq!(detail_scale(&sharp(63, 200)), 1);
        // A flat picture has no detail at any size.
        assert_eq!(detail_scale(&RgbImage::from_pixel(128, 128, image::Rgb([9, 9, 9]))), 4);
        assert_eq!(start_size(500, 400, 3), (167, 134));
    }

    #[test]
    fn sharpening_is_an_unsharp_mask() {
        // Flat stays flat; off changes nothing.
        let mut flat = RgbImage::from_pixel(20, 12, image::Rgb([100, 150, 200]));
        sharpen(&mut flat, 1.0);
        assert!(flat.pixels().all(|p| p.0 == [100, 150, 200]));
        let edge = RgbImage::from_fn(40, 9, |x, _| if x < 20 { image::Rgb([80, 80, 80]) } else { image::Rgb([160, 160, 160]) });
        let mut off = edge.clone();
        sharpen(&mut off, 0.0);
        assert_eq!(off, edge);
        // An edge overshoots on both sides, the same in every row (the
        // rows at the top and bottom included), and nothing far from it
        // moves.
        let mut on = edge.clone();
        sharpen(&mut on, 1.0);
        for y in 0..9 {
            assert!(on.get_pixel(19, y).0[0] < 80, "row {y}");
            assert!(on.get_pixel(20, y).0[0] > 160, "row {y}");
            assert_eq!(on.get_pixel(5, y).0[0], 80);
            assert_eq!(on.get_pixel(35, y).0[0], 160);
            assert_eq!(on.get_pixel(19, y), on.get_pixel(19, 0));
        }
        // By the book: p + 1.5 · (p − blur), blur a 7-tap Gaussian.
        let k: Vec<f32> = (-3..=3).map(|x| (-(x * x) as f32 / 2.0).exp()).collect();
        let sum: f32 = k.iter().sum();
        let blur: f32 = (0..7).map(|i| k[i] / sum * if 19 + i < 23 { 80.0 } else { 160.0 }).sum();
        assert_eq!(on.get_pixel(19, 4).0[0], (80.0 + 1.5 * (80.0 - blur)).round() as u8);
    }

    #[test]
    fn enhance_shrinks_first_and_counts_its_passes() {
        let original = sharp(120, 100);
        // Sharp, 2×: one pass from its own size.
        let (out, report) = enhance(&Plain(4), &DynamicImage::ImageRgb8(original.clone()), 2.0, Options::default(), &mut |_, _| true).unwrap();
        assert_eq!((out.width(), out.height()), (240, 200));
        assert_eq!(report, Report { detail: 1, passes: 1 });
        // Enlarged 3× before, 4× asked: shrunk to its detail, then two
        // passes of the 4× model (120 × 100 to 360 × 300, on to 1440 × 1200).
        let soft = DynamicImage::ImageRgb8(resize_rgb(&original, 360, 300).unwrap());
        let mut seen = Vec::new();
        let (out, report) = enhance(&Plain(4), &soft, 4.0, Options::default(), &mut |d, t| {
            seen.push((d, t));
            true
        })
        .unwrap();
        assert_eq!((out.width(), out.height()), (1440, 1200));
        assert_eq!(report, Report { detail: 3, passes: 2 });
        assert_eq!(seen.last(), Some(&(2, 2)));
        // Told it is at full detail: one pass.
        let (_, report) = enhance(&Plain(4), &soft, 4.0, Options { detail: Detail::Full, sharpen: 0.0 }, &mut |_, _| true).unwrap();
        assert_eq!(report, Report { detail: 1, passes: 1 });
        // Told how far to shrink.
        let (_, report) = enhance(&Plain(4), &soft, 4.0, Options { detail: Detail::Shrink(2), sharpen: 0.5 }, &mut |_, _| true).unwrap();
        assert_eq!(report, Report { detail: 2, passes: 2 });
        // Stopped.
        assert!(enhance(&Plain(4), &soft, 4.0, Options::default(), &mut |_, _| false).is_err());
        assert_eq!(Detail::parse("auto"), Some(Detail::Auto));
        assert_eq!(Detail::parse("full"), Some(Detail::Full));
        assert_eq!(Detail::parse("3"), Some(Detail::Shrink(3)));
        assert_eq!(Detail::parse("5"), None);
    }

    #[test]
    fn transparency_comes_from_the_original() {
        let picture = RgbaImage::from_fn(80, 80, |x, y| image::Rgba([(x * 3) as u8, (y * 3) as u8, 7, if x < 40 { 255 } else { 0 }]));
        let (out, _) = enhance(&Plain(4), &DynamicImage::ImageRgba8(picture), 2.0, Options { detail: Detail::Full, sharpen: 0.0 }, &mut |_, _| true).unwrap();
        let out = out.to_rgba8();
        assert_eq!((out.width(), out.height()), (160, 160));
        assert_eq!(out.get_pixel(20, 80).0[3], 255);
        assert_eq!(out.get_pixel(140, 80).0[3], 0);
        // Opaque all over: no alpha channel is added.
        let opaque = RgbaImage::from_pixel(70, 70, image::Rgba([1, 2, 3, 255]));
        let (out, _) = enhance(&Plain(4), &DynamicImage::ImageRgba8(opaque), 2.0, Options::default(), &mut |_, _| true).unwrap();
        assert!(!out.color().has_alpha());
    }
}
