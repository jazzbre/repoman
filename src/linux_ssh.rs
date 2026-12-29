use gtk4::{self as gtk, prelude::*};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn keyring(action: &str, key: &Path) -> Command {
    let mut command = Command::new("/usr/bin/secret-tool");
    command.arg(action);
    if action == "store" {
        command.arg("--label=repoman SSH passphrase");
    }
    command
        .args(["application", "com.ambits.RepoMan", "ssh-key"])
        .arg(key);
    command
}

fn keyring_error(error: std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        "Install secret-tool (Ubuntu: sudo apt install libsecret-tools) or leave Remember unchecked.".into()
    }
    else {
        error.to_string()
    }
}

pub fn forget(key: &Path) -> Result<(), String> {
    let output = keyring("clear", key)
        .output()
        .map_err(keyring_error)?;
    if output.status.success() {
        Ok(())
    }
    else {
        Err("Could not clear the saved passphrase. Check the desktop keyring.".into())
    }
}

fn remember(key: &Path, passphrase: &[u8]) -> Result<(), String> {
    let mut child = keyring("store", key)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(keyring_error)?;
    let result = child.stdin.take().unwrap().write_all(passphrase);
    let status = child.wait().map_err(|error| error.to_string())?;
    if status.success() && result.is_ok() {
        Ok(())
    }
    else {
        Err("Could not save to the desktop keyring. Unlock it or uncheck Remember.".into())
    }
}

fn confirm_host(message: &str) -> bool {
    if gtk::init().is_err() {
        return false;
    }
    let dialog = gtk::MessageDialog::builder()
        .text("Trust SSH host?")
        .secondary_text(message)
        .message_type(gtk::MessageType::Warning)
        .build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Trust Host", gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Cancel);
    gtk::glib::MainContext::default().block_on(dialog.run_future()) == gtk::ResponseType::Accept
}

pub fn askpass() -> Option<bool> {
    let configured = std::env::var("REPOMAN_ASKPASS_KEYS").ok()?;
    let prompt = std::env::args().nth(1).unwrap_or_default();
    if let Some(result) = crate::ssh_host::answer(&prompt, confirm_host) {
        return Some(result.is_ok());
    }
    let keys: Vec<PathBuf> = serde_json::from_str(&configured).unwrap_or_default();
    let Some(key) = keys
        .into_iter()
        .find(|key| prompt.trim_end() == format!("Enter passphrase for key '{}':", key.display()))
    else {
        return Some(false);
    };
    if let Ok(saved) = keyring("lookup", &key).output() {
        if saved.status.success() && !saved.stdout.is_empty() {
            return Some(std::io::stdout().write_all(&saved.stdout).is_ok());
        }
    }
    if gtk::init().is_err() {
        return Some(false);
    }
    let dialog = gtk::Dialog::builder()
        .title("Unlock SSH key")
        .default_width(430)
        .build();
    let body = dialog.content_area();
    body.set_spacing(12);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.set_margin_top(18);
    body.set_margin_bottom(18);
    body.append(&gtk::Label::new(Some(&key.to_string_lossy())));
    let entry = gtk::PasswordEntry::builder()
        .show_peek_icon(true)
        .activates_default(true)
        .build();
    let save = gtk::CheckButton::with_label("Remember in desktop keyring");
    body.append(&entry);
    body.append(&save);
    let warning = gtk::Label::new(None);
    warning.set_wrap(true);
    body.append(&warning);
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Unlock", gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Accept);
    let result = std::rc::Rc::new(std::cell::RefCell::new(None));
    let answer = result.clone();
    let main_loop = gtk::glib::MainLoop::new(None, false);
    let finished = main_loop.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Accept {
            let value = entry.text().to_string();
            if save.is_active() {
                dialog.set_sensitive(false);
                let key = key.clone();
                let dialog = dialog.clone();
                let answer = answer.clone();
                let warning = warning.clone();
                let finished = finished.clone();
                gtk::glib::spawn_future_local(async move {
                    let stored = gtk::gio::spawn_blocking(move || {
                        remember(&key, value.as_bytes()).map(|_| value)
                    })
                    .await;
                    if let Ok(Ok(value)) = stored {
                        answer.replace(Some(value));
                        finished.quit();
                    }
                    else {
                        warning.set_text("Saving failed. Unlock the keyring or uncheck Remember.");
                        dialog.set_sensitive(true);
                    }
                });
                return;
            }
            answer.replace(Some(value));
        }
        finished.quit();
    });
    dialog.present();
    main_loop.run();
    let Some(value) = result.take() else {
        return Some(false);
    };
    Some(writeln!(std::io::stdout(), "{value}").is_ok())
}
