fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=src/ui/windows.rc");
        println!("cargo:rerun-if-changed=src/ui/windows.manifest");
        embed_resource::compile("src/ui/windows.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the Windows interface");
    }
}
