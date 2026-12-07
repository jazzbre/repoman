use super::{Outcome, ProviderKind, PREVIEW_LIMIT};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

fn ssh_argument(kind: ProviderKind, path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    match kind {
        ProviderKind::Git => format!("'{}'", path.replace('\'', "'\\''")),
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

pub struct Client(Command);

impl Client {
    pub fn new(kind: ProviderKind, root: &Path, keys: &[PathBuf]) -> Self {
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
                command
                    .args(["--literal-pathspecs", "--no-pager"])
                    .env("GIT_TERMINAL_PROMPT", "0");
            }
            ProviderKind::Svn => {
                command.arg("--non-interactive");
            }
        }
        if !keys.is_empty() {
            let mut ssh = ssh_argument(kind, ssh_executable());
            ssh.push_str(" -o BatchMode=yes -o IdentitiesOnly=yes");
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
        Self(command)
    }

    pub fn args(mut self, arguments: &[&str]) -> Self {
        self.0.args(arguments);
        self
    }

    pub fn output(&mut self) -> Outcome<Vec<u8>> {
        let output = self.0.output().map_err(|error| self.launch_error(error))?;
        if !output.status.success() {
            return Err(command_error(&output.stderr, &output.stdout));
        }
        Ok(output.stdout)
    }

    pub fn with_input(&mut self, input: &[u8]) -> Outcome<Vec<u8>> {
        let mut child = self
            .0
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| self.launch_error(error))?;
        let mut stdin = child.stdin.take().unwrap();
        std::thread::scope(|scope| {
            let written = scope.spawn(move || stdin.write_all(input));
            let output = child
                .wait_with_output()
                .map_err(|error| error.to_string())?;
            if !output.status.success() {
                return Err(command_error(&output.stderr, &output.stdout));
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
        let mut child = self
            .0
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| self.launch_error(error))?;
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
            if !output.status.success() {
                return Err(command_error(&output.stderr, &output.stdout));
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
                "No text differences."
            });
        }
        Ok(preview)
    }

    fn launch_error(&self, error: io::Error) -> String {
        format!("Could not start {}. Check that the command-line client is installed and the working folder is available.\n{error}", self.0.get_program().to_string_lossy())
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
    if details.is_empty() {
        "The repository command failed.".into()
    }
    else {
        details
    }
}
