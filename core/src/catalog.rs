use bamboo_i18n::{Arguments, Catalog, Formatter};
use std::fmt::Display;

include!(concat!(env!("OUT_DIR"), "/launcher_i18n.rs"));

inventory::submit! {
    Catalog {
        message: english_translation,
        format: english_format,
    }
}

fn named<'a>(args: Arguments<'a>, name: &str) -> &'a dyn Display {
    args.iter()
        .find_map(|(key, value)| (*key == name).then_some(*value))
        .expect("translated format argument must match its source")
}

#[cfg(test)]
#[path = "../../test/core/catalog.rs"]
mod tests;
