//! Parakeet TDT (NVIDIA NeMo) speech engine on sherpa-onnx (ONNX Runtime, in process): model catalog, download and transcription.

use crate::audio::SAMPLE_RATE;
use crate::config::Config;
use crate::download::RemoteFile;
use anyhow::{Context, Result, bail};
use sherpa_onnx::{OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct ParakeetModel {
    pub id: &'static str,
    pub label: &'static str,
    /// Short advantage / disadvantage, shown in Settings and by `dictee models`
    pub note: &'static str,
    /// Folder name under the models folder. It is the name of the sherpa-onnx release archive, so a folder unpacked by another
    /// program (for example the personal assistant avatar) can be used as it is.
    pub dir_name: &'static str,
    pub encoder: RemoteFile,
    pub decoder: RemoteFile,
    pub joiner: RemoteFile,
    pub tokens: RemoteFile,
    /// Rough RAM use while loaded
    pub ram_gb: f32,
}

impl ParakeetModel {
    pub fn files(&self) -> [&RemoteFile; 4] {
        [&self.encoder, &self.decoder, &self.joiner, &self.tokens]
    }

    pub fn total_mb(&self) -> u64 {
        self.files().iter().map(|f| f.size).sum::<u64>() / 1_000_000
    }
}

const REPO: &str = "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const REVISION: &str = "ed5d745623472f97cfc2e6c2916ee248798fc5a8";

const fn file(name: &'static str, size: u64, sha256: &'static str) -> RemoteFile {
    RemoteFile { repo: REPO, revision: REVISION, name, size, sha256 }
}

pub const MODELS: &[ParakeetModel] = &[ParakeetModel {
    id: "parakeet-tdt-v3",
    label: "TDT 0.6B v3",
    note: "25 European languages, about 0.5 s for one sentence on a CPU",
    dir_name: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
    encoder: file("encoder.int8.onnx", 652_282_294, "1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479"),
    decoder: file("decoder.int8.onnx", 11_845_274, "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5"),
    joiner: file("joiner.int8.onnx", 6_355_277, "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98"),
    tokens: file("tokens.txt", 93_939, "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d"),
    ram_gb: 1.2,
}];

pub fn find(id: &str) -> Result<&'static ParakeetModel> {
    MODELS.iter().find(|m| m.id == id).with_context(|| format!("unknown Parakeet model '{id}'"))
}

/// True when all files of the model are in `dir` (the folder of this model, see `Config::parakeet_dir`).
pub fn model_ready(dir: &Path, id: &str) -> bool {
    find(id).map(|m| m.files().iter().all(|f| f.is_in(dir))).unwrap_or(false)
}

/// Downloads the missing files of the model into `dir`. `progress` gets `(bytes_done, bytes_total)` over all of them.
pub fn download(dir: &Path, id: &str, mut progress: impl FnMut(u64, u64)) -> Result<()> {
    let model = find(id)?;
    let missing: Vec<&RemoteFile> = model.files().into_iter().filter(|f| !f.is_in(dir)).collect();
    let total: u64 = missing.iter().map(|f| f.size).sum();
    let mut base = 0u64;
    for f in missing {
        f.fetch_into(dir, |done, _| progress(base + done, total))?;
        base += f.size;
    }
    progress(total, total);
    Ok(())
}

struct Loaded {
    /// Model folder and thread count the recognizer was created for
    key: String,
    recognizer: OfflineRecognizer,
}

/// The loaded recognizer, shared with the warm-up thread.
#[derive(Clone, Default)]
pub struct Engine {
    loaded: Arc<Mutex<Option<Loaded>>>,
}

/// Measured on a 14-core laptop CPU: 4 threads need 0.4 s for a sentence, 8 threads 0.9 s.
const AUTO_MAX_THREADS: i32 = 4;

/// Threads for the model: the own setting, or the general CPU thread setting limited to what makes Parakeet fast.
pub fn threads(cfg: &Config) -> i32 {
    if cfg.parakeet.threads > 0 { cfg.parakeet.threads } else { cfg.threads.clamp(1, AUTO_MAX_THREADS) }
}

fn key(dir: &Path, threads: i32) -> String {
    format!("{}|{threads}", dir.display())
}

fn load(dir: &Path, id: &str, threads: i32) -> Result<OfflineRecognizer> {
    let model = find(id)?;
    if !model_ready(dir, id) {
        bail!("Parakeet model '{id}' is not in {} - open Settings and download it, or set its folder", dir.display());
    }
    let path = |f: &RemoteFile| -> Result<Option<String>> { Ok(Some(dir.join(f.name).to_str().context("bad model path")?.to_string())) };
    let config = OfflineRecognizerConfig {
        model_config: OfflineModelConfig {
            transducer: OfflineTransducerModelConfig {
                encoder: path(&model.encoder)?,
                decoder: path(&model.decoder)?,
                joiner: path(&model.joiner)?,
            },
            tokens: path(&model.tokens)?,
            num_threads: threads,
            provider: Some("cpu".into()),
            model_type: Some("nemo_transducer".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    OfflineRecognizer::create(&config).context("cannot load the Parakeet model (files damaged?)")
}

impl Engine {
    /// Loads the model for `cfg` when it is not loaded, and gives the lock that holds it.
    fn ensure_loaded(&self, cfg: &Config) -> Result<std::sync::MutexGuard<'_, Option<Loaded>>> {
        let dir = cfg.parakeet_dir(&cfg.parakeet.model);
        let threads = threads(cfg);
        let wanted = key(&dir, threads);
        let mut slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().map(|l| l.key.as_str()) != Some(wanted.as_str()) {
            *slot = None; // free the old model before the new one is loaded
            *slot = Some(Loaded { key: wanted, recognizer: load(&dir, &cfg.parakeet.model, threads)? });
        }
        Ok(slot)
    }

    /// Frees the model (about 1.2 GB), for example when another engine is selected.
    pub fn unload(&self) {
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Loads the model in the background while the user speaks (about 2 s the first time), so the result comes at once.
    pub fn prewarm(&self, cfg: Config) {
        let me = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = me.ensure_loaded(&cfg).map(drop) {
                eprintln!("dictee: Parakeet warm-up failed: {e:#}"); // the dictation itself reports it to the user
            }
        });
    }

    /// Transcribes 16 kHz mono samples. The language is detected by the model; `cfg.language` is not used.
    pub fn transcribe(&self, cfg: &Config, samples: &[f32]) -> Result<String> {
        // One lock for load and use: a late warm-up thread cannot change the model in between.
        let slot = self.ensure_loaded(cfg)?;
        let recognizer = &slot.as_ref().context("the Parakeet model is not loaded")?.recognizer;
        let stream = recognizer.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        recognizer.decode(&stream);
        Ok(stream.get_result().map(|r| r.text).unwrap_or_default())
    }
}

/// Folder of a model that another program already downloaded, when it is complete (offered in Settings as a shortcut).
pub fn find_shared(id: &str) -> Option<PathBuf> {
    let model = find(id).ok()?;
    let candidate = dirs::home_dir()?.join(".personal-assistant").join("data").join("models").join(model.dir_name);
    model_ready(&candidate, id).then_some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_complete() {
        for m in MODELS {
            assert_eq!(find(m.id).unwrap().dir_name, m.dir_name);
            for f in m.files() {
                assert_eq!(f.sha256.len(), 64);
                assert!(f.size > 0);
            }
            assert!(m.total_mb() > 600 && m.total_mb() < 700);
        }
        assert!(find("nope").is_err());
    }

    #[test]
    fn ready_needs_every_file_with_its_exact_size() {
        let dir = tempfile::tempdir().unwrap();
        let m = &MODELS[0];
        assert!(!model_ready(dir.path(), m.id));
        for f in m.files() {
            // Sparse files: the size is right, no disk space is used.
            std::fs::File::create(dir.path().join(f.name)).unwrap().set_len(f.size).unwrap();
        }
        assert!(model_ready(dir.path(), m.id));
        std::fs::File::create(dir.path().join(m.tokens.name)).unwrap().set_len(10).unwrap();
        assert!(!model_ready(dir.path(), m.id), "a cut file is not ready");
        assert!(!model_ready(dir.path(), "nope"));
    }

    #[test]
    fn automatic_threads_are_limited_and_an_own_value_wins() {
        let mut cfg = Config { threads: 8, ..Config::default() };
        assert_eq!(threads(&cfg), 4, "more than 4 threads make Parakeet slower");
        cfg.threads = 2;
        assert_eq!(threads(&cfg), 2);
        cfg.parakeet.threads = 6;
        assert_eq!(threads(&cfg), 6);
    }

    #[test]
    fn unload_without_a_loaded_model_is_harmless() {
        let engine = Engine::default();
        engine.unload();
        assert!(engine.loaded.lock().unwrap().is_none());
    }

    #[test]
    fn missing_model_names_the_folder_and_what_to_do() {
        let cfg = Config { models_dir: "/nonexistent/models".into(), stt_engine: "parakeet".into(), ..Config::default() };
        let err = Engine::default().transcribe(&cfg, &[0.1; 16000]).unwrap_err().to_string();
        assert!(err.contains("/nonexistent/models") && err.contains("Settings"), "{err}");
    }

    /// Real model: `DICTEE_TEST_PARAKEET_DIR=<model folder> cargo test parakeet -- --ignored`
    #[test]
    #[ignore = "needs the downloaded model"]
    fn transcribes_real_speech() {
        let dir = std::env::var("DICTEE_TEST_PARAKEET_DIR").expect("set DICTEE_TEST_PARAKEET_DIR");
        let mut cfg = Config { stt_engine: "parakeet".into(), ..Config::default() };
        cfg.model_dirs.insert(MODELS[0].id.into(), dir);
        if let Ok(threads) = std::env::var("DICTEE_TEST_THREADS") {
            cfg.parakeet.threads = threads.parse().unwrap();
        }
        let wav = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/audio/en_plain.wav");
        let samples = crate::audio::read_wav(std::path::Path::new(wav)).unwrap();
        let engine = Engine::default();
        let started = std::time::Instant::now();
        let text = engine.transcribe(&cfg, &samples).unwrap().to_lowercase();
        let first = started.elapsed();
        assert!(text.contains("kubernetes") && text.contains("deployment"), "{text}");
        // The model stays loaded: the next dictation does not pay for the load again.
        let started = std::time::Instant::now();
        assert_eq!(engine.transcribe(&cfg, &samples).unwrap().to_lowercase(), text);
        let second = started.elapsed();
        eprintln!("first call (with load) {first:?}, second call {second:?}, audio {:.1} s", samples.len() as f32 / 16000.0);
        assert!(second < first);
    }

    /// Real model: the warm-up thread loads the model, and a transcription that starts meanwhile waits for it.
    #[test]
    #[ignore = "needs the downloaded model"]
    fn warm_up_loads_the_model_for_the_next_transcription() {
        let dir = std::env::var("DICTEE_TEST_PARAKEET_DIR").expect("set DICTEE_TEST_PARAKEET_DIR");
        let mut cfg = Config { stt_engine: "parakeet".into(), ..Config::default() };
        cfg.model_dirs.insert(MODELS[0].id.into(), dir);
        let wav = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/audio/en_plain.wav");
        let samples = crate::audio::read_wav(std::path::Path::new(wav)).unwrap();
        let engine = Engine::default();
        engine.prewarm(cfg.clone());
        std::thread::sleep(std::time::Duration::from_millis(100)); // the user speaks; the warm-up holds the lock
        let text = engine.transcribe(&cfg, &samples).unwrap().to_lowercase();
        assert!(text.contains("kubernetes"), "{text}");
        assert!(engine.loaded.lock().unwrap().is_some());
        engine.unload();
        assert!(engine.loaded.lock().unwrap().is_none());
    }
}
