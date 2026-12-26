//! `cargo taunus new` in a terminal: one question after another, the project goes into ./<name>.
use super::{default_checkout, Kind, Lang, Plan, Sdk, DEFAULT_GIT};
use crate::names;
use inquire::validator::Validation;
use inquire::{Confirm, InquireError, Select, Text};
use std::fmt;
use std::path::PathBuf;

/// A choice with the text shown for it.
struct Choice<T>(T, &'static str);

impl<T> fmt::Display for Choice<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.1)
    }
}

fn pick<T: Copy>(question: &str, choices: Vec<Choice<T>>, help: &str) -> Result<T, InquireError> {
    Ok(Select::new(question, choices).with_help_message(help).prompt()?.0)
}

fn text(
    question: &str,
    default: &str,
    check: impl Fn(&str) -> Result<(), String> + Clone + 'static,
) -> Result<String, InquireError> {
    let validate = move |s: &str| {
        Ok(match check(s.trim()) {
            Ok(()) => Validation::Valid,
            Err(e) => Validation::Invalid(e.into()),
        })
    };
    Ok(Text::new(question)
        .with_default(default)
        .with_validator(validate)
        .prompt()?
        .trim()
        .to_string())
}

/// The plan, or None when the user stopped (Esc, Ctrl-C, or no at the end).
pub fn ask() -> Result<Option<Plan>, String> {
    match questions() {
        Ok(p) => Ok(p),
        Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => {
            println!("nothing created");
            Ok(None)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn questions() -> Result<Option<Plan>, InquireError> {
    let here = std::env::current_dir().map_err(InquireError::IO)?;
    println!("A new Taunus project in {}\n", here.display());
    let kind = pick(
        "What do you want to make?",
        vec![
            Choice(Kind::App, "GUI app — a window on the home screen"),
            Choice(
                Kind::Service,
                "Service — runs in the background, other programs talk to it over a socket",
            ),
            Choice(Kind::Skill, "Skill — Ruby the assistant can call to answer a question"),
        ],
        "↑↓ to move, Enter to choose, Esc to stop",
    )?;

    let base = here.clone();
    let name = text("Name (package and folder):", "", move |s| {
        names::check_package(s)?;
        if base.join(s).exists() {
            return Err(format!("{s} exists already here"));
        }
        Ok(())
    })?;
    // relative: it runs in the parent folder, and the next steps read "cd NAME"
    let mut plan = Plan::new(kind, Lang::Rust, PathBuf::from(&name), &name);

    plan.app_id = text("App ID (the D-Bus-style name):", &plan.app_id, names::check_app_id)?;
    if kind == Kind::App {
        plan.title = text("Display name (launcher and window title):", &plan.title, |s| {
            if s.is_empty() {
                Err("it needs a name".into())
            } else {
                Ok(())
            }
        })?;
    }

    let langs = kind.langs().iter().map(|&l| Choice(l, l.name())).collect();
    let hint = match kind {
        Kind::App => "the same window in each; C# windows come later",
        _ => "Ruby needs nothing more on the device; Rust and C# are built for it",
    };
    plan.lang = pick("Language:", langs, hint)?;

    match kind {
        Kind::Service => {
            plan.socket = text("Socket (in $XDG_RUNTIME_DIR):", &plan.socket, |s| {
                if s.is_empty() || s.contains('/') {
                    Err("a file name, without /".into())
                } else {
                    Ok(())
                }
            })?;
        }
        Kind::Skill => {
            plan.description = Text::new("What does it do, and when should the assistant use it?")
                .with_help_message("one or two sentences; the language model reads them to decide")
                .with_default(&plan.description)
                .prompt()?;
        }
        Kind::App => {}
    }

    if kind == Kind::Skill {
        plan.sdk = crate::new::default_checkout().map(Sdk::Path);
    }
    if kind == Kind::App {
        plan.sdk = Some(sdk(plan.lang)?);
    }

    println!("\n  {} in {}, {}", plan.kind.label(), plan.lang.name(), plan.app_id);
    println!("  {}/", plan.dir.display());
    for f in plan.files() {
        println!("    {f}");
    }
    if !Confirm::new("Create it?").with_default(true).prompt()? {
        println!("nothing created");
        return Ok(None);
    }
    Ok(Some(plan))
}

/// Where a GUI app's framework comes from.
fn sdk(lang: Lang) -> Result<Sdk, InquireError> {
    let checkout = default_checkout();
    let ask_path = |check: fn(&str) -> Result<(), String>| -> Result<Sdk, InquireError> {
        let default = checkout.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        let p = text("Taunus checkout:", &default, check)?;
        Ok(Sdk::Path(PathBuf::from(shellexpand(&p)).canonicalize().map_err(InquireError::IO)?))
    };
    if lang == Lang::Ruby {
        // the Ruby SDK and libtaunus_ui are files in a checkout
        return ask_path(|s| {
            let p = PathBuf::from(shellexpand(s));
            if p.join("sdk/ruby/lib/taunus/ui.rb").is_file() {
                Ok(())
            } else {
                Err(format!("{} is not a checkout of taunix", p.display()))
            }
        });
    }
    let from_git = pick(
        "Taunus framework from:",
        vec![
            Choice(true, "git (github.com/taunus-linux/taunix)"),
            Choice(false, "a checkout on this computer"),
        ],
        "a checkout builds offline and follows your changes",
    )?;
    if from_git {
        Ok(Sdk::Git(DEFAULT_GIT.into()))
    } else {
        ask_path(|s| {
            let p = PathBuf::from(shellexpand(s));
            if p.join("libs/framework/app").is_dir() {
                Ok(())
            } else {
                Err(format!("{} is not a checkout of taunix", p.display()))
            }
        })
    }
}

/// `~/x` → `$HOME/x`.
fn shellexpand(s: &str) -> String {
    match (s.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => s.to_string(),
    }
}
