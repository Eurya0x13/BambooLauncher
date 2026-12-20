use std::{env, fmt::Write, fs, path::PathBuf};

use toml::Table;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const ENGLISH: &str = "assets/locales/en-US.toml";
    println!("cargo:rerun-if-changed={ENGLISH}");
    let catalog: Table = toml::from_str(&fs::read_to_string(ENGLISH)?)?;
    let mut generated = String::from(
        "fn english_translation(message: &str) -> Option<&'static str> {\nmatch message {\n",
    );

    for (source, translation) in catalog["messages"].as_table().ok_or("missing messages")? {
        let translation = translation.as_str().ok_or("invalid message translation")?;
        writeln!(generated, "{source:?} => Some({translation:?}),")?;
    }

    generated.push_str("_ => None,\n}\n}\n");

    generated.push_str("fn english_format(source: &str) -> Option<Formatter> {\nmatch source {\n");

    for (source, translation) in catalog["formats"].as_table().ok_or("missing formats")? {
        if !source.contains('{') {
            return Err(format!("Move plain translation {source:?} to [messages]").into());
        }

        let translation = translation.as_str().ok_or("invalid template translation")?;
        let mut arguments = String::new();
        let mut named = std::collections::BTreeSet::new();
        let mut position = 0;

        // Positional arguments precede named ones. Rust checks the translated format string.
        for field in source.split('{').skip(1) {
            let key = field.split([':', '}']).next().unwrap();
            if key.is_empty() {
                write!(arguments, ", args[{position}].1")?;
                position += 1;
            } else {
                named.insert(key);
            }
        }

        for key in named {
            write!(arguments, ", {key} = named(args, {key:?})")?;
        }

        writeln!(
            generated,
            "{source:?} => Some(|args| format!({translation:?}{arguments})),"
        )?;
    }

    generated.push_str("_ => None,\n}\n}\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output path")?);
    fs::write(out.join("launcher_i18n.rs"), generated)?;

    Ok(())
}
