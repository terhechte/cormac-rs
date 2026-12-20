fn main() {
    let home = std::env::home_dir().expect("Home directory");
    let dir = std::env::var_os("CORMAC_PROFILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join("Library/Application Support/Cormac Rust"));
    let root = std::env::args_os()
        .nth(1)
        .filter(|s| !s.to_string_lossy().starts_with("-psn_"))
        .map(std::path::PathBuf::from)
        .unwrap_or(home);
    let root = root.canonicalize().expect("Project directory");
    let (_host, client) =
        cormac_host::start(dir, root, std::env::var_os("CORMAC_NO_INDEX").is_none())
            .expect("Cannot open Cormac profile");
    cormac_ui::run(client);
}
