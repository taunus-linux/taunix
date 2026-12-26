//! The files of each kind of project in each language, and how a plan fills their placeholders.
use super::{Kind, Lang, Plan, Sdk};
use crate::names;

/// (destination path (placeholders allowed), template text, executable?)
pub type File = (&'static str, &'static str, bool);

macro_rules! t {
    ($p:literal) => {
        include_str!(concat!("../../template/", $p))
    };
}

const APP_UI: &[File] = &[
    ("ui/app.slint", t!("app/app.slint"), false),
    ("lang/en.json", t!("app/en.json"), false),
    ("lang/template.json", t!("app/en.json"), false),
];

pub fn files(kind: Kind, lang: Lang) -> Vec<File> {
    let own: &[File] = match (kind, lang) {
        (Kind::App, Lang::Rust) => &[
            ("Cargo.toml", t!("app/rust/Cargo.toml"), false),
            ("build.rs", t!("app/rust/build.rs"), false),
            ("src/main.rs", t!("app/rust/main.rs"), false),
            (".gitignore", t!("app/rust/gitignore"), false),
        ],
        // the same window and texts as the Rust app; libtaunus_ui runs them
        (Kind::App, Lang::Ruby) => &[
            ("app.rb", t!("app/ruby/app.rb"), false),
            ("run.sh", t!("app/ruby/run.sh"), true),
            ("README.md", t!("app/ruby/README.md"), false),
            (".gitignore", t!("app/ruby/gitignore"), false),
        ],
        (Kind::App, Lang::CSharp) => &[],
        (Kind::Service, Lang::Rust) => &[
            ("Cargo.toml", t!("service/rust/Cargo.toml"), false),
            ("src/main.rs", t!("service/rust/main.rs"), false),
            (".gitignore", t!("service/rust/gitignore"), false),
        ],
        (Kind::Service, Lang::Ruby) => &[
            ("service.rb", t!("service/ruby/service.rb"), false),
            (".gitignore", t!("service/ruby/gitignore"), false),
        ],
        (Kind::Service, Lang::CSharp) => &[
            ("{pascal}.csproj", t!("service/csharp/csproj"), false),
            ("Program.cs", t!("service/csharp/Program.cs"), false),
            (".gitignore", t!("service/csharp/gitignore"), false),
        ],
        (Kind::Skill, Lang::Ruby) => &[
            ("main.rb", t!("skill/ruby/main.rb"), false),
            (".gitignore", t!("skill/ruby/gitignore"), false),
        ],
        (Kind::Skill, _) => &[],
    };
    let shared: &[File] = match kind {
        Kind::App => APP_UI,
        Kind::Service => &[
            ("service.json", t!("service/service.json"), false),
            ("README.md", t!("service/README.md"), false),
        ],
        Kind::Skill => &[
            ("skill.json", t!("skill/skill.json"), false),
            ("README.md", t!("skill/README.md"), false),
        ],
    };
    own.iter().chain(shared).copied().collect()
}

/// A JSON string literal.
fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The program the supervisor starts (services), relative to the project's folder.
fn exec(p: &Plan) -> Vec<String> {
    let script = if p.kind == Kind::Skill { "main.rb" } else { "service.rb" };
    match p.lang {
        Lang::Rust => vec![format!("./{}", p.name)],
        Lang::Ruby => vec!["ruby".into(), script.into()],
        Lang::CSharp => vec![format!("./{}", names::pascal(&p.name))],
    }
}

/// How to try it on the PC.
fn run_pc(p: &Plan) -> &'static str {
    match (p.kind, p.lang) {
        (Kind::Skill, _) => {
            concat!(
                r#"echo '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":"#,
                r#"{"name":"{fn_name}","arguments":{"who":"Ada"}}}'"#,
                " | ruby -I {sdk_ruby_lib} main.rb"
            )
        }
        (_, Lang::Rust) => "cargo run --release &",
        (_, Lang::Ruby) => "ruby service.rb &",
        (_, Lang::CSharp) => "dotnet run &",
    }
}

fn device_build(p: &Plan) -> &'static str {
    match p.lang {
        Lang::Rust => {
            "Build it for the device (aarch64, musl: `cargo build --release --target \
             aarch64-unknown-linux-musl`) and put the binary next to `service.json`."
        }
        Lang::Ruby => "Ruby is part of the system: the folder is all it needs.",
        Lang::CSharp => {
            "Publish it for the device (`dotnet publish -r linux-musl-arm64`) and put the binary \
             next to `service.json`."
        }
    }
}

pub fn fill(p: &Plan, text: &str) -> String {
    let pascal = names::pascal(&p.name);
    let (sdk_app, sdk_build, sdk_ruby_lib) = match &p.sdk {
        Some(Sdk::Path(root)) => (
            format!("{{ path = \"{}\" }}", root.join("libs/framework/app").display()),
            format!("{{ path = \"{}\" }}", root.join("libs/framework/app-build").display()),
            root.join("sdk/ruby/lib").display().to_string(),
        ),
        Some(Sdk::Git(url)) => (
            format!("{{ git = \"{url}\" }}"),
            format!("{{ git = \"{url}\" }}"),
            "TAUNIX/sdk/ruby/lib".into(),
        ),
        None => (String::new(), String::new(), "TAUNIX/sdk/ruby/lib".into()),
    };
    let exec = exec(p).iter().map(|s| json_str(s)).collect::<Vec<_>>().join(", ");
    // first: it holds placeholders itself
    text.replace("{run_pc}", run_pc(p))
        .replace("{name}", &p.name)
        .replace("{pascal}", &pascal)
        .replace("{key}", &names::key(&p.name))
        .replace("{title}", &p.title)
        .replace("{app_id}", &p.app_id)
        .replace("{sdk_build}", &sdk_build)
        .replace("{sdk}", &sdk_app)
        .replace("{sdk_ruby_lib}", &sdk_ruby_lib)
        .replace("{socket}", &p.socket)
        .replace("{fn_name}", &names::function_name(&p.name))
        .replace("{description_json}", &json_str(&p.description))
        .replace("{description}", &p.description)
        .replace("{exec_json}", &format!("[{exec}]"))
        .replace("{device_build}", device_build(p))
}

/// After creating: how to go on.
pub fn next_steps(p: &Plan) -> String {
    let dir = p.dir.display();
    match (p.kind, p.lang) {
        (Kind::App, Lang::Rust) => format!("cd {dir} && cargo taunus run"),
        (Kind::App, _) => format!("cd {dir} && ./run.sh"),
        _ => format!("cd {dir} && {}   (see README.md)", fill(p, run_pc(p))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACEHOLDERS: &[&str] = &[
        "{name}",
        "{pascal}",
        "{key}",
        "{title}",
        "{app_id}",
        "{sdk}",
        "{sdk_build}",
        "{sdk_ruby_lib}",
        "{socket}",
        "{fn_name}",
        "{description}",
        "{description_json}",
        "{exec_json}",
        "{device_build}",
        "{run_pc}",
    ];

    #[test]
    fn every_kind_and_language_fills_every_placeholder() {
        for kind in [Kind::App, Kind::Service, Kind::Skill] {
            for &lang in kind.langs() {
                let p = Plan::example(kind, lang);
                let files = files(kind, lang);
                assert!(!files.is_empty());
                for (rel, text, _) in files {
                    for out in [fill(&p, rel), fill(&p, text)] {
                        for ph in PLACEHOLDERS {
                            assert!(!out.contains(ph), "{kind:?}/{lang:?} {rel}: {ph} left");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ruby_service_answers_requests_that_are_no_object() {
        let p = Plan::example(Kind::Service, Lang::Ruby);
        let files = files(p.kind, p.lang);
        let (_, text, _) = files.iter().find(|f| f.0 == "service.rb").unwrap();
        // everything before the socket is opened
        let code = fill(&p, text);
        let code = code.split("File.unlink").next().unwrap();
        let check = r#"
            ['[1]', '5', 'null', '"hi"', '{"hello":1}'].each do |line|
              abort line unless answer(JSON.parse(line)) == { error: "unknown request" }
            end"#;
        let Ok(status) =
            std::process::Command::new("ruby").args(["-e", &format!("{code}{check}")]).status()
        else {
            eprintln!("no ruby here, not checked");
            return;
        };
        assert!(status.success());
    }

    #[test]
    fn manifests_are_json() {
        for (kind, file) in [(Kind::Service, "service.json"), (Kind::Skill, "skill.json")] {
            for &lang in kind.langs() {
                let mut p = Plan::example(kind, lang);
                p.description = "Says \"hi\"\\ back".into();
                let (_, text, _) = files(kind, lang).into_iter().find(|f| f.0 == file).unwrap();
                let v: serde_json::Value = serde_json::from_str(&fill(&p, text)).unwrap();
                assert_eq!(v["id"], "com.example.Weather");
                if kind == Kind::Skill {
                    assert_eq!(v["tools"][0]["description"], "Says \"hi\"\\ back");
                    assert_eq!(v["tools"][0]["name"], "weather_now");
                } else {
                    assert!(v["exec"].as_array().is_some_and(|a| !a.is_empty()));
                }
            }
        }
    }
}
