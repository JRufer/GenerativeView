// Taken from RePixel (https://github.com/JRufer/re-pixel, crates/upscale-burn/src/rrdb.rs, at
// commit 8376ce4), MIT OR Apache-2.0, with its `use` paths changed to fit this
// crate and one call added, marked "GenerativeView", that lets the card catch up
// every few blocks. See THIRD_PARTY_NOTICES.md.
//
//! RRDBNet on Burn: the residual-in-residual dense block network of ESRGAN (Wang et al., "ESRGAN: Enhanced
//! Super-Resolution Generative Adversarial Networks", arXiv 1809.00219), as Real-ESRGAN's `RealESRGAN_x4plus` weights
//! use it (Wang et al., "Real-ESRGAN", arXiv 2107.10833). Learned from the papers and from the published file's tensor
//! names and shapes (`conv_first`, `body.N.rdbM.convK`, `conv_body`, `conv_up1`, `conv_up2`, `conv_hr`, `conv_last`).
//!
//! - A dense block on `features` (64) channels: five 3×3 convolutions, each seeing the block's input and every earlier
//!   output side by side; the first four add `grow` (32) channels and are followed by a leaky ReLU (slope 0.2), the
//!   fifth returns to `features`. Its output, scaled by 0.2, is added to its input.
//! - A residual-in-residual block: three dense blocks in a row, the result scaled by 0.2 and added to the block's input.
//! - The network: a first convolution, the blocks (23 in the published file), a convolution whose output is added to
//!   the first's, then two nearest-neighbour doublings each followed by a convolution and a leaky ReLU, a further
//!   convolution with a leaky ReLU and the last convolution to RGB. Four times larger; only the 4× form (three input
//!   channels) is read.
//!
//! No layer normalises over the picture, so a tile's output depends only on pixels near it. The receptive field of
//! 347 stacked convolutions is far wider than the context tiles get, so tiles are blended across their overlap.

use super::weights::NetError;
use super::weights::{Conv, conv};
use burn::prelude::*;
use burn::tensor::TensorData;
use burn::tensor::activation::leaky_relu;
use burn::tensor::module::interpolate;
use burn::tensor::ops::{InterpolateMode, InterpolateOptions};
use safetensors::SafeTensors;

/// The leaky ReLU's slope below zero, and the scale of each residual branch, from the ESRGAN paper.
const SLOPE: f64 = 0.2;
const RESIDUAL: f64 = 0.2;
/// The dense blocks in one residual-in-residual block, and the convolutions in one dense block.
const DENSE_PER_BLOCK: usize = 3;
const CONVS_PER_DENSE: usize = 5;
/// The network's scale: only the 4× form is read.
const SCALE: usize = 4;

/// One dense block's five convolutions.
struct Dense {
    convs: Vec<Conv>,
}

/// The network, on one device.
pub(crate) struct Rrdb {
    first: Conv,
    blocks: Vec<Vec<Dense>>,
    body: Conv,
    up1: Conv,
    up2: Conv,
    hr: Conv,
    last: Conv,
}

/// The first dimension of `name`'s shape, or 0.
fn leading(st: &SafeTensors<'_>, name: &str) -> usize {
    st.tensor(name).ok().and_then(|t| t.shape().first().copied()).unwrap_or(0)
}

impl Rrdb {
    /// Whether the file's names are RRDBNet's (the first block's first dense convolution is there).
    pub(crate) fn recognises(bytes: &[u8]) -> bool {
        SafeTensors::deserialize(bytes).is_ok_and(|st| st.tensor("body.0.rdb1.conv1.weight").is_ok())
    }

    /// Builds the network from a safetensors file's bytes, checking every name, shape and type before anything is
    /// sent to `device`.
    pub(crate) fn from_safetensors(bytes: &[u8], device: &Device) -> Result<Rrdb, NetError> {
        let st = SafeTensors::deserialize(bytes).map_err(|_| NetError::NotSafetensors)?;
        let features = leading(&st, "conv_first.weight");
        let grow = leading(&st, "body.0.rdb1.conv1.weight");
        if features == 0 || grow == 0 {
            return Err(NetError::Missing("conv_first and body.0 (an RRDBNet)".to_owned()));
        }
        let first = conv(&st, "conv_first", features, 3, 3, device)?;
        let mut blocks = Vec::new();
        while st.tensor(&format!("body.{}.rdb1.conv1.weight", blocks.len())).is_ok() {
            let index = blocks.len();
            let mut dense = Vec::with_capacity(DENSE_PER_BLOCK);
            for d in 1..=DENSE_PER_BLOCK {
                let mut convs = Vec::with_capacity(CONVS_PER_DENSE);
                for k in 1..=CONVS_PER_DENSE {
                    let out = if k == CONVS_PER_DENSE { features } else { grow };
                    convs.push(conv(&st, &format!("body.{index}.rdb{d}.conv{k}"), out, features + (k - 1) * grow, 3, device)?);
                }
                dense.push(Dense { convs });
            }
            blocks.push(dense);
        }
        if blocks.is_empty() {
            return Err(NetError::Missing("body.0 (a residual-in-residual block)".to_owned()));
        }
        Ok(Rrdb {
            first,
            blocks,
            body: conv(&st, "conv_body", features, features, 3, device)?,
            up1: conv(&st, "conv_up1", features, features, 3, device)?,
            up2: conv(&st, "conv_up2", features, features, 3, device)?,
            hr: conv(&st, "conv_hr", features, features, 3, device)?,
            last: conv(&st, "conv_last", 3, features, 3, device)?,
        })
    }

    /// The network's scale.
    pub(crate) fn scale(&self) -> usize {
        SCALE
    }

    fn dense(block: &Dense, input: Tensor<4>) -> Tensor<4> {
        let mut seen = vec![input.clone()];
        let mut out = input.clone();
        for (k, c) in block.convs.iter().enumerate() {
            out = c.forward(Tensor::cat(seen.clone(), 1));
            if k + 1 < block.convs.len() {
                out = leaky_relu(out, SLOPE);
                seen.push(out.clone());
            }
        }
        out.mul_scalar(RESIDUAL) + input
    }

    /// `x`: `[1, 3, H, W]` RGB in 0..1. Returns `[1, 3, 4H, 4W]`, not clamped.
    fn forward(&self, x: Tensor<4>) -> Tensor<4> {
        let [_, _, h, w] = x.dims();
        let features = self.first.forward(x);
        let mut y = features.clone();
        for (i, block) in self.blocks.iter().enumerate() {
            let input = y.clone();
            for dense in block {
                y = Rrdb::dense(dense, y);
            }
            y = y.mul_scalar(RESIDUAL) + input;
            // GenerativeView: let the card catch up and hand memory back
            // every few blocks (see `super::settle`).
            if i % 4 == 3 {
                super::settle(&y.device());
            }
        }
        let y = self.body.forward(y) + features;
        let double = |t: Tensor<4>, size: [usize; 2]| interpolate(t, InterpolateOptions::new(InterpolateMode::Nearest).with_output_size(size));
        let y = leaky_relu(self.up1.forward(double(y, [h * 2, w * 2])), SLOPE);
        let y = leaky_relu(self.up2.forward(double(y, [h * 4, w * 4])), SLOPE);
        self.last.forward(leaky_relu(self.hr.forward(y), SLOPE))
    }

    /// RGB8 in (`w × h × 3` bytes), RGB8 at 4× out. The caller guards it: Burn may panic.
    pub(crate) fn upscale_rgb(&self, rgb: &[u8], w: usize, h: usize, device: &Device) -> Option<Vec<u8>> {
        let planar: Vec<f32> = (0..3).flat_map(|c| rgb.iter().skip(c).step_by(3).map(|v| f32::from(*v) / 255.0)).collect();
        let x = Tensor::<4>::from_data(TensorData::new(planar, [1, 3, h, w]), device);
        let y = self.forward(x).clamp(0.0, 1.0).mul_scalar(255.0).add_scalar(0.5);
        let (oh, ow) = (h * SCALE, w * SCALE);
        let y = y.reshape([3, oh * ow]).permute([1, 0]).reshape([oh * ow * 3]);
        let values = y.into_data().try_to_vec::<f32>().ok()?;
        Some(values.into_iter().map(|v| v as u8).collect())
    }
}
