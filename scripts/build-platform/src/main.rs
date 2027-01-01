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
    [glibc-worker checkout]
  cargo build-platform android [--profile fast] --dev-shell <validation directory>
  cargo build-platform android [--profile fast] --launcher-only <validation directory>";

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
            build.env("CARGO_PROFILE_RELEASE_DEBUG", "2");
            build.env("CARGO_PROFILE_RELEASE_STRIP", "none");
            build
        }
        Some("android") if !args.is_empty() => {
            if matches!(
                args.first().and_then(|arg| arg.to_str()),
                Some("-h" | "--help")
            ) {
                println!("{USAGE}");
                return;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    const MODES: [&str; 2] = ["--dev-shell", "--launcher-only"];
    // An impossible directory stops valid invocations before lock or SDK access.
    const DIR: &str = "/dev/null/validation";

    fn check(args: &[&str], vars: &[(&str, &str)], expected: i32) {
        let output = Command::new("bash")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("../android/build-validation.sh")
            .args(args)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap())
            // toolchain.sh resolves the default SDK path before checking DIR.
            .env("HOME", concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{args:?} {vars:?} {stderr}"
        );
        if expected == 1 {
            assert!(stderr.contains(DIR), "{stderr}");
        }
    }

    #[test]
    fn development_modes_accept_fast_only() {
        for mode in MODES {
            check(&[mode, DIR], &[], 1);
            check(&["--profile", "fast", mode, DIR], &[], 1);
            check(&[mode, "--profile", "fast", DIR], &[], 1);
            check(&[mode, "--profile", "release", DIR], &[], 2);
            check(&["--release", "v1", mode, DIR], &[], 2);
            check(&[mode, DIR, "checkout"], &[], 2);
            check(&[mode], &[], 2);
            check(&[DIR, mode], &[], 2);
            for other in MODES {
                check(&[mode, other, DIR], &[], 2);
            }
        }
    }

    #[test]
    fn development_modes_reject_variants() {
        for mode in MODES {
            for variant in [
                ("BAMBOO_ANDROID_FRAME_BASELINE", "system-egl"),
                ("BAMBOO_ANDROID_FRAME_TIMELINE", "1"),
                ("BAMBOO_ANDROID_PERFORMANCE_TUNER", "1"),
                ("BAMBOO_ANDROID_FILAMENT_PACING", "1"),
                ("BAMBOO_ANDROID_SWAPPY", "1"),
                ("BAMBOO_VULKAN_PROBE_DRIVER_DIR", "driver"),
                ("BAMBOO_MGL_ARCHIVE", "archive"),
                ("BAMBOO_KOPPER_ARCHIVE", "archive"),
                ("BAMBOO_GLIBC_WORKER_SOURCE", "checkout"),
            ] {
                check(&[mode, DIR], &[variant], 2);
            }
        }
    }

    #[test]
    fn signed_releases_reject_local_runtime_inputs() {
        let release = ["--release", "v1", DIR];
        check(&release, &[("BAMBOO_KOPPER_ARCHIVE", "local")], 2);
        check(&[DIR], &[("BAMBOO_KOPPER_ARCHIVE", "Cargo.toml")], 1);
        check(&["--release", "v1", DIR, "checkout"], &[], 2);
        for key in [
            "BAMBOO_GLIBC_WORKER_SOURCE",
            "BAMBOO_ANDROID_JNI_SDK",
            "BAMBOO_JDK_MULTI",
            "BAMBOO_MGL_ARCHIVE",
            "BAMBOO_MGL_SHA256",
            "BAMBOO_VULKAN_PROBE_DRIVER_DIR",
        ] {
            check(&release, &[(key, "local")], 2);
            check(&["--profile", "release", DIR], &[(key, "local")], 1);
        }
    }

    #[test]
    fn normal_build_options_remain_available() {
        check(&[DIR, "checkout"], &[], 1);
        check(&["--profile", "release", DIR], &[], 1);
        check(&["--release", "v1", DIR], &[], 1);
        check(&[DIR], &[("BAMBOO_ANDROID_FRAME_TIMELINE", "1")], 1);
    }
}
