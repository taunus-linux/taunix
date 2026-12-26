//! Wake word detection with the openWakeWord models (Apache-2.0 code; the pretrained models are
//! CC BY-NC-SA 4.0), run by tract (pure Rust ONNX), so no onnxruntime on the device.
//!
//! Pipeline as in openWakeWord's `AudioFeatures` (streaming): 16 kHz int16 audio in steps of 1280
//! samples (80 ms) -> melspectrogram model on the last 1760 samples (8 new frames of 32 mel bins,
//! scaled x/10+2) -> embedding model on the last 76 mel frames (one 96-dim vector per step) ->
//! wake word model on the last 16 embeddings (a score 0..1).
use std::path::Path;
use tract_onnx::prelude::*;

pub const STEP: usize = 1280;
const MEL_IN: usize = STEP + 160 * 3;
const MEL_WINDOW: usize = 76;
const FEATURES: usize = 16;

type Plan = SimplePlan<TypedFact, Box<dyn TypedOp>, Graph<TypedFact, Box<dyn TypedOp>>>;

pub struct Wake {
    mel: Plan,
    emb: Plan,
    word: Plan,
    raw: Vec<f32>,
    mels: Vec<[f32; 32]>,
    feats: Vec<[f32; 96]>,
}

fn plan(path: &Path, shape: &[usize]) -> TractResult<Plan> {
    tract_onnx::onnx()
        .model_for_path(path)?
        .with_input_fact(0, f32::fact(shape).into())?
        .into_optimized()?
        .into_runnable()
}

impl Wake {
    /// `dir` holds melspectrogram.onnx, embedding_model.onnx and the wake word model `word`.
    pub fn load(dir: &Path, word: &str) -> TractResult<Wake> {
        Ok(Wake {
            mel: plan(&dir.join("melspectrogram.onnx"), &[1, MEL_IN])?,
            emb: plan(&dir.join("embedding_model.onnx"), &[1, MEL_WINDOW, 32, 1])?,
            word: plan(&dir.join(word), &[1, FEATURES, 96])?,
            raw: vec![0.0; MEL_IN],
            // openWakeWord starts its mel buffer with ones
            mels: vec![[1.0; 32]; MEL_WINDOW],
            feats: Vec::new(),
        })
    }

    /// Feed exactly [`STEP`] samples; the wake word score once enough audio has been seen.
    pub fn step(&mut self, pcm: &[i16]) -> TractResult<Option<f32>> {
        debug_assert_eq!(pcm.len(), STEP);
        self.raw.drain(..STEP);
        self.raw.extend(pcm.iter().map(|&s| s as f32));
        let input =
            tract_ndarray::Array2::from_shape_vec((1, MEL_IN), self.raw.clone())?.into_tensor();
        let out = self.mel.run(tvec!(input.into()))?;
        let spec = out[0].to_array_view::<f32>()?;
        for row in spec.iter().copied().collect::<Vec<f32>>().chunks_exact(32) {
            let mut m = [0f32; 32];
            for (d, s) in m.iter_mut().zip(row) {
                *d = s / 10.0 + 2.0;
            }
            self.mels.push(m);
        }
        let keep = self.mels.len().saturating_sub(MEL_WINDOW * 2);
        self.mels.drain(..keep);

        let window: Vec<f32> =
            self.mels[self.mels.len() - MEL_WINDOW..].iter().flatten().copied().collect();
        let input =
            tract_ndarray::Array4::from_shape_vec((1, MEL_WINDOW, 32, 1), window)?.into_tensor();
        let out = self.emb.run(tvec!(input.into()))?;
        let e: Vec<f32> = out[0].to_array_view::<f32>()?.iter().copied().collect();
        let mut f = [0f32; 96];
        f.copy_from_slice(&e[..96]);
        self.feats.push(f);
        let keep = self.feats.len().saturating_sub(FEATURES);
        self.feats.drain(..keep);
        if self.feats.len() < FEATURES {
            return Ok(None);
        }

        let input = tract_ndarray::Array3::from_shape_vec(
            (1, FEATURES, 96),
            self.feats.iter().flatten().copied().collect(),
        )?
        .into_tensor();
        let out = self.word.run(tvec!(input.into()))?;
        Ok(out[0].to_array_view::<f32>()?.iter().next().copied())
    }

    /// Forget recent audio (after a detection, so the same words do not trigger again).
    pub fn reset(&mut self) {
        self.feats.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, file: &str) -> Option<f32> {
        let audio = std::fs::read(dir.join(file)).ok()?;
        let mut w = Wake::load(dir, "hey_jarvis_v0.1.onnx").unwrap();
        let pcm: Vec<i16> =
            audio.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let t = std::time::Instant::now();
        let chunks: Vec<_> = pcm.chunks_exact(STEP).collect();
        let best = chunks.iter().filter_map(|c| w.step(c).unwrap()).fold(0f32, f32::max);
        eprintln!(
            "{file}: best {best:.3}, {:.2} ms per step",
            t.elapsed().as_secs_f64() * 1000.0 / chunks.len() as f64
        );
        Some(best)
    }

    /// Needs the models and test audio (16 kHz s16le raw) from the PC's model directory; skipped
    /// when they are not there.
    #[test]
    fn hears_the_wake_word() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../work/models/wake"));
        if let Some(b) = run(dir, "test-hey-jarvis.raw") {
            assert!(b > 0.5, "wake word: {b}");
        }
        if let Some(b) = run(dir, "test-other.raw") {
            assert!(b < 0.5, "other speech: {b}");
        }
    }
}
