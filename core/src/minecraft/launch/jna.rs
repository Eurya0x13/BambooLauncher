pub(super) fn dispatch_library<'a>(
    mut coordinates: impl Iterator<Item = &'a str>,
) -> Option<&'static str> {
    // Read the first Java binding in classpath order, including loader overrides.
    let version = coordinates.find_map(|coordinate| {
        let version = coordinate.strip_prefix("net.java.dev.jna:jna:")?;
        (!version.contains(':')).then_some(version)
    })?;
    // Version.VERSION_NATIVE in the published Java jars defines the required ABI.
    // JNA accepts the same native major with an equal or newer native minor.
    match version {
        "4.4.0" => Some("libbamboo_jnidispatch_5_1.so"),
        "5.8.0" | "5.9.0" | "5.10.0" | "5.12.1" | "5.13.0" => Some("libbamboo_jnidispatch_6_1.so"),
        // JNA 5.14–5.17 use the APK's default dispatch library (native 7.0).
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/launch/jna.rs"]
mod tests;
