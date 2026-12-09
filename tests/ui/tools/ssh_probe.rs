use std::io::Write;
use std::process::Command;
fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let mut log = std::fs::OpenOptions::new().append(true).create(true).open(std::env::var("REPOMAN_TEST_SSH_LOG").unwrap()).unwrap();
    writeln!(log, "{}", arguments.join("|")).unwrap();
    if std::path::Path::new(&(std::env::var("REPOMAN_TEST_SSH_LOG").unwrap() + ".delay")).exists() {
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    let mut command = if arguments.iter().any(|arg| arg.contains("svnserve")) {
        let mut svn = Command::new("svnserve");
        svn.args(["-t", "--tunnel-user=test", "-r"]).arg(std::env::var_os("REPOMAN_TEST_SVN_ROOT").unwrap());
        svn
    } else {
        let mut git = Command::new("git");
        git.arg("upload-pack").arg(std::env::var_os("REPOMAN_TEST_GIT_ROOT").unwrap());
        git
    };
    std::process::exit(command.status().unwrap().code().unwrap_or(1));
}
