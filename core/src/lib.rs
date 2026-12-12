//! GenerativeView core: reads generation metadata out of AI images, keeps a
//! searchable index of a folder in step with the disk, and serves thumbnails.

pub mod audience;
pub mod clip;
pub mod dates;
pub mod detect;
pub mod db;
pub mod dupes;
pub mod engine;
pub mod ffi;
pub mod fsnav;
pub mod index;
pub mod jxl;
pub mod meta;
pub mod nn;
pub mod notes;
pub mod sam;
pub mod sr;
pub mod taste;
pub mod thumbs;
pub mod tiles;
pub mod upscale;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod works;
