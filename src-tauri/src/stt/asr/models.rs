//! Model files for the streaming engines: where they live, whether they are installed, and how
//! to download them (resumable, then un-gzipped in place).

use crate::config::settings::SttEngineMode;
use crate::stt::download::{DownloadControl, ModelDownloadProgress, download_file_resumable};
use serde::Serialize;
use std::fs;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

/// Hugging Face revision of TelegramMessenger/TinyASR the URLs are pinned to (keep in step
/// with `tinyasr_url!`; a test checks they match).
#[cfg_attr(not(test), allow(dead_code))]
const TINYASR_HF_REV: &str = "fd84d0d9d53869464859e521b7e783ddae89f056";

/// One file a model needs.
#[derive(Debug, Clone, Copy)]
pub struct ModelFile {
    /// Path under the models folder, after decompression.
    pub path: &'static str,
    pub url: &'static str,
    pub gzipped: bool,
    pub approx_mb: u32,
}

/// A downloadable model for one engine.
#[derive(Debug, Clone, Copy)]
pub struct AsrModel {
    pub id: &'static str,
    pub engine: SttEngineMode,
    pub label: &'static str,
    pub languages: &'static str,
    pub files: &'static [ModelFile],
}

macro_rules! tinyasr_url {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/TelegramMessenger/TinyASR/resolve/",
            "fd84d0d9d53869464859e521b7e783ddae89f056",
            "/models/",
            $file
        )
    };
}

pub const TINYASR_VAD: ModelFile = ModelFile {
    path: "tinyasr/silero_vad.onnx",
    url: tinyasr_url!("silero_vad.onnx.gz"),
    gzipped: true,
    approx_mb: 2,
};

pub const TINYASR_EN_RU_UK: AsrModel = AsrModel {
    id: "tinyasr:en-ru-uk",
    engine: SttEngineMode::TinyAsr,
    label: "TinyASR en-ru-uk (INT4)",
    languages: "en, ru, uk",
    files: &[
        ModelFile {
            path: "tinyasr/en-ru-uk.tzf",
            url: tinyasr_url!("en-ru-uk.tzf.gz"),
            gzipped: true,
            approx_mb: 36,
        },
        TINYASR_VAD,
    ],
};

/// Moonshine Streaming tiny. Its runtime (C library + ONNX Runtime) and `.ort` files arrive in
/// Phase 2; until then this entry has no files and the engine reports that it is not built in.
pub const MOONSHINE_STREAMING_TINY: AsrModel = AsrModel {
    id: "moonshine:streaming-tiny",
    engine: SttEngineMode::MoonshineStreaming,
    label: "Moonshine Streaming tiny (English)",
    languages: "en",
    files: &[],
};

pub const CATALOG: &[AsrModel] = &[TINYASR_EN_RU_UK, MOONSHINE_STREAMING_TINY];

/// What Settings shows for a model.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AsrModelSpec {
    pub id: &'static str,
    pub engine: SttEngineMode,
    pub label: &'static str,
    pub languages: &'static str,
    pub approx_mb: u32,
    pub installed: bool,
    /// False while the engine itself is not built into this version.
    pub available: bool,
}

pub fn model_for_engine(engine: SttEngineMode) -> Option<&'static AsrModel> {
    CATALOG.iter().find(|m| m.engine == engine)
}

pub fn model_by_id(id: &str) -> Option<&'static AsrModel> {
    CATALOG.iter().find(|m| m.id == id)
}

pub fn file_path(models_dir: &Path, file: &ModelFile) -> PathBuf {
    models_dir.join(file.path)
}

pub fn is_installed(models_dir: &Path, model: &AsrModel) -> bool {
    !model.files.is_empty()
        && model
            .files
            .iter()
            .all(|f| file_path(models_dir, f).is_file())
}

pub fn list_models(models_dir: &Path) -> Vec<AsrModelSpec> {
    CATALOG
        .iter()
        .map(|m| AsrModelSpec {
            id: m.id,
            engine: m.engine,
            label: m.label,
            languages: m.languages,
            approx_mb: m.files.iter().map(|f| f.approx_mb).sum(),
            installed: is_installed(models_dir, m),
            available: !m.files.is_empty(),
        })
        .collect()
}

/// Un-gzips `src` into `dest` through a temporary file, so a crash never leaves half a model.
fn gunzip_atomic(src: &Path, dest: &Path) -> Result<(), String> {
    let tmp = dest.with_extension("unpack.tmp");
    {
        let input = fs::File::open(src).map_err(|e| format!("open {}: {e}", src.display()))?;
        let mut decoder = flate2::read::GzDecoder::new(BufReader::new(input));
        let output =
            fs::File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        let mut writer = BufWriter::new(output);
        std::io::copy(&mut decoder, &mut writer).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("unpack {}: {e}", src.display())
        })?;
    }
    fs::rename(&tmp, dest).map_err(|e| format!("finalize {}: {e}", dest.display()))?;
    let _ = fs::remove_file(src);
    Ok(())
}

/// Downloads every missing file of `model`, reporting progress across all of them.
pub async fn download_model<F>(
    client: &reqwest::Client,
    models_dir: &Path,
    model: &'static AsrModel,
    control: &DownloadControl,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(ModelDownloadProgress),
{
    if model.files.is_empty() {
        return Err(format!(
            "{} is not built into this version yet.",
            model.label
        ));
    }
    let total_mb: u64 = model.files.iter().map(|f| u64::from(f.approx_mb)).sum();
    let mut done_mb: u64 = 0;
    control.reset_for_start();

    for file in model.files {
        let dest = file_path(models_dir, file);
        if dest.is_file() {
            done_mb += u64::from(file.approx_mb);
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let download_to = if file.gzipped {
            dest.with_extension(format!(
                "{}.gz",
                dest.extension().and_then(|e| e.to_str()).unwrap_or("bin")
            ))
        } else {
            dest.clone()
        };
        let file_mb = u64::from(file.approx_mb);
        let base_mb = done_mb;
        let res = download_file_resumable(
            client,
            file.url,
            &download_to,
            control,
            |downloaded, total, status| {
                let file_fraction = total
                    .filter(|t| *t > 0)
                    .map(|t| downloaded as f64 / t as f64)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let percent = if total_mb == 0 {
                    0
                } else {
                    (((base_mb as f64 + file_fraction * file_mb as f64) / total_mb as f64) * 100.0)
                        .clamp(0.0, 100.0) as u8
                };
                on_progress(ModelDownloadProgress {
                    model_id: model.id.to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    percent,
                    done: false,
                    status: status.to_string(),
                    error: None,
                });
            },
        )
        .await;
        if let Err(err) = res {
            control.finish();
            let status = if control.is_cancelled() {
                "cancelled"
            } else {
                "error"
            };
            on_progress(ModelDownloadProgress {
                model_id: model.id.to_string(),
                downloaded_bytes: 0,
                total_bytes: None,
                percent: 0,
                done: true,
                status: status.to_string(),
                error: Some(err.clone()),
            });
            return Err(err);
        }
        if file.gzipped {
            let (src, dst) = (download_to.clone(), dest.clone());
            tokio::task::spawn_blocking(move || gunzip_atomic(&src, &dst))
                .await
                .map_err(|e| format!("unpack task failed: {e}"))??;
        }
        done_mb += file_mb;
    }
    control.finish();
    on_progress(ModelDownloadProgress {
        model_id: model.id.to_string(),
        downloaded_bytes: 0,
        total_bytes: None,
        percent: 100,
        done: true,
        status: "done".to_string(),
        error: None,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn catalog_has_one_model_per_streaming_engine() {
        assert_eq!(
            model_for_engine(SttEngineMode::TinyAsr).unwrap().id,
            "tinyasr:en-ru-uk"
        );
        assert!(model_for_engine(SttEngineMode::MoonshineStreaming).is_some());
        assert!(model_by_id("tinyasr:en-ru-uk").is_some());
        assert!(TINYASR_EN_RU_UK.files[0].url.contains(TINYASR_HF_REV));
    }

    #[test]
    fn installed_needs_every_file() {
        let dir = std::env::temp_dir().join("salescopilot-models-test");
        let _ = fs::remove_dir_all(&dir);
        assert!(!is_installed(&dir, &TINYASR_EN_RU_UK));
        fs::create_dir_all(dir.join("tinyasr")).unwrap();
        fs::write(dir.join("tinyasr/en-ru-uk.tzf"), b"x").unwrap();
        assert!(!is_installed(&dir, &TINYASR_EN_RU_UK));
        fs::write(dir.join("tinyasr/silero_vad.onnx"), b"x").unwrap();
        assert!(is_installed(&dir, &TINYASR_EN_RU_UK));
        assert!(
            !is_installed(&dir, &MOONSHINE_STREAMING_TINY),
            "no files yet"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gunzip_replaces_the_archive_with_its_contents() {
        let dir = std::env::temp_dir().join("salescopilot-gunzip-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let gz = dir.join("m.tzf.gz");
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(b"model-bytes").unwrap();
        fs::write(&gz, enc.finish().unwrap()).unwrap();
        let out = dir.join("m.tzf");
        gunzip_atomic(&gz, &out).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"model-bytes");
        assert!(!gz.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
