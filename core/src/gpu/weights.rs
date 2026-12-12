//! Reading a network's weights from a safetensors file onto the graphics
//! card: the error type and the convolution the networks here share.
//!
//! After RePixel's `upscale-burn` (`net.rs` and `plksr.rs`), MIT OR
//! Apache-2.0. See THIRD_PARTY_NOTICES.md.

use burn::prelude::*;
use burn::tensor::TensorData;
use burn::tensor::module::conv2d;
use burn::tensor::ops::ConvOptions;
use safetensors::{Dtype, SafeTensors};

/// Why a weights file is not the network asked for.
#[allow(dead_code)]
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("the file is not a safetensors file")]
    NotSafetensors,
    #[error("the weights have no {0}")]
    Missing(String),
    #[error("{name} has shape {got:?}; this network needs {want:?}")]
    Shape { name: String, got: Vec<usize>, want: Vec<usize> },
    #[error("{0} is not stored as 32-bit floats")]
    Dtype(String),
    #[error("the last layer's {0} output channels are not 3 colours times a square scale")]
    Scale(usize),
}

/// A convolution's weight and bias, and its padding.
pub(crate) struct Conv {
    weight: Tensor<4>,
    bias: Tensor<1>,
    padding: usize,
}

impl Conv {
    pub(crate) fn forward(&self, x: Tensor<4>) -> Tensor<4> {
        let p = self.padding;
        conv2d(x, self.weight.clone(), Some(self.bias.clone()), ConvOptions::new([1, 1], [p, p], [1, 1], 1))
    }
}

/// One tensor's floats and shape, checked to be 32-bit floats.
fn read(st: &SafeTensors<'_>, name: &str) -> Result<(Vec<f32>, Vec<usize>), NetError> {
    let t = st.tensor(name).map_err(|_| NetError::Missing(name.to_owned()))?;
    if t.dtype() != Dtype::F32 {
        return Err(NetError::Dtype(name.to_owned()));
    }
    Ok((t.data().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(), t.shape().to_vec()))
}

fn expect(name: &str, got: &[usize], want: &[usize]) -> Result<(), NetError> {
    if got == want { Ok(()) } else { Err(NetError::Shape { name: name.to_owned(), got: got.to_vec(), want: want.to_vec() }) }
}

/// The convolution `prefix.weight` / `prefix.bias` with the weight shape
/// `[out, input, k, k]`, padded to keep size.
pub(crate) fn conv(st: &SafeTensors<'_>, prefix: &str, out: usize, input: usize, k: usize, device: &Device) -> Result<Conv, NetError> {
    let (w_name, b_name) = (format!("{prefix}.weight"), format!("{prefix}.bias"));
    let (weight, ws) = read(st, &w_name)?;
    let (bias, bs) = read(st, &b_name)?;
    expect(&w_name, &ws, &[out, input, k, k])?;
    expect(&b_name, &bs, &[out])?;
    Ok(Conv {
        weight: Tensor::<4>::from_data(TensorData::new(weight, [out, input, k, k]), device),
        bias: Tensor::<1>::from_data(TensorData::new(bias, [out]), device),
        padding: k / 2,
    })
}
