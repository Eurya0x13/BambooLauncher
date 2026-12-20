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
