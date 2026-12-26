//! The C# and Ruby bindings in sdk/ are generated from the api.toml files listed in sdk/apis.txt
//! (tools/apigen). Run before the tests and the image, so a new build never ships bindings that
//! differ from the services.
use crate::config::Config;
use crate::run::{self, say, Result};
use crate::stamp::{Hash, Stamps};

/// Regenerate when the api.toml files, the generator or the generated files changed.
pub fn generate(c: &Config, force: bool) -> Result<()> {
    let list = c.root.join("sdk/apis.txt");
    let text = std::fs::read_to_string(&list).map_err(|e| format!("{}: {e}", list.display()))?;
    let mut h = Hash::default();
    h.path(&c.root.join("tools/apigen"))?.path(&list)?;
    for api in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        h.path(&c.root.join(api))?;
    }
    h.path(&c.root.join("sdk/csharp/src"))?.path(&c.root.join("sdk/ruby/lib"))?;
    let (h, stamps) = (h.finish(), Stamps::new(&c.base));
    if !force && stamps.same("sdk", &h) {
        say("sdk bindings up to date");
        return Ok(());
    }
    say("sdk bindings (C#, Ruby) from the api.toml files");
    let manifest = c.root.join("tools/apigen/Cargo.toml");
    for (lang, out) in [("csharp", "sdk/csharp/src"), ("ruby", "sdk/ruby/lib")] {
        run::run(
            run::cargo(&c.root)
                .env("CARGO_TARGET_DIR", c.base.join("cargo-target/apigen"))
                .args(["run", "--release", &run::jobs(), "--manifest-path"])
                .arg(&manifest)
                .args(["--", lang, out, "@sdk/apis.txt"]),
        )?;
    }
    // generating changes the generated files: stamp what is there now
    let mut after = Hash::default();
    after.path(&c.root.join("tools/apigen"))?.path(&list)?;
    for api in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        after.path(&c.root.join(api))?;
    }
    after.path(&c.root.join("sdk/csharp/src"))?.path(&c.root.join("sdk/ruby/lib"))?;
    stamps.save("sdk", &after.finish())
}
