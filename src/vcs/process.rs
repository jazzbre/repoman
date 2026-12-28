use super::{Outcome, ProviderKind, NO_DIFFERENCES, PREVIEW_LIMIT};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const ACTIVITY_LIMIT: usize = 300;
const ACTIVITY_OUTPUT_LIMIT: usize = 2000;

struct ActivityEntry {
    finished: Instant,
    directory: PathBuf,
    command_line: String,
    duration: Duration,
    result: String,
}

static ACTIVITY: Mutex<VecDeque<ActivityEntry>> = Mutex::new(VecDeque::new());

pub fn activity_report() -> String {
    let now = Instant::now();
    let entries = ACTIVITY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut report = String::new();
    for entry in entries.iter().rev() {
        let folder = entry.directory.file_name().unwrap_or(entry.directory.as_os_str()).to_string_lossy();
        let _ = write!(
            report,
            "{} ago · {folder} · {} ms · {}\r\n  {}\r\n",
            age(now.duration_since(entry.finished)),
            entry.duration.as_millis(),
            entry.result.lines().next().unwrap_or(""),
            entry.command_line,
        );
        for line in entry.result.lines().skip(1) {
            let _ = write!(report, "  {line}\r\n");
        }
        report.push_str("\r\n");
    }
    if report.is_empty() {
        report.push_str("No commands have run yet.");
    }
    report
}

fn without_url_credentials(argument: &str) -> std::borrow::Cow<'_, str> {
    static CREDENTIALS: OnceLock<regex::Regex> = OnceLock::new();
    CREDENTIALS
        .get_or_init(|| regex::Regex::new(r"://[^/@\s]+@").unwrap())
        .replace_all(argument, "://***@")
}

fn age(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        seconds @ 0..=59 => format!("{seconds} s"),
        seconds @ 60..=3599 => format!("{} min", seconds / 60),
        seconds => format!("{} h", seconds / 3600),
    }
}

fn shell_argument(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn ssh_argument(kind: ProviderKind, path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    match kind {
        ProviderKind::Git => shell_argument(&path),
        ProviderKind::Svn => format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")),
    }
}

fn ssh_executable() -> &'static Path {
    static EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();
    EXECUTABLE.get_or_init(|| {
        let name = if cfg!(windows) {
            "ssh.exe"
        }
        else {
            "ssh"
        };
        std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .filter(|directory| directory.is_absolute())
                    .map(|directory| directory.join(name))
                    .find(|file| file.is_file())
            })
            .unwrap_or_else(|| PathBuf::from("ssh"))
    })
}

pub const LONG_PATHS: &str = "core.longpaths=true";

pub struct Client {
    kind: ProviderKind,
    command: Command,
    #[cfg(windows)]
    authentication: Option<Result<crate::ssh::Registration, String>>,
}

impl Client {
    pub fn new(kind: ProviderKind, root: &Path, keys: &[PathBuf]) -> Self {
        Self::build(kind, root, keys, true)
    }

    // git stash push -u cleans untracked files through a ":/" pathspec, which literal pathspecs turn into a no-op.
    pub fn git_with_pathspec_magic(root: &Path, keys: &[PathBuf]) -> Self {
        Self::build(ProviderKind::Git, root, keys, false)
    }

    fn build(kind: ProviderKind, root: &Path, keys: &[PathBuf], literal_pathspecs: bool) -> Self {
        let mut command = Command::new(match kind {
            ProviderKind::Git => "git",
            ProviderKind::Svn => "svn",
        });
        command
            .current_dir(root)
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        match kind {
            ProviderKind::Git => {
                if literal_pathspecs {
                    command.arg("--literal-pathspecs");
                }
                command.arg("--no-pager").env("GIT_TERMINAL_PROMPT", "0");
                if cfg!(windows) {
                    command.args(["-c", LONG_PATHS]);
                }
            }
            ProviderKind::Svn => {
                command.arg("--non-interactive");
            }
        }
        #[cfg(windows)]
        let mut authentication = None;
        if !keys.is_empty() {
            let mut ssh = ssh_argument(kind, ssh_executable());
            #[cfg(windows)]
            let environment = {
                authentication = Some(crate::ssh::Registration::new(ssh_executable(), root, keys));
                authentication.as_ref().and_then(|registration| registration.as_ref().ok())
                    .map(|request| request.environment())
            };
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let helper = std::env::current_exe().ok().zip(serde_json::to_string(keys).ok());
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let environment = helper.as_ref().map(|(executable, paths)| [
                ("SSH_ASKPASS", executable.as_os_str()),
                ("SSH_ASKPASS_REQUIRE", std::ffi::OsStr::new("force")),
                ("REPOMAN_ASKPASS_KEYS", std::ffi::OsStr::new(paths)),
            ]);
            #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
            let environment: Option<[(&str, &std::ffi::OsStr); 0]> = None;
            if let Some(environment) = environment {
                match kind {
                    ProviderKind::Git => {
                        // Git also consults SSH_ASKPASS for HTTPS credentials. Scope it to the SSH transport.
                        let mut transport = String::new();
                        for (name, value) in environment {
                            let _ = write!(transport, "{name}={} ", shell_argument(&value.to_string_lossy()));
                        }
                        transport.push_str(&ssh);
                        ssh = transport;
                    }
                    ProviderKind::Svn => {
                        command.envs(environment);
                    }
                }
                ssh.push_str(" -o BatchMode=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no");
            }
            else {
                ssh.push_str(" -o BatchMode=yes");
            }
            ssh.push_str(" -o IdentitiesOnly=yes");
            for key in keys {
                ssh.push_str(" -i ");
                ssh.push_str(&ssh_argument(kind, key));
            }
            match kind {
                ProviderKind::Git => {
                    command
                        .env("GIT_SSH_VARIANT", "ssh")
                        .env("GIT_SSH_COMMAND", ssh);
                }
                ProviderKind::Svn => {
                    command.env("SVN_SSH", ssh);
                }
            }
        }
        Self {
            kind,
            command,
            #[cfg(windows)]
            authentication,
        }
    }

    pub fn args(mut self, arguments: &[&str]) -> Self {
        self.command.args(arguments);
        self
    }

    pub fn without_editor(mut self) -> Self {
        self.command.env("GIT_EDITOR", "true");
        self
    }

    fn record_exit(&self, started: Instant, status: std::process::ExitStatus, stderr: &[u8]) {
        let summary = match status.code() {
            Some(0) => "ok".to_owned(),
            Some(code) => format!("exit {code}"),
            None => "terminated".to_owned(),
        };
        self.record(started, summary, stderr);
    }

    fn record(&self, started: Instant, mut result: String, stderr: &[u8]) {
        let details = String::from_utf8_lossy(&stderr[..stderr.len().min(ACTIVITY_OUTPUT_LIMIT)]);
        for line in details.lines().map(str::trim_end).filter(|line| !line.is_empty()) {
            result.push('\n');
            result.push_str(line);
        }
        let mut command_line = self.command.get_program().to_string_lossy().into_owned();
        for argument in self.command.get_args() {
            command_line.push(' ');
            command_line.push_str(&without_url_credentials(&argument.to_string_lossy()));
        }
        let entry = ActivityEntry {
            finished: Instant::now(),
            directory: self.command.get_current_dir().map(Path::to_path_buf).unwrap_or_default(),
            command_line,
            duration: started.elapsed(),
            result,
        };
        let mut entries = ACTIVITY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if entries.len() == ACTIVITY_LIMIT {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    fn launch_error(&self, started: Instant, error: io::Error) -> String {
        let program = self.command.get_program().to_string_lossy();
        let message = if let Some(folder) = self.command.get_current_dir().filter(|path| !path.is_dir()) {
            format!("Working folder {} is unavailable. Check the path and permissions.", folder.display())
        }
        else if error.kind() == io::ErrorKind::NotFound {
            let install = match self.kind {
                ProviderKind::Git if cfg!(windows) => "Install Git for Windows with command-line support.",
                ProviderKind::Git if cfg!(target_os = "macos") => "Install Git with xcode-select --install or brew install git.",
                ProviderKind::Svn if cfg!(target_os = "macos") => "Install Subversion with brew install subversion.",
                ProviderKind::Git => "Install Git (Ubuntu: sudo apt install git).",
                ProviderKind::Svn if cfg!(windows) => "Install the Subversion command-line tools (svn.exe).",
                ProviderKind::Svn => "Install Subversion (Ubuntu: sudo apt install subversion).",
            };
            format!("{program} was not found on PATH. {install} Retry after installation. Restart repoman if PATH changed.")
        }
        else {
            format!("Could not start {program}. {error}")
        };
        self.record(started, format!("could not start: {message}"), &[]);
        message
    }

    pub fn output(&mut self) -> Outcome<Vec<u8>> {
        self.output_accepting(&[0])
    }

    pub fn diff_output(&mut self) -> Outcome<Vec<u8>> {
        self.output_accepting(&[0, 1])
    }

    fn output_accepting(&mut self, exit_codes: &[i32]) -> Outcome<Vec<u8>> {
        let started = Instant::now();
        let output = self.command.output().map_err(|error| self.launch_error(started, error))?;
        self.record_exit(started, output.status, &output.stderr);
        if !output.status.code().is_some_and(|code| exit_codes.contains(&code)) {
            return Err(self.failure(&output));
        }
        Ok(output.stdout)
    }

    pub fn each_record(&mut self, separator: u8, mut visit: impl FnMut(&[u8]) -> bool) -> Outcome<()> {
        let started = Instant::now();
        let mut child = self
            .command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| self.launch_error(started, error))?;
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            bytes
        });
        let mut pending = Vec::new();
        let mut chunk = vec![0u8; 1 << 16];
        let mut stopped = false;
        'reading: loop {
            let read = stdout.read(&mut chunk).map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            pending.extend_from_slice(&chunk[..read]);
            let mut consumed = 0;
            while let Some(end) = pending[consumed..].iter().position(|&byte| byte == separator) {
                let record = &pending[consumed..consumed + end];
                consumed += end + 1;
                if !record.is_empty() && !visit(record) {
                    stopped = true;
                    break 'reading;
                }
            }
            pending.drain(..consumed);
        }
        if stopped {
            let _ = child.kill();
            let _ = child.wait();
            self.record(started, "stopped early".into(), &[]);
            return Ok(());
        }
        if !pending.is_empty() {
            visit(&pending);
        }
        let status = child.wait().map_err(|error| error.to_string())?;
        let stderr = errors.join().unwrap_or_default();
        self.record_exit(started, status, &stderr);
        if !status.success() {
            return Err(self.failure(&std::process::Output { status, stdout: Vec::new(), stderr }));
        }
        Ok(())
    }

    pub fn with_input(&mut self, input: &[u8]) -> Outcome<Vec<u8>> {
        self.write_input(input, Stdio::piped())
    }

    pub fn input_to_cache(&mut self, input: &[u8]) -> Outcome<Vec<u8>> {
        self.command.env("GIT_LFS_SKIP_SMUDGE", "0");
        self.write_input(input, Stdio::null())
    }

    fn write_input(&mut self, input: &[u8], stdout: Stdio) -> Outcome<Vec<u8>> {
        let started = Instant::now();
        let mut child = self
            .command
            .stdin(Stdio::piped())
            .stdout(stdout)
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| self.launch_error(started, error))?;
        let mut stdin = child.stdin.take().unwrap();
        std::thread::scope(|scope| {
            let written = scope.spawn(move || stdin.write_all(input));
            let output = child
                .wait_with_output()
                .map_err(|error| error.to_string())?;
            self.record_exit(started, output.status, &output.stderr);
            if !output.status.success() {
                return Err(self.failure(&output));
            }
            written.join().unwrap().map_err(|error| error.to_string())?;
            Ok(output.stdout)
        })
    }

    pub fn preview(&mut self) -> Outcome<String> {
        self.read_preview(false)
    }

    pub fn file_preview(&mut self) -> Outcome<String> {
        self.read_preview(true)
    }

    fn read_preview(&mut self, file: bool) -> Outcome<String> {
        let started = Instant::now();
        let mut child = self
            .command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| self.launch_error(started, error))?;
        let mut stdout = child.stdout.take().unwrap();
        let result = std::thread::scope(|scope| {
            let reader = scope.spawn(move || -> io::Result<Vec<u8>> {
                let mut bytes = Vec::new();
                stdout
                    .by_ref()
                    .take(PREVIEW_LIMIT as u64 + 1)
                    .read_to_end(&mut bytes)?;
                io::copy(&mut stdout, &mut io::sink())?;
                Ok(bytes)
            });
            let output = child
                .wait_with_output()
                .map_err(|error| error.to_string())?;
            self.record_exit(started, output.status, &output.stderr);
            if !output.status.success() {
                return Err(self.failure(&output));
            }
            reader.join().unwrap().map_err(|error| error.to_string())
        })?;
        if file && result.contains(&0) {
            return Ok("Binary file.".into());
        }
        let mut preview =
            String::from_utf8_lossy(&result[..result.len().min(PREVIEW_LIMIT)]).into_owned();
        if result.len() > PREVIEW_LIMIT {
            preview.push_str("\n[Preview truncated]");
        }
        if preview.is_empty() {
            preview.push_str(if file {
                "Empty file."
            }
            else {
                NO_DIFFERENCES
            });
        }
        Ok(preview)
    }

    fn failure(&self, output: &std::process::Output) -> String {
        #[cfg(windows)]
        match &self.authentication {
            Some(Ok(registration)) => {
                if let Some(error) = registration.error() {
                    return error;
                }
            }
            Some(Err(error)) => return format!("{}\nSSH key prompts are unavailable: {error}", command_error(&output.stderr, &output.stdout)),
            None => {}
        }
        command_error(&output.stderr, &output.stdout)
    }
}

fn command_error(stderr: &[u8], stdout: &[u8]) -> String {
    let details = String::from_utf8_lossy(if stderr.is_empty() {
        stdout
    }
    else {
        stderr
    })
    .trim()
    .to_owned();
    if details.contains("git-lfs: not found") || details.contains("git-lfs: command not found")
        || details.contains("'lfs' is not a git command") {
        return format!("{}\n{details}", super::lfs::INSTALL_GUIDE);
    }
    if details.contains("cannot run ssh: No such file or directory")
        || details.contains("ssh: not found") || details.contains("ssh: command not found")
        || details.contains("Can't create tunnel") && details.contains("No such file or directory") && details.contains("ssh") {
        let guide = if cfg!(windows) {
            "Enable OpenSSH Client in Windows Optional Features and check PATH."
        }
        else if cfg!(target_os = "macos") {
            "Check that the macOS OpenSSH client is available at /usr/bin/ssh."
        }
        else {
            "Install the OpenSSH client (Ubuntu: sudo apt install openssh-client)."
        };
        return format!("SSH could not start. {guide}\n{details}");
    }
    if details.is_empty() {
        "The repository command failed.".into()
    }
    else if let Some(reason) = details.lines().find(|line| line.starts_with("fatal:"))
        .or_else(|| details.lines().find(|line| line.starts_with("error:")))
        .filter(|reason| details.lines().next() != Some(*reason)) {
        std::iter::once(reason).chain(details.lines().filter(|line| *line != reason))
            .collect::<Vec<_>>().join("\n")
    }
    else {
        details
    }
}

// Git shares the test runner's console without this flag, and a Ctrl+C sent there kills it with 0xC000013A.
#[cfg(test)]
pub(super) fn run_git(directory: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let output = command.arg("-C").arg(directory).args(arguments).output().unwrap();
    assert!(output.status.success(), "git {arguments:?} ended with {}: {}", output.status, String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim_end_matches(['\r', '\n']).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_folder_is_not_a_missing_client() {
        let directory = tempfile::tempdir().unwrap();
        let client = Client::new(ProviderKind::Git, &directory.path().join("removed"), &[]);
        let message = client.launch_error(Instant::now(), io::ErrorKind::NotFound.into());
        assert!(message.contains("Working folder"));
        assert!(!message.contains("Install"));
    }

    #[test]
    fn missing_helpers_keep_the_original_error() {
        for (error, tool) in [
            ("error: cannot run ssh: No such file or directory", "OpenSSH"),
            ("git-lfs filter-process: 1: git-lfs: not found", "Git LFS"),
        ] {
            let message = command_error(error.as_bytes(), &[]);
            assert!(message.contains(tool) && message.contains(error));
        }
        let denied = "git@example.org: Permission denied (publickey).";
        assert_eq!(command_error(denied.as_bytes(), &[]), denied);
    }
}
