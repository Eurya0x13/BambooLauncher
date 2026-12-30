use std::borrow::Cow;

use anyhow::{Context as _, Result, ensure};

pub(super) fn invocation_arguments(java: &[String]) -> Result<Vec<Cow<'_, str>>> {
    let mut options = Vec::with_capacity(java.len());
    let mut arguments = java.iter().map(String::as_str);

    while let Some(argument) = arguments.next() {
        let option = match argument {
            "-cp" | "-classpath" | "--class-path" => {
                arguments
                    .next()
                    .context(tr!("JVM 参数缺少 classpath 值。"))?;
                continue;
            }
            "-p" => "--module-path",
            "--module-path"
            | "--upgrade-module-path"
            | "--patch-module"
            | "--add-modules"
            | "--limit-modules"
            | "--add-reads"
            | "--add-exports"
            | "--add-opens"
            | "--enable-native-access" => argument,
            _ => {
                if !argument.starts_with("--class-path=")
                    && !argument.starts_with("-Djava.library.path=")
                {
                    options.push(Cow::Borrowed(argument));
                }

                continue;
            }
        };

        // The Invocation API requires JPMS options and their values in a single string.
        let value = arguments
            .next()
            .context("JVM module option requires a value")?;
        ensure!(
            !value.is_empty() && !value.starts_with('-'),
            "missing value for {argument}"
        );
        options.push(Cow::Owned(format!("{option}={value}")));
    }

    Ok(options)
}

// Match host/launch.c. The host appends 15 common options, two LWJGL 3 library
// paths and a native Vulkan flag when needed. LWJGL 2 adds the framebuffer size.
pub(super) fn launch_request(
    fields: &[String; 12],
    java: &[Cow<'_, str>],
    game: &[String],
    legacy: bool,
    vulkan: bool,
) -> Result<Vec<u8>> {
    const LIMIT: usize = 1024 * 1024;
    let host_options = 15 + if legacy { 0 } else { 2 } + usize::from(vulkan);
    let size_args = if legacy { 4 } else { 0 };
    ensure!(
        java.len() <= 256 - host_options && game.len() <= 512 - size_args,
        tr!("Android 启动参数过多，请减少 JVM 或游戏参数。")
    );

    let count = java.len().to_string();
    let mut request = Vec::new();
    for field in fields
        .iter()
        .map(String::as_str)
        .chain([count.as_str()])
        .chain(java.iter().map(|argument| argument.as_ref()))
        .chain(game.iter().map(String::as_str))
    {
        ensure!(
            field.len() < LIMIT - request.len(),
            tr!("Android 启动请求超过 1 MiB，请缩短参数或类路径。")
        );
        ensure!(!field.contains('\0'), tr!("JVM 参数包含无效字符"));
        request.extend_from_slice(field.as_bytes());
        request.push(0);
    }

    Ok(request)
}
