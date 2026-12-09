use std::{env, fs, io::Write, path::PathBuf, process::Command, thread, time::Duration};

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let words: Vec<_> = arguments.iter().map(|argument| argument.to_string_lossy()).collect();
    let base = PathBuf::from(env::var_os("BRANCH_TEST_DIR").unwrap());
    fs::OpenOptions::new().create(true).append(true).open(base.join("git-commands")).unwrap()
        .write_all(format!("{}\n", words.join(" ")).as_bytes()).unwrap();
    if words.iter().any(|word| word == "--topo-order") {
        if let Some(name) = words.iter().find_map(|word| word.strip_prefix("refs/heads/")) {
            let hold = base.join(format!("hold-{name}"));
            if hold.exists() {
                fs::write(base.join(format!("entered-{name}")), []).unwrap();
                while hold.exists() {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
    let status = Command::new(env::var_os("BRANCH_REAL_GIT").unwrap()).args(arguments).status().unwrap();
    std::process::exit(status.code().unwrap_or(1));
}
