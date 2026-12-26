//! A Piper voice: VITS in ONNX (run by onnxruntime through `ort`), its config (`<voice>.onnx.json`:
//! sample rate, espeak-ng voice, phoneme → id map, noise and length scales).
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub struct Config {
    pub rate: u32,
    /// espeak-ng's voice; None: the voice reads letters (phoneme_type "text")
    pub espeak: Option<String>,
    ids: HashMap<char, Vec<i64>>,
    scales: [f32; 3],
}

impl Config {
    pub fn parse(json: &str) -> Result<Config, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("voice config: {e}"))?;
        let ids = v["phoneme_id_map"]
            .as_object()
            .ok_or("voice config: no phoneme_id_map")?
            .iter()
            .filter_map(|(k, ids)| {
                let mut ch = k.chars();
                let c = ch.next().filter(|_| ch.next().is_none())?;
                Some((c, ids.as_array()?.iter().filter_map(Value::as_i64).collect()))
            })
            .collect();
        let inf = &v["inference"];
        let f = |k: &str, d: f64| inf[k].as_f64().unwrap_or(d) as f32;
        Ok(Config {
            rate: v["audio"]["sample_rate"].as_u64().unwrap_or(22050) as u32,
            espeak: (v["phoneme_type"].as_str() != Some("text"))
                .then(|| v["espeak"]["voice"].as_str().unwrap_or("en-us").to_string()),
            ids,
            scales: [f("noise_scale", 0.667), f("length_scale", 1.0), f("noise_w", 0.8)],
        })
    }

    /// Piper's input: start, then every known phoneme followed by the pad, then the end.
    pub fn ids(&self, phonemes: &str) -> Vec<i64> {
        let id = |c: char| self.ids.get(&c).cloned().unwrap_or_default();
        let pad = id('_');
        let mut out = id('^');
        out.extend(&pad);
        for c in phonemes.chars() {
            if let Some(i) = self.ids.get(&c) {
                out.extend(i);
                out.extend(&pad);
            }
        }
        out.extend(id('$'));
        out
    }
}

pub struct Voice {
    pub cfg: Config,
    session: ort::session::Session,
}

impl Voice {
    pub fn load(model: &Path, config: &Path) -> Result<Voice, String> {
        let cfg = Config::parse(&std::fs::read_to_string(config).map_err(|e| e.to_string())?)?;
        if !runtime() {
            return Err("onnxruntime is not installed".into());
        }
        let session = ort::session::Session::builder()
            .and_then(|b| b.with_intra_threads(4))
            .and_then(|b| b.commit_from_file(model))
            .map_err(|e| format!("voice {}: {e}", model.display()))?;
        Ok(Voice { cfg, session })
    }

    /// One piece of speech as 16-bit samples at `cfg.rate`.
    pub fn synth(&mut self, phonemes: &str) -> Result<Vec<i16>, String> {
        use ort::value::Tensor;
        let ids = self.cfg.ids(phonemes);
        let n = ids.len();
        if n <= 3 {
            return Ok(Vec::new());
        }
        let e = |e: ort::Error| e.to_string();
        let out = self
            .session
            .run(ort::inputs![
                "input" => Tensor::from_array(([1usize, n], ids)).map_err(e)?,
                "input_lengths" => Tensor::from_array(([1usize], vec![n as i64])).map_err(e)?,
                "scales" => Tensor::from_array(([3usize], self.cfg.scales.to_vec())).map_err(e)?,
            ])
            .map_err(e)?;
        let (_, a) = out[0].try_extract_tensor::<f32>().map_err(e)?;
        Ok(a.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16).collect())
    }
}

/// libonnxruntime is there and new enough (ort panics, and so kills us, when it is not).
fn runtime() -> bool {
    use std::sync::OnceLock;
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let lib = std::ffi::CString::new(LIB).unwrap();
        let h = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if h.is_null() {
            return false;
        }
        let sym = unsafe { libc::dlsym(h, c"OrtGetApiBase".as_ptr()) };
        if sym.is_null() {
            return false;
        }
        // OrtApiBase { GetApi, GetVersionString }
        #[repr(C)]
        struct Base {
            _get_api: *const libc::c_void,
            version: unsafe extern "C" fn() -> *const libc::c_char,
        }
        let get: unsafe extern "C" fn() -> *const Base = unsafe { std::mem::transmute(sym) };
        let v =
            unsafe { std::ffi::CStr::from_ptr(((*get()).version)()) }.to_string_lossy().to_string();
        let minor = v.split('.').nth(1).and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
        if minor < ort::MINOR_VERSION {
            eprintln!("taunus-voice: onnxruntime {v} is too old for spoken answers");
            return false;
        }
        if let Err(e) = ort::init_from(LIB).commit() {
            eprintln!("taunus-voice: onnxruntime: {e}");
        }
        true
    })
}

const LIB: &str = "libonnxruntime.so.1";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_like_piper() {
        let c = Config::parse(
            r#"{"audio":{"sample_rate":16000},"espeak":{"voice":"de"},
            "phoneme_id_map":{"_":[0],"^":[1],"$":[2]," ":[3],"a":[14],"ˈ":[120]}}"#,
        )
        .unwrap();
        assert_eq!((c.rate, c.espeak.as_deref()), (16000, Some("de")));
        assert_eq!(c.ids("ˈa a?"), [1, 0, 120, 0, 14, 0, 3, 0, 14, 0, 2], "unknown ? is left out");
        assert_eq!(c.scales, [0.667, 1.0, 0.8]);
    }
}
