//! Moonshine Streaming (moonshine-ai) as a [`StreamingAsr`] engine.
//!
//! Phase 2 links the moonshine-ai C library (prebuilt for Windows x64, ONNX Runtime) through
//! bindgen and loads `MOONSHINE_MODEL_ARCH_TINY_STREAMING` from `encoder_model.ort`,
//! `decoder_model_merged.ort` and `tokenizer.bin`. Transcript lines marked `is_complete`
//! become `Commit` + `EndOfTurn { p: 1.0 }`. Until then, choosing it explains that it is not
//! built in yet.

use super::AsrEngine;
use std::path::Path;

pub struct MoonshineEngine;

impl MoonshineEngine {
    pub fn load(_models_dir: &Path) -> Result<Box<dyn AsrEngine>, String> {
        Err(
            "Moonshine Streaming is not built into this version yet (planned for Phase 2). \
             Switch the speech engine to TinyASR in Settings -> Audio & Speech."
                .to_string(),
        )
    }
}
