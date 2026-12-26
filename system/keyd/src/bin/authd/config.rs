//! What the service works with: the paths and programs it trusts, and the arguments that change
//! them.
use std::path::PathBuf;
use taunus_core::{attest, rootdebug};
use taunus_keyd::window;

pub(super) struct Conf {
    pub(super) dir: PathBuf,
    pub(super) socket: PathBuf,
    pub(super) public: PathBuf,
    /// where older systems kept the passcode (imported once)
    pub(super) passcode_dir: PathBuf,
    pub(super) shell: PathBuf,
    pub(super) settings: PathBuf,
    pub(super) run: PathBuf,
    /// factory reset: taunus-datamount formats /data when this is there
    pub(super) reset: PathBuf,
    pub(super) window: window::Conf,
    /// taunus-linkd: it types the setup phone's keys into the window
    pub(super) link: PathBuf,
    /// the shell's control socket (told when the passcode changed)
    pub(super) shell_socket: PathBuf,
}

/// The defaults, changed by `--name value` arguments. Exits on an unknown one.
pub(super) fn parse_args(a: &[String]) -> Conf {
    let mut c = Conf {
        dir: "/data/keys/authd".into(),
        socket: attest::SERVICE_SOCKET.into(),
        public: attest::PUBLIC_KEY_FILE.into(),
        passcode_dir: "/home/pad/.config/taunus".into(),
        shell: "/usr/local/bin/taunus-shell".into(),
        settings: "/usr/local/bin/taunus-settings".into(),
        link: "/usr/local/sbin/taunus-linkd".into(),
        run: rootdebug::FILE.into(),
        reset: "/data/.factory-reset".into(),
        window: window::Conf::default(),
        shell_socket: "/run/user/1000/taunus-shell.sock".into(),
    };
    let mut i = 0;
    while i < a.len() {
        let v = a.get(i + 1).cloned().unwrap_or_default();
        match a[i].as_str() {
            "--dir" => c.dir = v.into(),
            "--socket" => c.socket = v.into(),
            "--pub" => c.public = v.into(),
            "--passcode-dir" => c.passcode_dir = v.into(),
            "--shell" => c.shell = v.into(),
            "--settings" => c.settings = v.into(),
            "--link" => c.link = v.into(),
            "--run" => c.run = v.into(),
            "--reset-marker" => c.reset = v.into(),
            x => {
                eprintln!("taunus-authd: unknown argument {x}");
                std::process::exit(2);
            }
        }
        i += 2;
    }
    c
}
