use std::path::Path;
use std::process::Command;

#[path = "packaging/macos.rs"]
mod macos;

fn git_build_version() -> Option<String> {
    let checkout = std::env::var("CARGO_MANIFEST_DIR").ok()?;
    let safe_directory = format!(
        "safe.directory={}",
        checkout.replace(std::path::MAIN_SEPARATOR, "/")
    );
    let git = |arguments: &[&str]| -> Option<String> {
        let output = Command::new("git")
            .current_dir(&checkout)
            .args(["-c", &safe_directory])
            .args(arguments)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };

    let head_path = git(&["rev-parse", "--git-path", "HEAD"])?;
    println!("cargo:rerun-if-changed={head_path}");
    if let Some(branch) = git(&["symbolic-ref", "--quiet", "HEAD"]) {
        let branch_path = git(&["rev-parse", "--git-path", &branch])?;
        if let Some(existing_path) = Path::new(&branch_path)
            .ancestors()
            .find(|path| path.exists())
        {
            println!("cargo:rerun-if-changed={}", existing_path.display());
        }
        let packed_refs = git(&["rev-parse", "--git-path", "packed-refs"])?;
        if Path::new(&packed_refs).is_file() {
            println!("cargo:rerun-if-changed={packed_refs}");
        }
    }
    git(&["rev-parse", "--verify", "--short=8", "HEAD"])
}

fn main() {
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    if matches!(target.as_str(), "windows" | "macos") {
        let version = git_build_version().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
        println!("cargo:rustc-env=REPOMAN_BUILD_VERSION={version}");
        println!("cargo:rerun-if-changed=src/ui/splash.bmp");
    }
    if target == "macos" {
        macos::build();
    }
    else if target == "windows" {
        println!("cargo:rerun-if-changed=src/ui/repoman.ico");
        println!("cargo:rerun-if-changed=src/ui/windows.rc");
        println!("cargo:rerun-if-changed=src/ui/windows.manifest");
        embed_resource::compile("src/ui/windows.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the Windows interface");
    }
}
