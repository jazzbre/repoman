fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let report = format!("{}\n{}", std::env::current_dir().unwrap().display(), arguments.join(" "));
    std::fs::write(std::env::current_exe().unwrap().with_extension("txt"), report).unwrap();
}
