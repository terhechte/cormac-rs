use std::path::PathBuf;

fn assets() -> PathBuf {
    if let Some(dir) = std::env::var_os("CORMAC_WEB_DIR") {
        return dir.into();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
        && parent.ends_with("Contents/MacOS")
    {
        return parent.parent().unwrap().join("Resources/Web");
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Build/Web")
}
fn main() {
    if let Err(e) = launch() {
        eprintln!("Cormac: {e}");
        std::process::exit(1)
    }
}
fn launch() -> Result<(), String> {
    let home = std::env::home_dir().ok_or("Missing home directory")?;
    let dir = std::env::var_os("CORMAC_PROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("Library/Application Support/Cormac Rust"));
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--ctl")) {
        let reply = cormac_host::invoke_at(
            &dir,
            std::env::var_os("CORMAC_SOCKET").map(PathBuf::from),
            std::env::args_os()
                .skip(2)
                .map(|s| s.to_string_lossy().into_owned())
                .collect(),
        );
        println!("{reply}");
        if reply["ok"] != true {
            std::process::exit(1);
        }
        return Ok(());
    }
    let mut web = None;
    let mut root = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--web") => web = Some(0),
            Some("--web-port") => {
                web = Some(
                    args.next()
                        .and_then(|s| s.to_str()?.parse::<u16>().ok())
                        .ok_or("Expected a web port number")?,
                )
            }
            Some("--help" | "-h") => {
                println!(
                    "Usage: Cormac [--web | --web-port PORT] [PROJECT]\n       Cormac --ctl help\nWeb access is loopback-only. Treat the printed private link like a password."
                );
                return Ok(());
            }
            Some(s) if s.starts_with("-psn_") => {}
            _ if root.is_none() => root = Some(PathBuf::from(arg)),
            _ => return Err("Expected one project directory".into()),
        }
    }
    let root = root
        .unwrap_or(home)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let (_host, mut client) =
        cormac_host::start(dir, root, std::env::var_os("CORMAC_NO_INDEX").is_none())?;
    client.set_web_assets(assets());
    if let Some(port) = web {
        let link = client.start_web(port)?;
        println!("Private Cormac link (full Mac workspace access): {link}");
    }
    cormac_ui::run(client);
    Ok(())
}
