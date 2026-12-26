//! Speech recognition: Vosk (libvosk, Kaldi) with the model of a language (taunus-speech:
//! downloaded on the device, chosen in Settings). A loaded model is one `Stt` (dropping it frees
//! it); a `Rec` hears one question as it is spoken and tells what it heard and how sure it is
//! (`Heard::score`), which picks the language (`recognize`).
use std::path::Path;

#[cfg(stt)]
mod ffi {
    use std::os::raw::{c_char, c_float, c_int, c_short, c_void};
    #[link(name = "vosk")]
    extern "C" {
        pub fn vosk_set_log_level(level: c_int);
        pub fn vosk_model_new(path: *const c_char) -> *mut c_void;
        pub fn vosk_model_free(model: *mut c_void);
        pub fn vosk_recognizer_new(model: *mut c_void, rate: c_float) -> *mut c_void;
        pub fn vosk_recognizer_free(rec: *mut c_void);
        pub fn vosk_recognizer_set_words(rec: *mut c_void, words: c_int);
        pub fn vosk_recognizer_accept_waveform_s(
            rec: *mut c_void,
            data: *const c_short,
            len: c_int,
        ) -> c_int;
        pub fn vosk_recognizer_final_result(rec: *mut c_void) -> *const c_char;
    }
}

pub struct Stt {
    #[cfg(stt)]
    model: *mut std::os::raw::c_void,
}

// the model is only used from the thread that owns the Stt
unsafe impl Send for Stt {}

impl Stt {
    #[cfg(stt)]
    pub fn load(model: &Path) -> Result<Stt, String> {
        let p = std::ffi::CString::new(model.as_os_str().as_encoded_bytes())
            .map_err(|e| e.to_string())?;
        let m = unsafe {
            ffi::vosk_set_log_level(-1);
            ffi::vosk_model_new(p.as_ptr())
        };
        if m.is_null() {
            return Err(format!("could not load {}", model.display()));
        }
        Ok(Stt { model: m })
    }

    #[cfg(not(stt))]
    pub fn load(_model: &Path) -> Result<Stt, String> {
        Err("built without speech recognition".into())
    }
}

/// What one language's model heard.
#[derive(Debug, Default, Clone)]
pub struct Heard {
    pub text: String,
    /// seconds of speech it recognised words in, weighted by how sure it is of each word
    pub score: f32,
}

/// One question being recognised (fed while it is spoken).
pub struct Rec {
    #[cfg(stt)]
    rec: *mut std::os::raw::c_void,
}

unsafe impl Send for Rec {}

impl Rec {
    #[cfg(stt)]
    pub fn new(stt: &Stt) -> Result<Rec, String> {
        let rec = unsafe { ffi::vosk_recognizer_new(stt.model, 16000.0) };
        if rec.is_null() {
            return Err("speech recognition failed".into());
        }
        unsafe { ffi::vosk_recognizer_set_words(rec, 1) };
        Ok(Rec { rec })
    }

    #[cfg(not(stt))]
    pub fn new(_stt: &Stt) -> Result<Rec, String> {
        Err("built without speech recognition".into())
    }

    /// 16 kHz mono samples.
    pub fn feed(&mut self, _pcm: &[i16]) {
        #[cfg(stt)]
        for chunk in _pcm.chunks(8000) {
            unsafe {
                ffi::vosk_recognizer_accept_waveform_s(self.rec, chunk.as_ptr(), chunk.len() as i32)
            };
        }
    }

    pub fn finish(self) -> Heard {
        #[cfg(stt)]
        {
            let json =
                unsafe { std::ffi::CStr::from_ptr(ffi::vosk_recognizer_final_result(self.rec)) }
                    .to_string_lossy()
                    .into_owned();
            heard(&json)
        }
        #[cfg(not(stt))]
        Heard::default()
    }
}

#[cfg(stt)]
impl Drop for Rec {
    fn drop(&mut self) {
        unsafe { ffi::vosk_recognizer_free(self.rec) };
    }
}

#[cfg(stt)]
impl Drop for Stt {
    fn drop(&mut self) {
        unsafe { ffi::vosk_model_free(self.model) };
    }
}

/// Vosk's final result (with words:
/// `{"result":[{"conf":0.98,"start":0.6,"end":1.0,"word":"what"},..],"text":".."}`) -> "What is the
/// time" (it writes in lower case) and its score: Σ conf × duration of the words it knew. A model
/// of the wrong language hears few words, and those unsure.
#[cfg_attr(not(stt), allow(dead_code))]
pub fn heard(json: &str) -> Heard {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let mut words = Vec::new();
    let mut score = 0f32;
    for w in v["result"].as_array().into_iter().flatten() {
        let word = w["word"].as_str().unwrap_or("");
        if word.is_empty() || word == "[unk]" {
            continue;
        }
        words.push(word);
        let f = |k: &str| w[k].as_f64().unwrap_or(0.0) as f32;
        score += f("conf") * (f("end") - f("start")).max(0.0);
    }
    if words.is_empty() {
        // no word list: the text alone
        words =
            v["text"].as_str().unwrap_or("").split_whitespace().filter(|w| *w != "[unk]").collect();
    }
    let t = words.join(" ");
    let mut c = t.chars();
    let text = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    Heard { text, score }
}

#[cfg(test)]
mod tests {
    use super::heard;

    #[test]
    fn words_and_score() {
        let h = heard(
            r#"{"result":[{"conf":1.0,"end":1.0,"start":0.5,"word":"what"},
                {"conf":0.5,"end":2.0,"start":1.0,"word":"time"},
                {"conf":0.2,"end":2.5,"start":2.0,"word":"[unk]"}],
                "text":"what time [unk]"}"#,
        );
        assert_eq!(h.text, "What time");
        assert!((h.score - 1.0).abs() < 1e-6);
        let h = heard(r#"{"text" : ""}"#);
        assert_eq!((h.text.as_str(), h.score), ("", 0.0));
        assert_eq!(heard(r#"{"text":"hallo welt"}"#).text, "Hallo welt");
    }
}
