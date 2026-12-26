//! Running other programs, and talking to the person at the terminal.
use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};

pub type Result<T> = std::result::Result<T, String>;

pub fn say(what: &str) {
    eprintln!("\x1b[1m== {what}\x1b[0m");
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

pub fn jobs() -> String {
    format!("-j{}", cores())
}

fn name(c: &Command) -> String {
    let mut s = c.get_program().to_string_lossy().into_owned();
    for a in c.get_args().take(4) {
        s += " ";
        s += &a.to_string_lossy();
    }
    s
}

/// Run to the end, output on the terminal.
pub fn run(c: &mut Command) -> Result<()> {
    let st = c.status().map_err(|e| format!("{}: {e}", name(c)))?;
    st.success().then_some(()).ok_or_else(|| format!("{} failed ({st})", name(c)))
}

/// Standard output of a command that must succeed (errors go to the terminal).
pub fn output(c: &mut Command) -> Result<String> {
    let o = c.stderr(Stdio::inherit()).output().map_err(|e| format!("{}: {e}", name(c)))?;
    if !o.status.success() {
        return Err(format!("{} failed ({})", name(c), o.status));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

/// Did it succeed? Nothing is shown.
pub fn quiet(c: &mut Command) -> bool {
    c.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn found(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// cargo in `dir` (its .cargo/config.toml applies), without what our own `cargo run` put in the
/// environment.
pub fn cargo(dir: &Path) -> Command {
    let mut c = Command::new("cargo");
    c.current_dir(dir);
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy();
        if k.starts_with("CARGO_PKG_")
            || k.starts_with("CARGO_MANIFEST_")
            || k.starts_with("TAUNUS_GOOGLE_")
        {
            c.env_remove(k.as_ref());
        }
    }
    c
}

pub fn sha256_file(p: &Path) -> Result<String> {
    let out = output(Command::new("sha256sum").arg(p))?;
    out.split_whitespace()
        .next()
        .map(String::from)
        .ok_or_else(|| format!("sha256sum {}: no output", p.display()))
}

/// Held while building; released when the process ends.
pub fn lock(path: &Path) -> Result<File> {
    let f = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.try_lock().map_err(|_| format!("another cargo xtask is running ({})", path.display()))?;
    Ok(f)
}
