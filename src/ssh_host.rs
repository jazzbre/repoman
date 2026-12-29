use std::io::{self, Write};

fn first_connection(prompt: &str) -> Option<String> {
    let mut lines = prompt.trim_end().lines();
    let host = lines.next()?.strip_prefix("The authenticity of host '")?.strip_suffix("' can't be established.")?;
    let fingerprint = lines.next()?;
    let (algorithm, digest) = fingerprint.split_once(" key fingerprint is ")
        .or_else(|| fingerprint.split_once(" key fingerprint is: "))?;
    let hash = digest.trim_end_matches('.').strip_prefix("SHA256:")?;
    if host.is_empty() || host.chars().any(char::is_control)
        || !matches!(algorithm, "ED25519" | "ECDSA" | "RSA" | "ED25519-SK" | "ECDSA-SK")
        || hash.len() != 43 || !hash.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
        || !matches!(lines.last()?, "Are you sure you want to continue connecting (yes/no/[fingerprint])?"
            | "Are you sure you want to continue connecting (yes/no)?")
    {
        return None;
    }
    Some(format!("Host: {host}\n{algorithm} fingerprint: SHA256:{hash}\n\nVerify this fingerprint with the server administrator before trusting this host. OpenSSH will save the key for future connections."))
}

pub fn answer(prompt: &str, confirm: impl FnOnce(&str) -> bool) -> Option<io::Result<()>> {
    let message = first_connection(prompt)?;
    if confirm(&message) {
        Some(writeln!(io::stdout(), "yes"))
    }
    else {
        Some(Err(io::Error::other("SSH host key was not accepted.")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROMPT: &str = "The authenticity of host 'example.org (192.0.2.1)' can't be established.\nED25519 key fingerprint is: SHA256:0123456789012345678901234567890123456789012\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";

    #[test]
    fn first_connection_shows_host_and_fingerprint_and_allows_cancellation() {
        for prompt in [PROMPT.to_owned(), PROMPT.replace("is: ", "is ").replace("12\n", "12.\r\n")] {
            assert!(answer(&prompt, |message| {
                assert!(message.contains("example.org (192.0.2.1)"));
                assert!(message.contains("ED25519 fingerprint: SHA256:0123456789012345678901234567890123456789012"));
                false
            }).unwrap().is_err());
        }
    }

    #[test]
    fn never_confirm_other_ssh_questions() {
        for prompt in ["Enter passphrase for key 'example':", "WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!",
                       &PROMPT.replace("SHA256:", ""), &PROMPT.replace("Are you sure", "Other question")] {
            assert!(first_connection(prompt).is_none());
        }
    }
}
