use std::{env,fs,process::{Command,exit},path::PathBuf,time::Duration,thread};
fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--show-toplevel") {
        let gate=PathBuf::from(env::var_os("DROP_TEST_GATE").unwrap());
        if gate.exists() {
            fs::write(gate.with_extension("entered"),[]).unwrap();
            while gate.exists() {thread::sleep(Duration::from_millis(10));}
        }
    }
    exit(Command::new(env::var_os("REAL_GIT").unwrap()).args(args).status().unwrap().code().unwrap_or(1));
}
