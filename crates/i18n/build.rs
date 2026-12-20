use std::{env, fmt::Write, fs, path::PathBuf};

use toml::Table;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const ENGLISH: &str = "../../core/assets/locales/en-US.toml";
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

    // Both format strings are compiled by Rust, including named placeholders and format traits.
    generated.push_str("#[macro_export]\nmacro_rules! tr_format {\n");

    for (source, translation) in catalog["formats"].as_table().ok_or("missing formats")? {
        if !source.contains('{') {
            return Err(format!("Move plain translation {source:?} to [messages]").into());
        }

        let translation = translation.as_str().ok_or("invalid template translation")?;
        writeln!(
            generated,
            "({source:?} $(, $($args:tt)*)?) => {{\n\
                if $crate::i18n::Locale::current() == $crate::i18n::Locale::English {{\n\
                    format!({translation:?} $(, $($args)*)?)\n\
                }} else {{\n\
                    format!({source:?} $(, $($args)*)?)\n\
                }}\n\
            }};"
        )?;
    }

    generated.push_str("}\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output path")?);
    fs::write(out.join("launcher_i18n.rs"), generated)?;

    Ok(())
}
