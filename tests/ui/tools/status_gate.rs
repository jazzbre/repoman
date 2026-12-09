use std::{env, fs, path::PathBuf, process::{exit, Command}, thread, time::Duration};

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.iter().any(|argument| argument == "status") {
        let directory = PathBuf::from(env::var_os("TAB_TEST_DIR").unwrap());
        let repository = env::current_dir().unwrap();
        let name = repository.file_name().unwrap().to_string_lossy();
        let hold = directory.join(format!("hold-{name}"));
        if hold.exists() {
            fs::write(directory.join(format!("entered-{name}")), []).unwrap();
            while hold.exists() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        if directory.join(format!("fail-{name}")).exists() {
            eprintln!("Test refresh failure");
            exit(1);
        }
    }
    let status = Command::new(env::var_os("TAB_TEST_GIT").unwrap()).args(arguments).status().unwrap();
    exit(status.code().unwrap_or(1));
}
