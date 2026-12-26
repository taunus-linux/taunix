//! Phonemes from espeak-ng (as Piper's voices were trained on them): IPA, one clause per call, with
//! the clause's closing punctuation put back (it shapes the voice's pauses and intonation).
//! espeak-ng is not thread safe: only the speaker thread uses it.
#[cfg(tts)]
mod ffi {
    use std::ffi::{c_char, c_int, c_void};
    #[link(name = "espeak-ng")]
    extern "C" {
        pub fn espeak_Initialize(
            output: c_int,
            buflength: c_int,
            path: *const c_char,
            options: c_int,
        ) -> c_int;
        pub fn espeak_SetVoiceByName(name: *const c_char) -> c_int;
        pub fn espeak_TextToPhonemes(
            textptr: *mut *const c_void,
            textmode: c_int,
            phonememode: c_int,
        ) -> *const c_char;
    }
    pub const AUDIO_OUTPUT_RETRIEVAL: c_int = 1;
    pub const CHARS_UTF8: c_int = 1;
    pub const PHONEMES_IPA: c_int = 0x02;
}

/// The phonemes of `text` read with espeak-ng's voice `voice` (e.g. "en-us").
#[cfg(tts)]
pub fn phonemes(voice: &str, text: &str) -> Result<String, String> {
    use std::ffi::{c_void, CStr, CString};
    use std::sync::Once;
    static INIT: Once = Once::new();
    static mut RATE: i32 = -1;
    INIT.call_once(|| unsafe {
        RATE = ffi::espeak_Initialize(ffi::AUDIO_OUTPUT_RETRIEVAL, 0, std::ptr::null(), 0)
    });
    if unsafe { RATE } < 0 {
        return Err("espeak-ng could not start".into());
    }
    let v = CString::new(voice).map_err(|e| e.to_string())?;
    if unsafe { ffi::espeak_SetVoiceByName(v.as_ptr()) } != 0 {
        return Err(format!("espeak-ng has no voice {voice}"));
    }
    let t = CString::new(text.replace('\0', " ")).map_err(|e| e.to_string())?;
    let start = t.as_ptr() as usize;
    let mut p = t.as_ptr() as *const c_void;
    let mut out = String::new();
    while !p.is_null() {
        let from = p as usize - start;
        let ph = unsafe { ffi::espeak_TextToPhonemes(&mut p, ffi::CHARS_UTF8, ffi::PHONEMES_IPA) };
        let to = if p.is_null() { text.len() } else { (p as usize - start).min(text.len()) };
        if !ph.is_null() {
            out.push_str(&unsafe { CStr::from_ptr(ph) }.to_string_lossy());
        }
        if let Some(c) = closing(text.get(from..to).unwrap_or("")) {
            out.push(c);
        }
        out.push(' ');
    }
    Ok(out.trim_end().to_string())
}

#[cfg(not(tts))]
pub fn phonemes(_voice: &str, _text: &str) -> Result<String, String> {
    Err("built without espeak-ng".into())
}

/// The punctuation a clause ends with, if any. espeak-ng has read a little past it (the clause runs
/// into the next one's first letters), so: the last mark followed by a space or the end ("3.5" has
/// none).
#[cfg_attr(not(tts), allow(dead_code))]
fn closing(clause: &str) -> Option<char> {
    let c: Vec<char> = clause.chars().collect();
    (0..c.len())
        .rev()
        .find(|&i| ".,;:!?".contains(c[i]) && c.get(i + 1).is_none_or(|n| n.is_whitespace()))
        .map(|i| c[i])
}

#[cfg(test)]
mod tests {
    #[test]
    fn closing_punctuation() {
        assert_eq!(super::closing("Hello, "), Some(','));
        assert_eq!(super::closing("It is sunny.\n"), Some('.'));
        assert_eq!(super::closing("no end"), None);
        assert_eq!(super::closing("sunny. I"), Some('.'), "read past the end");
        assert_eq!(super::closing("wind 3.5 km"), None);
    }
}
