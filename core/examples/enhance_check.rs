//! Run the whole on-device upscale as the app does, from the command line:
//!
//!     cargo run --release --example enhance_check -- <models dir> <model id> <picture> <factor> [detail] [denoise] [sharpen]
//!
//! `<models dir>` holds the model files as downloaded; `<model id>` is
//! general or anime. Writes `<picture>.<model>.png`.

use gvcore::sr::enhance::{enhance, Detail, Enlarger, Options};
use std::path::Path;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, id, picture, factor, rest @ ..] = args.as_slice() else {
        return Err("usage: enhance_check <models dir> <model id> <picture> <factor> [detail] [denoise] [sharpen]".into());
    };
    let info = gvcore::sr::model_info(id).ok_or("unknown model")?;
    let detail = rest.first().map_or(Some(Detail::Auto), |d| Detail::parse(d)).ok_or("detail is auto, full, or 2 to 4")?;
    let denoise: f32 = rest.get(1).map_or(Ok(1.0), |d| d.parse()).map_err(|_| "denoise is 0 to 1")?;
    let sharpen: f32 = rest.get(2).map_or(Ok(0.0), |d| d.parse()).map_err(|_| "sharpen is 0 to 1")?;
    let started = std::time::Instant::now();
    let model = gvcore::sr::Upscaler::load(&Path::new(dir).join(info.files[0].file))?;
    let model: Box<dyn Enlarger> = if denoise < 0.995 && info.files.len() > 1 {
        Box::new(model.blend(&gvcore::sr::Upscaler::load(&Path::new(dir).join(info.files[1].file))?, denoise)?)
    } else {
        Box::new(model)
    };
    println!("loaded {} in {:.1?}", info.files[0].file, started.elapsed());
    let source = gvcore::jxl::open(Path::new(picture))?;
    let started = std::time::Instant::now();
    let (big, report) = enhance(model.as_ref(), &source, factor.parse().map_err(|_| "factor is a number")?, Options { detail, sharpen }, &mut |_, _| true)?;
    println!("{} × {} to {} × {} in {:.1?}: detail {}×, {} pass(es)", source.width(), source.height(), big.width(), big.height(), started.elapsed(), report.detail, report.passes);
    let out = format!("{picture}.{id}.png");
    big.save(&out).map_err(|e| e.to_string())?;
    println!("wrote {out}");
    Ok(())
}
