mod credentials;
mod pipe;

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

const HELPER_PIPE: &str = "REPOMAN_SSH_ASKPASS_PIPE";
const REQUEST_ID: &str = "REPOMAN_SSH_REQUEST";
const VALIDATE: &str = "REPOMAN_SSH_VALIDATE";
const MAX_SECRET: usize = 8192;

pub struct Secret(pub Vec<u8>);

pub(crate) fn wipe<T: Default>(values: &mut [T]) {
    for value in values {
        unsafe {
            std::ptr::write_volatile(value, T::default());
        }
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

pub struct Answer {
    pub secret: Secret,
    pub remember: bool,
}

pub struct Unlock {
    pub repository: PathBuf,
    pub key: PathBuf,
    pub message: String,
    pub remember: bool,
    pub answer: mpsc::Sender<Answer>,
}

static PROMPT: OnceLock<Box<dyn Fn(Unlock) + Send + Sync>> = OnceLock::new();

pub fn on_unlock(callback: impl Fn(Unlock) + Send + Sync + 'static) {
    let _ = PROMPT.set(Box::new(callback));
}

struct CachedPassphrase {
    secret: Arc<Secret>,
    modified: Option<std::time::SystemTime>,
}

type CachedKey = Arc<Mutex<Option<CachedPassphrase>>>;
static SESSION: std::sync::LazyLock<Mutex<HashMap<PathBuf, CachedKey>>> =
    std::sync::LazyLock::new(Mutex::default);

fn cached_key(key: &Path) -> CachedKey {
    SESSION
        .lock()
        .unwrap()
        .entry(key.to_owned())
        .or_default()
        .clone()
}

pub fn forget(key: &Path) -> Result<(), String> {
    let slot = cached_key(key);
    let mut cached = slot.lock().unwrap();
    *cached = None;
    credentials::forget(key).map_err(|error| {
        format!("Cleared the session passphrase. Could not remove the Windows credential: {error}")
    })
}

pub fn remembered_keys() -> Result<Vec<PathBuf>, String> {
    let slots = SESSION.lock().unwrap().clone();
    let mut keys: Vec<_> = slots
        .into_iter()
        .filter_map(|(path, slot)| slot.try_lock().ok()?.is_some().then_some(path))
        .collect();
    match credentials::remembered_paths() {
        Ok(saved) => keys.extend(saved),
        Err(error) if keys.is_empty() => {
            return Err(format!("Could not list remembered keys: {error}"));
        }
        Err(_) => {}
    }
    keys.sort();
    keys.dedup();
    Ok(keys)
}

struct Request {
    repository: PathBuf,
    keys: Vec<PathBuf>,
    attempted: Mutex<HashSet<PathBuf>>,
    error: Mutex<Option<String>>,
}

struct Broker {
    name: String,
    executable: PathBuf,
    ssh: PathBuf,
    requests: Mutex<HashMap<String, Arc<Request>>>,
}

static BROKER: OnceLock<io::Result<Arc<Broker>>> = OnceLock::new();

impl Broker {
    fn start(ssh: &Path) -> io::Result<Arc<Self>> {
        let name = format!(r"\\.\pipe\RepoMan-SSH-{}", pipe::identifier()?);
        let mut listener = pipe::listen(&name, true)?;
        let broker = Arc::new(Self {
            name,
            executable: dunce::canonicalize(std::env::current_exe()?)?,
            ssh: dunce::canonicalize(ssh)?,
            requests: Mutex::default(),
        });
        let server = broker.clone();
        std::thread::Builder::new()
            .name("SSH passphrases".into())
            .spawn(move || {
                while pipe::accept(&listener).is_ok() {
                    let Ok(next) = pipe::listen(&server.name, false) else {
                        break;
                    };
                    let connection = std::mem::replace(&mut listener, next);
                    let server = server.clone();
                    std::thread::spawn(move || {
                        let _ = server.respond(connection);
                    });
                }
            })?;
        Ok(broker)
    }

    fn respond(&self, mut pipe: File) -> io::Result<()> {
        if !pipe::is_ssh_helper(&pipe, &self.executable, &self.ssh) {
            return Err(io::Error::other("Unexpected SSH helper."));
        }
        let identifier = pipe::read_frame(&mut pipe, 32)?;
        let prompt = pipe::read_frame(&mut pipe, 131072)?;
        let request = self
            .requests
            .lock()
            .unwrap()
            .get(std::str::from_utf8(&identifier).unwrap_or(""))
            .cloned();
        let Some(request) = request else {
            return Ok(());
        };
        let prompt = std::str::from_utf8(&prompt).unwrap_or("");
        let Some(path) = prompt
            .trim_end()
            .strip_prefix("Enter passphrase for key '")
            .and_then(|path| path.strip_suffix("':"))
        else {
            return Ok(());
        };
        let Some(key) = request
            .keys
            .iter()
            .find(|key| key.as_path() == Path::new(path))
        else {
            return Ok(());
        };
        if request.error.lock().unwrap().is_some() {
            return Ok(());
        }
        match self.unlock(&request, key) {
            Ok(secret) => {
                pipe::frame(&mut pipe, &secret.0)?;
                pipe.read_exact(&mut [0])?;
            }
            Err(error) => *request.error.lock().unwrap() = Some(error),
        }
        Ok(())
    }

    fn unlock(&self, request: &Request, key: &Path) -> Result<Arc<Secret>, String> {
        let key = dunce::canonicalize(key)
            .map_err(|error| format!("Could not open {}: {error}", key.display()))?;
        let slot = cached_key(&key);
        let mut cached = slot.lock().unwrap();
        let modified = key.metadata().and_then(|metadata| metadata.modified()).ok();
        let first = request.attempted.lock().unwrap().insert(key.clone());
        if first && modified.is_some() {
            if let Some(entry) = cached.as_ref().filter(|entry| entry.modified == modified) {
                return Ok(entry.secret.clone());
            }
        }
        let mut message = String::new();
        let previous = cached.take().map(|entry| entry.secret).or_else(|| match credentials::read(&key) {
            Ok(secret) => secret.map(Arc::new),
            Err(_) => {
                message = "Windows Credential Manager is unavailable. You can unlock the key for this session.".into();
                None
            }
        });
        if let Some(secret) = previous {
            if self.passphrase_unlocks_key(&key, &secret)? {
                *cached = Some(CachedPassphrase {
                    secret: secret.clone(),
                    modified,
                });
                return Ok(secret);
            }
            message = "The remembered passphrase no longer unlocks this key.".into();
            if credentials::forget(&key).is_err() {
                message.push_str(" Windows could not remove the old credential.");
            }
        }
        let mut remember = false;
        loop {
            let (answer, response) = mpsc::channel();
            PROMPT.get().ok_or("The SSH key prompt is unavailable.")?(Unlock {
                repository: request.repository.clone(),
                key: key.clone(),
                message,
                remember,
                answer,
            });
            let answer = response
                .recv()
                .map_err(|_| "SSH key unlock canceled.".to_owned())?;
            remember = answer.remember;
            if !self.passphrase_unlocks_key(&key, &answer.secret)? {
                message = "That passphrase did not unlock the key. Try again.".into();
                continue;
            }
            if answer.remember {
                if let Err(error) = credentials::remember(&key, &answer.secret) {
                    message = format!("Windows could not save the passphrase ({error}). Uncheck Remember to continue for this session.");
                    continue;
                }
            }
            let secret = Arc::new(answer.secret);
            *cached = Some(CachedPassphrase {
                secret: secret.clone(),
                modified,
            });
            return Ok(secret);
        }
    }

    fn passphrase_unlocks_key(&self, key: &Path, secret: &Secret) -> Result<bool, String> {
        let mut command = Command::new(self.ssh.with_file_name("ssh-keygen.exe"));
        command
            .env("SSH_ASKPASS", &self.executable)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", "repoman");
        // Only this local key check supplies the helper's stdin. The SSH transport owns its stdin.
        let mut child = command
            .args(["-y", "-f"])
            .arg(key)
            .env(VALIDATE, "1")
            .env_remove(HELPER_PIPE)
            .env("LC_ALL", "C")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    "ssh-keygen.exe is missing. Enable OpenSSH Client in Windows Optional Features.".to_owned()
                }
                else {
                    format!("Could not start ssh-keygen: {error}")
                }
            })?;
        let written = child.stdin.take().unwrap().write_all(&secret.0);
        let result = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        if result.status.success() {
            written.map_err(|error| error.to_string())?;
            return Ok(true);
        }
        let error = String::from_utf8_lossy(&result.stderr);
        let reason = error.to_ascii_lowercase();
        if reason.contains("incorrect passphrase") || reason.contains("bad passphrase") {
            return Ok(false);
        }
        Err(format!(
            "Could not unlock {}: {}",
            key.display(),
            error.trim()
        ))
    }
}

pub struct Registration {
    broker: Arc<Broker>,
    identifier: String,
    request: Arc<Request>,
}

impl Registration {
    pub fn new(ssh: &Path, root: &Path, keys: &[PathBuf]) -> Result<Self, String> {
        let broker = BROKER
            .get_or_init(|| Broker::start(ssh))
            .as_ref()
            .map_err(|error| error.to_string())?
            .clone();
        let identifier = pipe::identifier().map_err(|error| error.to_string())?;
        let request = Arc::new(Request {
            repository: root.into(),
            keys: keys.to_vec(),
            attempted: Mutex::default(),
            error: Mutex::default(),
        });
        broker
            .requests
            .lock()
            .unwrap()
            .insert(identifier.clone(), request.clone());
        Ok(Self {
            broker,
            identifier,
            request,
        })
    }

    pub fn environment(&self) -> [(&'static str, &OsStr); 5] {
        [
            ("SSH_ASKPASS", self.broker.executable.as_os_str()),
            ("SSH_ASKPASS_REQUIRE", OsStr::new("force")),
            ("DISPLAY", OsStr::new("repoman")),
            (HELPER_PIPE, OsStr::new(&self.broker.name)),
            (REQUEST_ID, OsStr::new(&self.identifier)),
        ]
    }

    pub fn error(&self) -> Option<String> {
        self.request.error.lock().unwrap().clone()
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.broker
            .requests
            .lock()
            .unwrap()
            .remove(&self.identifier);
    }
}

fn confirm_host(message: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO};
    let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), windows_sys::w!("Trust SSH host?"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
    }
}

pub fn askpass_helper() -> Option<io::Result<()>> {
    let validating = std::env::var_os(VALIDATE).is_some();
    let name = std::env::var_os(HELPER_PIPE);
    if !validating && name.is_none() {
        return None;
    }
    Some((|| {
        let prompt = std::env::args_os()
            .nth(1)
            .ok_or_else(|| io::Error::other("Missing SSH prompt."))?;
        if validating {
            let mut secret = Secret(Vec::new());
            io::stdin()
                .take(MAX_SECRET as u64 + 1)
                .read_to_end(&mut secret.0)?;
            if secret.0.is_empty() || secret.0.len() > MAX_SECRET {
                return Err(io::Error::other("Invalid passphrase."));
            }
            return io::stdout().write_all(&secret.0);
        }
        if let Some(result) = crate::ssh_host::answer(&prompt.to_string_lossy(), confirm_host) {
            return result;
        }
        if std::env::var_os("SSH_ASKPASS_PROMPT").is_some() {
            return Err(io::Error::other("Unsupported SSH prompt."));
        }
        let name = name.unwrap();
        let name = name.to_string_lossy();
        if !name.starts_with(r"\\.\pipe\RepoMan-SSH-") {
            return Err(io::Error::other("Invalid SSH helper endpoint."));
        }
        let mut pipe = pipe::connect(&name)?;
        let identifier = std::env::var(REQUEST_ID).unwrap_or_default();
        pipe::frame(&mut pipe, identifier.as_bytes())?;
        pipe::frame(&mut pipe, prompt.to_string_lossy().as_bytes())?;
        let secret = Secret(pipe::read_frame(&mut pipe, MAX_SECRET)?);
        pipe.write_all(&[1])?;
        io::stdout().write_all(&secret.0)
    })())
}
