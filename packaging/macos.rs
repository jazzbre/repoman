use std::path::Path;
use std::process::Command;

pub fn build() {
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let architecture = match std::env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("Unsupported Mac architecture {other}"),
    };
    println!("cargo:rerun-if-changed=src/ui/macos");
    println!("cargo:rerun-if-changed=src/ui/desktop_controls.rs");
    let mut constants = String::new();
    for line in include_str!("../src/ui/desktop_controls.rs").lines() {
        if let Some((name, value)) = line
            .strip_prefix("pub const ")
            .and_then(|line| line.split_once(": i32 = "))
        {
            constants.push_str(&format!("let {name} = {}\n", value.trim_end_matches(';')));
        }
    }
    let bindings = output.join("Controls.swift");
    std::fs::write(&bindings, constants).unwrap();
    let mut compiler = Command::new("xcrun");
    compiler
        .args([
            "swiftc",
            "-parse-as-library",
            "-import-objc-header",
            "src/ui/macos/Bridge.h",
            "-whole-module-optimization",
            "-emit-object",
            "-module-name",
            "RepoMan",
            "-target",
            &format!("{architecture}-apple-macosx12.0"),
            "-o",
        ])
        .arg(output.join("AppKit.o"))
        .arg(bindings);
    println!("cargo:rerun-if-env-changed=REPOMAN_MACOS_UI_TEST");
    if std::env::var("PROFILE").unwrap() == "debug" && std::env::var_os("REPOMAN_MACOS_UI_TEST").is_some() {
        println!("cargo:rerun-if-changed=tests/ui/MacSmoke.swift");
        compiler.args(["-D", "UI_TEST", "tests/ui/MacSmoke.swift"]);
    }
    if std::env::var("PROFILE").unwrap() == "release" {
        compiler.arg("-O");
    }
    for entry in std::fs::read_dir("src/ui/macos").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "swift") {
            compiler.arg(path);
        }
    }
    assert!(compiler.status().unwrap().success(), "Compile the AppKit interface");
    let swift = Command::new("xcrun").args(["--find", "swiftc"]).output().unwrap();
    let swift = Path::new(std::str::from_utf8(&swift.stdout).unwrap().trim());
    println!(
        "cargo:rustc-link-search=native={}",
        swift.parent().unwrap().join("../lib/swift/macosx").display()
    );
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-arg={}", output.join("AppKit.o").display());
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
