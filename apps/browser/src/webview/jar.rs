//! The cookie jar: the saved logins, encrypted on disk, loaded into the session at start.
use super::*;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const MAGIC: &[u8; 4] = b"TXC1";
const KEYD: &str = "/run/taunus-keyd.sock";

static KEY: OnceLock<Option<LessSafeKey>> = OnceLock::new();
static CM: OnceLock<usize> = OnceLock::new();
static PENDING: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static SCHEDULED: AtomicBool = AtomicBool::new(false);
static EXITING: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::SeqCst)
}

fn dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/share")))
        .unwrap_or_else(|| "/tmp".into())
        .join("taunus-browser")
}

/// From taunus-keyd; tests hand one in on a file descriptor instead (TAUNUS_WEBVIEW_KEY_FD).
pub fn fetch_key() -> Option<[u8; 32]> {
    use std::io::Read;
    // a private view (a program's sign-in page) neither reads nor saves the browser's logins
    if std::env::var_os("TAUNUS_WEBVIEW_PRIVATE").is_some() {
        return None;
    }
    let mut k = [0u8; 32];
    if let Some(fd) =
        std::env::var("TAUNUS_WEBVIEW_KEY_FD").ok().and_then(|f| f.parse::<i32>().ok())
    {
        use std::os::fd::FromRawFd;
        let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
        return f.read_exact(&mut k).ok().map(|_| k);
    }
    let got = (|| -> std::io::Result<()> {
        let mut s = std::os::unix::net::UnixStream::connect(KEYD)?;
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        // the service checks who connected, then says ready; only then the request
        let mut hello = [0u8; 6];
        s.read_exact(&mut hello)?;
        if &hello != b"ready\n" {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        s.write_all(b"browser\n")?;
        s.read_exact(&mut k)
    })();
    match got {
        Ok(()) => Some(k),
        Err(e) => {
            eprintln!("taunus-webview: no key from taunus-keyd ({e}): logins are not saved");
            None
        }
    }
}

fn cipher() -> Option<&'static LessSafeKey> {
    KEY.get().and_then(|k| k.as_ref())
}

pub fn seal(key: &LessSafeKey, plain: &[u8]) -> Vec<u8> {
    let mut n = [0u8; NONCE_LEN];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut n).expect("random");
    let mut buf = plain.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(n), Aad::from(MAGIC), &mut buf)
        .expect("seal");
    [MAGIC.as_slice(), &n, &buf].concat()
}

pub fn unseal(key: &LessSafeKey, data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 4 + NONCE_LEN || &data[..4] != MAGIC {
        return None;
    }
    let n: [u8; NONCE_LEN] = data[4..4 + NONCE_LEN].try_into().ok()?;
    let mut buf = data[4 + NONCE_LEN..].to_vec();
    let plain =
        key.open_in_place(Nonce::assume_unique_for_key(n), Aad::from(MAGIC), &mut buf).ok()?;
    Some(plain.to_vec())
}

/// Puts the saved cookies into the session, then lets the page load.
pub unsafe fn open(key: Option<[u8; 32]>, cm: P) {
    let _ = CM.set(cm as usize);
    let key = key.map(|k| LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &k).unwrap()));
    let _ = KEY.set(key);
    let d = dir();
    // the old plaintext store of earlier versions
    for f in ["cookies.sqlite", "cookies.sqlite-wal", "cookies.sqlite-shm"] {
        let _ = std::fs::remove_file(d.join(f));
    }
    let saved = cipher().and_then(|k| {
        let data = std::fs::read(d.join("cookies.enc")).ok()?;
        let plain = unseal(k, &data);
        if plain.is_none() {
            eprintln!("taunus-webview: the saved logins do not open with this key");
        }
        serde_json::from_slice::<Vec<serde_json::Value>>(&plain?).ok()
    });
    let a = api();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    PENDING.store(1, Ordering::SeqCst);
    for c in saved.unwrap_or_default() {
        let s = |k: &str| CString::new(c[k].as_str().unwrap_or("")).unwrap_or_default();
        let exp = c["e"].as_i64();
        if exp.is_some_and(|e| e <= now) {
            continue;
        }
        let ck = (a.soup_cookie_new)(
            s("n").as_ptr(),
            s("v").as_ptr(),
            s("d").as_ptr(),
            s("p").as_ptr(),
            -1,
        );
        if ck.is_null() {
            continue;
        }
        if let Some(e) = exp {
            let dt = (a.g_date_time_new_from_unix_utc)(e);
            (a.soup_cookie_set_expires)(ck, dt);
            (a.g_date_time_unref)(dt);
        }
        (a.soup_cookie_set_secure)(ck, c["s"].as_bool().unwrap_or(false) as c_int);
        (a.soup_cookie_set_http_only)(ck, c["h"].as_bool().unwrap_or(false) as c_int);
        (a.soup_cookie_set_same_site_policy)(ck, c["ss"].as_i64().unwrap_or(0) as c_int);
        PENDING.fetch_add(1, Ordering::SeqCst);
        (a.webkit_cookie_manager_add_cookie)(
            cm,
            ck,
            std::ptr::null_mut(),
            added as GCallback,
            std::ptr::null_mut(),
        );
        (a.soup_cookie_free)(ck);
    }
    done_one();
}

unsafe extern "C" fn added(cm: P, res: P, _: P) {
    (api().webkit_cookie_manager_add_cookie_finish)(cm, res, std::ptr::null_mut());
    done_one();
}

unsafe fn done_one() {
    if PENDING.fetch_sub(1, Ordering::SeqCst) == 1 {
        READY.store(true, Ordering::SeqCst);
        if cipher().is_some() {
            connect(*CM.get().unwrap() as P, "changed", changed as GCallback);
        }
        (api().g_idle_add)(drain as GCallback, std::ptr::null_mut());
    }
}

unsafe extern "C" fn changed(_: P, _: P) {
    if !SCHEDULED.swap(true, Ordering::SeqCst) {
        (api().g_timeout_add)(1000, tick as GCallback, std::ptr::null_mut());
    }
}

unsafe extern "C" fn tick(_: P) -> c_int {
    SCHEDULED.store(false, Ordering::SeqCst);
    save();
    0
}

unsafe fn save() {
    if !ready() || cipher().is_none() {
        if EXITING.load(Ordering::SeqCst) {
            std::process::exit(0);
        }
        return;
    }
    let cm = *CM.get().unwrap() as P;
    (api().webkit_cookie_manager_get_all_cookies)(
        cm,
        std::ptr::null_mut(),
        got_all as GCallback,
        std::ptr::null_mut(),
    );
}

pub unsafe extern "C" fn save_and_exit(_: P) -> c_int {
    EXITING.store(true, Ordering::SeqCst);
    save();
    0
}

unsafe extern "C" fn got_all(cm: P, res: P, _: P) {
    let a = api();
    let list = (a.webkit_cookie_manager_get_all_cookies_finish)(cm, res, std::ptr::null_mut())
        as *mut GList;
    let mut out = Vec::new();
    let mut l = list;
    while !l.is_null() {
        let c = (*l).data;
        let exp = (a.soup_cookie_get_expires)(c);
        out.push(serde_json::json!({
            "n": text((a.soup_cookie_get_name)(c)),
            "v": text((a.soup_cookie_get_value)(c)),
            "d": text((a.soup_cookie_get_domain)(c)),
            "p": text((a.soup_cookie_get_path)(c)),
            "e": if exp.is_null() {
                serde_json::Value::Null
            } else {
                (a.g_date_time_to_unix)(exp).into()
            },
            "s": (a.soup_cookie_get_secure)(c) != 0,
            "h": (a.soup_cookie_get_http_only)(c) != 0,
            "ss": (a.soup_cookie_get_same_site_policy)(c),
        }));
        (a.soup_cookie_free)(c);
        l = (*l).next;
    }
    if !list.is_null() {
        (a.g_list_free)(list as P);
    }
    if let Some(k) = cipher() {
        let plain = serde_json::to_vec(&out).unwrap_or_default();
        let d = dir();
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        if let Err(e) =
            taunus_core::paths::write_atomic(&d.join("cookies.enc"), &seal(k, &plain), Some(0o600))
        {
            eprintln!("taunus-webview: saving the logins: {e}");
        }
    }
    if EXITING.load(Ordering::SeqCst) {
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_opens_only_with_its_key() {
        let k = |b: u8| LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &[b; 32]).unwrap());
        let s = seal(&k(1), b"sid=secret");
        assert!(!s.windows(6).any(|w| w == b"secret"));
        assert_eq!(unseal(&k(1), &s).unwrap(), b"sid=secret");
        assert!(unseal(&k(2), &s).is_none());
        let mut t = s.clone();
        *t.last_mut().unwrap() ^= 1;
        assert!(unseal(&k(1), &t).is_none());
    }
}
