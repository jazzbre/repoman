use super::*;
use std::io::Write;

pub fn remembered_keys() -> Outcome<Vec<PathBuf>> {
    let result = request(json!(["keys"]));
    serde_json::from_value(result.clone()).map_err(|_| result.as_str().unwrap_or("Cannot read Keychain.").into())
}
pub fn forget(key: &Path) -> Outcome<()> {
    match request(json!(["forget", key])).as_str() {
        Some(message) => Err(message.into()),
        None => Ok(()),
    }
}
pub fn askpass() -> Option<bool> {
    let configured = std::env::var("REPOMAN_ASKPASS_KEYS").ok()?;
    let prompt = std::env::args().nth(1).unwrap_or_default();
    if let Some(result) = crate::ssh_host::answer(&prompt, |message| request(json!(["confirmHost", message])) == true) {
        return Some(result.is_ok());
    }
    let keys: Vec<PathBuf> = serde_json::from_str(&configured).unwrap_or_default();
    let Some(key) = keys
        .into_iter()
        .find(|key| prompt.trim_end() == format!("Enter passphrase for key '{}':", key.display()))
    else {
        return Some(false);
    };
    let response = request(json!(["unlock", key]));
    Some(
        response
            .as_str()
            .is_some_and(|passphrase| writeln!(std::io::stdout(), "{passphrase}").is_ok()),
    )
}
