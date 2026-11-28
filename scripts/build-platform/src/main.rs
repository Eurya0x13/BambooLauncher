use std::{
    env,
    ffi::OsStr,
    path::Path,
    process::{self, Command},
};

const USAGE: &str = "\
Usage:
  cargo build-platform desktop [cargo build options]
  cargo build-platform android <validation directory> [glibc-worker checkout]";

fn main() {
    let mut args = env::args_os().skip(1).peekable();
    let platform = args.next();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut build = match platform.as_deref().and_then(OsStr::to_str) {
        Some("desktop") => {
            let agent = root.join("target/minecraft-agent");
            let python = if cfg!(windows) { "python" } else { "python3" };
            let package = Command::new(python)
                .current_dir(&root)
                .arg("scripts/core/build-minecraft-agent.py")
                .arg(agent.join("dependencies"))
                .arg(agent.join("bamboo-minecraft-agent.jar"))
                .status();
            match package {
                Ok(status) if status.success() => {}
                Ok(status) => process::exit(status.code().unwrap_or(1)),
                Err(error) => {
                    eprintln!("Could not build the Minecraft agent: {error}");
                    process::exit(1);
                }
            }
            let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut build = Command::new(cargo);
            build
                .args(["build", "--package", "bamboo-launcher"])
                .env("BAMBOO_MINECRAFT_AGENT_DIR", agent);
            build
        }
        Some("android") if args.peek().is_some() => {
            let mut build = Command::new("bash");
            build.arg("scripts/android/build-validation.sh");
            build
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return;
        }
        _ => {
            eprintln!("{USAGE}");
            process::exit(2);
        }
    };

    match build.current_dir(root).args(args).status() {
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("Could not start the build: {error}");
            process::exit(1);
        }
    }
}
