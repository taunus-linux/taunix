//! The command line of `cargo taunus new`: flags to a [`Plan`], then create it.
use super::{default_checkout, templates, wizard, Kind, Lang, Plan, Sdk, DEFAULT_GIT};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

pub fn run(args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return create(&parse(args)?);
    }
    if !std::io::stdin().is_terminal() {
        return Err(
            "which folder? cargo taunus new PATH (or run it in a terminal to be asked)".into()
        );
    }
    let Some(plan) = wizard::ask()? else { return Ok(()) };
    create(&plan)
}

fn parse(args: &[String]) -> Result<Plan, String> {
    let (mut path, mut id, mut sdk, mut lang, mut kind) = (None, None, None, Lang::Rust, Kind::App);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |what: &str| it.next().cloned().ok_or(format!("{what} needs a value"));
        match a.as_str() {
            "--id" => id = Some(value("--id")?),
            "--lang" => lang = Lang::parse(&value("--lang")?)?,
            "--kind" => kind = Kind::parse(&value("--kind")?)?,
            "--sdk-path" => sdk = Some(sdk_path(&value("--sdk-path")?)?),
            "--sdk-git" => sdk = Some(Sdk::Git(value("--sdk-git")?)),
            p if !p.starts_with('-') && path.is_none() => path = Some(PathBuf::from(p)),
            other => return Err(format!("unexpected \"{other}\"")),
        }
    }
    let path = path.ok_or("which folder? cargo taunus new PATH")?;
    let name =
        path.file_name().and_then(|n| n.to_str()).ok_or("the folder needs a name")?.to_string();
    let mut plan = Plan::new(kind, lang, path, &name);
    if let Some(id) = id {
        plan.app_id = id;
    }
    if kind == Kind::App {
        plan.sdk = Some(sdk.unwrap_or_else(|| Sdk::Git(DEFAULT_GIT.into())));
    } else if kind == Kind::Skill {
        // trying it on the PC needs the Ruby SDK's files
        plan.sdk = sdk.or_else(|| default_checkout().map(Sdk::Path));
    }
    Ok(plan)
}

fn sdk_path(dir: &str) -> Result<Sdk, String> {
    let root = Path::new(dir).canonicalize().map_err(|e| format!("--sdk-path {dir}: {e}"))?;
    Ok(Sdk::Path(root))
}

fn create(plan: &Plan) -> Result<(), String> {
    plan.write()?;
    println!(
        "created {} ({} in {}, app ID {}); try: {}",
        plan.dir.display(),
        plan.kind.label(),
        plan.lang.name(),
        plan.app_id,
        templates::next_steps(plan)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_sdk_path_is_named() {
        let args = ["x", "--sdk-path", "/nonexistent/sdk"].map(String::from);
        let e = parse(&args).unwrap_err();
        assert!(e.starts_with("--sdk-path /nonexistent/sdk: "), "{e}");
    }
}
