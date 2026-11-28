use std::{
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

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
    bundle_minecraft_agent(&out)?;
    Ok(())
}

fn bundle_minecraft_agent(out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=BAMBOO_MINECRAFT_AGENT_DIR");
    let explicit = env::var_os("BAMBOO_MINECRAFT_AGENT_DIR");
    let directory = explicit.as_ref().map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/minecraft-agent"),
        PathBuf::from,
    );
    let agent = directory.join("bamboo-minecraft-agent.jar");
    let bridge = directory.join("bamboo-neoforge-bootstrap.jar");
    let legacy = directory.join("bamboo-legacy-renderer.jar");
    let payload = if env::var("CARGO_CFG_TARGET_OS")? != "android"
        && (explicit.is_some() || (agent.is_file() && bridge.is_file()))
    {
        let agent = agent.canonicalize()?;
        let bridge = bridge.canonicalize()?;
        println!("cargo:rerun-if-changed={}", agent.display());
        println!("cargo:rerun-if-changed={}", bridge.display());
        println!("cargo:rerun-if-changed={}", legacy.display());
        let legacy = if legacy.is_file() {
            format!("Some(include_bytes!({:?}))", legacy.canonicalize()?)
        } else {
            "None".to_owned()
        };
        format!(
            "Some(AgentAssets {{ agent: include_bytes!({agent:?}), bridge: include_bytes!({bridge:?}), legacy: {legacy} }})"
        )
    } else {
        "None".to_owned()
    };
    fs::write(
        out.join("minecraft_agent.rs"),
        format!("const ASSETS: Option<AgentAssets> = {payload};\n"),
    )?;
    Ok(())
}
