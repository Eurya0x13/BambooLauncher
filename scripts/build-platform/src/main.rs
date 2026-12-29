use std::{
    env,
    ffi::OsStr,
    path::Path,
    process::{self, Command},
};

const USAGE: &str = "\
Usage:
  cargo build-platform prepare [--offline]
  cargo build-platform desktop [cargo build options]
  cargo build-platform android [--profile fast|release] <validation directory> \
    [glibc-worker checkout]";

fn prepare(root: &Path, offline: bool) {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut command = Command::new(python);
    command
        .current_dir(root)
        .args(["-B", "scripts/build-platform/prepare.py"]);
    if offline {
        command.arg("--offline");
    }
    run(&mut command);
}

fn run(command: &mut Command) {
    match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("Could not start {:?}: {error}", command.get_program());
            process::exit(1);
        }
    }
}

fn main() {
    let mut args = env::args_os().skip(1);
    let platform = args.next();
    let args: Vec<_> = args.collect();
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut build = match platform.as_deref().and_then(OsStr::to_str) {
        Some("prepare") => match args.as_slice() {
            [] => return prepare(root, false),
            [flag] if flag == "--offline" => return prepare(root, true),
            _ => {
                eprintln!("{USAGE}");
                process::exit(2);
            }
        },
        Some("desktop") => {
            prepare(
                root,
                args.iter()
                    .any(|arg| arg == "--offline" || arg == "--frozen"),
            );
            let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut build = Command::new(cargo);
            build.args(["build", "--package", "bamboo-launcher"]);
            build
        }
        Some("android") if !args.is_empty() => {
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

    run(build.current_dir(root).args(args));
}
