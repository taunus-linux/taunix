//! The skills that may run: signed by us (taunus-skills-api `verify`) with a valid manifest. The
//! image's skills, and in debug builds also the user's (`~/.local/share/taunus/skills/<id>/`, for
//! development; signed all the same).
use crate::manifest::{self, Skill};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn roots() -> Vec<PathBuf> {
    let mut r = vec![PathBuf::from(taunus_skills_api::SYSTEM_DIR)];
    if taunus_core::DEBUG_BUILD {
        r.push(taunus_core::paths::data_dir().join("skills"));
    }
    r
}

/// A bundle, if it is ours and well-formed.
pub fn load(dir: &Path, key: &[u8; 32]) -> Result<Skill, String> {
    taunus_skills_api::verify::bundle(dir, key)?;
    let text = std::fs::read_to_string(dir.join(taunus_skills_api::MANIFEST))
        .map_err(|e| e.to_string())?;
    manifest::parse(dir, &text)
}

/// Every loadable skill in `roots` (the first of an id wins); the refused ones are logged once per
/// change.
pub fn scan(roots: &[PathBuf], key: &[u8; 32], refused: &mut Vec<String>) -> Vec<Skill> {
    let mut out: Vec<Skill> = Vec::new();
    let mut now_refused = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        let mut dirs: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            match load(&d, key) {
                Ok(s) if !out.iter().any(|o| o.id == s.id || o.short == s.short) => out.push(s),
                Ok(s) => now_refused.push(format!("{}: {} is there already", d.display(), s.id)),
                Err(e) => now_refused.push(format!("{}: {e}", d.display())),
            }
        }
    }
    for r in &now_refused {
        if !refused.contains(r) {
            eprintln!("taunus-skillsd: refused {r}");
        }
    }
    *refused = now_refused;
    out
}

/// The tools for the assistants (`{"tools": true}`).
pub fn tools(skills: &[Skill]) -> Vec<Value> {
    skills
        .iter()
        .flat_map(|s| {
            s.tools.iter().map(move |t| {
                json!({"name": format!("{}__{}", s.short, t.name), "description": t.description,
                    "input_schema": t.input_schema, "effect": t.effect, "skill": s.name})
            })
        })
        .collect()
}

/// The skill and tool of a model's tool name.
pub fn find<'a>(skills: &'a [Skill], name: &str) -> Option<(&'a Skill, &'a str)> {
    let (short, tool) = name.split_once("__")?;
    let s = skills.iter().find(|s| s.short == short)?;
    s.tools.iter().find(|t| t.name == tool).map(|t| (s, t.name.as_str()))
}
