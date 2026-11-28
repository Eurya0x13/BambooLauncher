use super::*;

#[test]
fn selects_one_dispatch_library_per_verified_abi() {
    for (versions, library) in [
        (&["3.4.0"][..], Some("libbamboo_jnidispatch_3_4.so")),
        (&["4.4.0"][..], Some("libbamboo_jnidispatch_5_1.so")),
        (
            &["5.8.0", "5.9.0", "5.10.0", "5.12.1", "5.13.0"][..],
            Some("libbamboo_jnidispatch_6_1.so"),
        ),
        (&["5.14.0", "5.15.0", "5.17.0"][..], None),
    ] {
        for version in versions {
            let coordinate = format!("net.java.dev.jna:jna:{version}");
            assert_eq!(dispatch_library([coordinate.as_str()].into_iter()), library);
        }
    }
}

#[test]
fn resolves_the_first_java_binding_and_ignores_platform_artifacts() {
    let libraries = [
        "net.java.dev.jna:jna-platform:5.17.0",
        "net.java.dev.jna:jna:5.17.0:natives-linux",
        "net.java.dev.jna:jna:5.13.0",
        "net.java.dev.jna:platform:3.4.0",
        "net.java.dev.jna:jna:3.4.0",
    ];
    assert_eq!(
        dispatch_library(libraries.into_iter()),
        Some("libbamboo_jnidispatch_6_1.so"),
    );
    assert_eq!(dispatch_library(libraries[..2].iter().copied()), None);
    assert_eq!(
        dispatch_library(libraries[3..].iter().copied()),
        Some("libbamboo_jnidispatch_3_4.so"),
    );
    assert_eq!(
        dispatch_library(["net.java.dev.jna:jna:6.0.0", libraries[2]].into_iter()),
        None,
    );
}
