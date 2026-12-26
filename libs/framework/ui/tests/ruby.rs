//! The Ruby binding (sdk/ruby/lib/taunus/ui.rb) against this build of the library:
//! sdk/ruby/test/ui_smoke.rb, in shot mode. Skipped without a `ruby` on the PATH.
use std::path::Path;
use std::process::Command;

#[test]
fn ruby_smoke() {
    if Command::new("ruby").arg("-v").output().is_err() {
        eprintln!("no ruby: skipped");
        return;
    }
    // next to target/<profile>/deps/ruby-<hash> (workspace builds), or in target/<profile> (this
    // crate's own)
    let exe = std::env::current_exe().unwrap();
    let deps = exe.parent().unwrap();
    let dirs = [deps, deps.parent().unwrap()];
    let lib = dirs.iter().map(|d| d.join("libtaunus_ui.so")).find(|l| l.is_file());
    let lib = lib.unwrap_or_else(|| {
        panic!("libtaunus_ui.so is not built in {} or its parent", deps.display())
    });
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sdk/ruby");
    let out = Command::new("ruby")
        .current_dir(&sdk)
        .args(["-Ilib", "test/ui_smoke.rb"])
        .env("TAUNUS_UI_LIB", &lib)
        .env("TAUNUS_SHOT", std::env::temp_dir().join("taunus-ui-ruby-smoke.png"))
        .env("TAUNUS_LANG", "en")
        .env_remove("TAUNUS_FORM_FACTOR")
        .output()
        .unwrap();
    let text =
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("ui smoke: ok"), "{text}");
}
