//! The models that can be downloaded, and where the installed ones are.
use std::path::PathBuf;

/// A model Chat can download and run.
pub struct Model {
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    /// bytes, for the download progress
    pub size: u64,
    /// extra request fields this model needs (e.g. Qwen3: answer without a thinking phase)
    pub extra: &'static str,
}

/// Best first. The default is the first one that is installed (or the first one, to download).
pub const MODELS: &[Model] = &[Model {
    name: "Qwen3 1.7B",
    file: "Qwen3-1.7B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3-1.7B-GGUF/resolve/main/Qwen3-1.7B-Q4_K_M.gguf",
    size: 1_107_409_472,
    extra: r#""chat_template_kwargs":{"enable_thinking":false}"#,
}];

/// Ask the kernel to read the installed model into the page cache (non-blocking readahead): a cold
/// start otherwise spends ~6 s reading 1.1 GB from flash.
pub fn prefetch() {
    use std::os::fd::AsRawFd;
    let Some(m) = installed() else { return };
    let path = models_dir().join(m.file);
    let f = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) => return eprintln!("prefetch: {}: {e}", path.display()),
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // WILLNEED starts readahead of the whole range and returns; read() it too so it is done
    // before we exit (the readahead would continue anyway, but this makes it measurable)
    unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, len as libc::off_t, libc::POSIX_FADV_WILLNEED) };
    let mut buf = vec![0u8; 1 << 20];
    let mut r = std::io::BufReader::new(f);
    while matches!(std::io::Read::read(&mut r, &mut buf), Ok(n) if n > 0) {}
}

pub fn models_dir() -> PathBuf {
    taunus_core::paths::data_dir().join("models")
}

/// The model to use: the first of [`MODELS`] that is on disk.
pub fn installed() -> Option<&'static Model> {
    MODELS.iter().find(|m| models_dir().join(m.file).is_file())
}
