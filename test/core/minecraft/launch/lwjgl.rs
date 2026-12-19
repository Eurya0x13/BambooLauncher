use serde_json::{Value, json};

use super::*;
use crate::minecraft::{
    Loader,
    launch::{Layer, android_dependencies},
    manifest::Platform,
};

fn library(group: &str, name: &str, version: &str) -> Value {
    let coordinate = format!("{group}:{name}:{version}");
    let path = format!(
        "{}/{name}/{version}/{name}-{version}.jar",
        group.replace('.', "/")
    );
    json!({
        "name": coordinate,
        "downloads": {
            "artifact": {
                "path": path,
                "size": 1,
                "sha1": "0000000000000000000000000000000000000000",
                "url": "https://libraries.minecraft.net/unused.jar"
            }
        }
    })
}

fn layer(version: &str, libraries: Vec<Value>) -> Layer {
    serde_json::from_value(json!({"id": version, "libraries": libraries})).unwrap()
}

#[test]
fn older_glfw_bindings_share_the_packaged_333_java_and_native_suite() -> Result<()> {
    let platform = Platform::android_arm64();
    for (game, revision) in [
        ("1.13", "3.1.6"),
        ("1.14", "3.2.0"),
        ("1.14.4", "3.2.1"),
        ("1.18.2", "3.2.2"),
        ("1.18.2", "3.2.3"),
        ("1.20.1", "3.3.1"),
        ("1.20.4", "3.3.2"),
    ] {
        let modules = [
            "lwjgl",
            "lwjgl-glfw",
            "lwjgl-opengl",
            "lwjgl-stb",
            "lwjgl-openal",
        ];
        let mut mac = library("org.lwjgl", "lwjgl", "3.2.1");
        mac["rules"] = json!([{"action": "allow", "os": {"name": "osx"}}]);
        let mut dependencies = vec![mac];
        dependencies.extend(modules.map(|name| library("org.lwjgl", name, revision)));
        dependencies.push(library("com.example", "other", "1.0"));
        let mut profile = layer(game, dependencies);
        let (libraries, bindings) =
            android_dependencies(&profile.id, &profile.libraries, None, &platform, "15")?;
        assert_eq!(bindings.version(), "3.3.3");
        assert_eq!(libraries.len(), 6);

        for (entry, name) in libraries.iter().zip(modules) {
            let pinned = compatibility_jar(&entry.library.name).unwrap();
            assert!(std::ptr::eq(entry.regular.unwrap(), pinned));
            assert_eq!(
                pinned.path.as_deref(),
                Some(format!("org/lwjgl/{name}/3.3.3/{name}-3.3.3.jar").as_str())
            );
            assert!(entry.native.is_none());
        }

        assert_eq!(
            libraries[5].regular.unwrap().path.as_deref(),
            Some("com/example/other/1.0/other-1.0.jar")
        );

        profile.libraries[2].name = format!("org.lwjgl:lwjgl-sdl:{revision}");
        assert!(
            android_dependencies(&profile.id, &profile.libraries, None, &platform, "15").is_err()
        );
    }

    Ok(())
}

#[test]
fn glfw_profile_preserves_mojang_freetype_and_the_unsafe_core_binding() -> Result<()> {
    let platform = Platform::android_arm64();
    for (version, unsafe_core) in [
        ("26.1", false),
        ("26.1.1", false),
        ("26.1.2", false),
        ("26.2", true),
    ] {
        let mut modules = [
            "lwjgl",
            "lwjgl-glfw",
            "lwjgl-opengl",
            "lwjgl-openal",
            "lwjgl-jemalloc",
            "lwjgl-stb",
            "lwjgl-tinyfd",
        ]
        .map(|name| library("org.lwjgl", name, "3.4.1"))
        .to_vec();
        modules.push(library(
            "org.lwjgl",
            "lwjgl-freetype",
            "3.4.1-mojang-2.15.0.3",
        ));

        if unsafe_core {
            modules[0]["name"] = json!("org.lwjgl:lwjgl:3.4.1:unsafe");
            modules[0]["downloads"]["artifact"]["path"] =
                json!("org/lwjgl/lwjgl/3.4.1/lwjgl-3.4.1-unsafe.jar");
            modules.extend(
                ["lwjgl-shaderc", "lwjgl-spvc", "lwjgl-vma", "lwjgl-vulkan"]
                    .map(|name| library("org.lwjgl", name, "3.4.1")),
            );
        }

        let mut game = layer(version, modules);
        let (libraries, bindings) =
            android_dependencies(&game.id, &game.libraries, None, &platform, "15")?;
        assert_eq!(bindings, Lwjgl::V341);
        assert_eq!(libraries.len(), game.libraries.len());
        assert!(libraries.iter().any(|entry| {
            entry.regular.is_some_and(|artifact| {
                artifact
                    .path
                    .as_deref()
                    .is_some_and(|path| path.ends_with("lwjgl-freetype-3.4.1-mojang-2.15.0.3.jar"))
            })
        }));

        if unsafe_core {
            assert!(libraries.iter().any(|entry| {
                entry.regular.is_some_and(|artifact| {
                    artifact
                        .path
                        .as_deref()
                        .is_some_and(|path| path.ends_with("lwjgl-3.4.1-unsafe.jar"))
                })
            }));
        }

        game.libraries[7].name = "org.lwjgl:lwjgl-freetype:3.4.3-mojang-2.15.0".into();
        assert!(android_dependencies(&game.id, &game.libraries, None, &platform, "15").is_err());
    }

    Ok(())
}

#[test]
fn mojang_sdl_jars_keep_their_java_artifacts_and_share_the_343_native_abi() -> Result<()> {
    let mut modules = [
        "lwjgl",
        "lwjgl-sdl",
        "lwjgl-opengl",
        "lwjgl-openal",
        "lwjgl-jemalloc",
        "lwjgl-stb",
        "lwjgl-shaderc",
        "lwjgl-spvc",
        "lwjgl-vma",
        "lwjgl-vulkan",
    ]
    .map(|name| library("org.lwjgl", name, "3.4.3-mojang"))
    .to_vec();
    modules.push(library(
        "org.lwjgl",
        "lwjgl-freetype",
        "3.4.3-mojang-2.15.0",
    ));
    let mut game = layer("26.4", modules);
    let platform = Platform::android_arm64();
    let (libraries, profile) =
        android_dependencies(&game.id, &game.libraries, None, &platform, "15")?;

    assert_eq!(profile.version(), "3.4.3");
    assert_eq!(libraries.len(), game.libraries.len());

    for entry in libraries {
        assert!(entry.native.is_none());
        assert!(
            entry
                .regular
                .unwrap()
                .path
                .as_deref()
                .unwrap()
                .contains("3.4.3-mojang")
        );
    }

    for revision in ["3.4.3", "3.4.3-mojang-unknown"] {
        game.libraries[1].name = format!("org.lwjgl:lwjgl-sdl:{revision}");
        assert!(android_dependencies(&game.id, &game.libraries, None, &platform, "15").is_err());
    }

    Ok(())
}

#[test]
fn sdl_profile_accepts_the_mojang_freetype_binding() -> Result<()> {
    let mut modules = [
        "lwjgl",
        "lwjgl-sdl",
        "lwjgl-opengl",
        "lwjgl-openal",
        "lwjgl-jemalloc",
        "lwjgl-stb",
        "lwjgl-shaderc",
        "lwjgl-spvc",
        "lwjgl-vma",
        "lwjgl-vulkan",
    ]
    .map(|name| library("org.lwjgl", name, "3.4.3"))
    .to_vec();
    modules.push(library(
        "org.lwjgl",
        "lwjgl-freetype",
        "3.4.3-mojang-2.15.0",
    ));
    let mut game = layer("26.3", modules);
    let platform = Platform::android_arm64();
    let (libraries, lwjgl) =
        android_dependencies(&game.id, &game.libraries, None, &platform, "15")?;

    assert_eq!(lwjgl.version(), "3.4.3");
    assert_eq!(libraries.len(), game.libraries.len());
    assert!(
        libraries
            .iter()
            .all(|module| module.regular.is_some() && module.native.is_none())
    );

    game.libraries[1].name = "org.lwjgl:lwjgl-sdl:3.4.1".into();
    assert!(android_dependencies(&game.id, &game.libraries, None, &platform, "15").is_err());
    game.libraries.remove(1);
    let error = android_dependencies(&game.id, &game.libraries, None, &platform, "15")
        .err()
        .expect("the Android SDL entry point requires the Java binding");
    assert!(error.to_string().contains("SDL3"));

    Ok(())
}

fn legacy_layer(version: &str, lwjgl: &str) -> Layer {
    let mut osx_lwjgl = library("org.lwjgl.lwjgl", "lwjgl", "2.9.2-nightly-20140822");
    osx_lwjgl["rules"] = json!([{"action":"allow", "os":{"name":"osx"}}]);

    layer(
        version,
        vec![
            osx_lwjgl,
            library("org.lwjgl.lwjgl", "lwjgl", lwjgl),
            library("org.lwjgl.lwjgl", "lwjgl_util", lwjgl),
            json!({
                "name": format!("org.lwjgl.lwjgl:lwjgl-platform:{lwjgl}"),
                "downloads": {},
                "natives": {"linux": "natives-linux", "osx": "natives-osx"}
            }),
        ],
    )
}

#[test]
fn old_clients_use_the_packaged_binding_and_keep_their_original_utility_jar() -> Result<()> {
    let platform = Platform::android_arm64();
    for (version, revision) in [
        ("1.6.1", "2.9.0"),
        ("1.6.2", "2.9.0"),
        ("1.6.4", "2.9.0"),
        ("1.7.2", "2.9.0"),
        ("1.7.4", "2.9.1-nightly-20131120"),
        ("1.7.5", "2.9.1"),
        ("1.7.9", "2.9.1"),
        ("1.7.10", "2.9.1"),
        ("1.8", "2.9.1"),
        ("1.8.1", "2.9.1"),
    ] {
        let game = legacy_layer(version, revision);
        let (libraries, bindings) =
            android_dependencies(&game.id, &game.libraries, None, &platform, "13")?;
        assert_eq!((bindings, bindings.version()), (Lwjgl::Legacy, "legacy"));
        assert_eq!(
            libraries
                .into_iter()
                .map(|entry| (
                    entry.library.name.clone(),
                    entry.regular.and_then(|file| file.path.clone()),
                    entry.native.is_some()
                ))
                .collect::<Vec<_>>(),
            [
                (
                    format!("org.lwjgl.lwjgl:lwjgl_util:{revision}"),
                    Some(format!(
                        "org/lwjgl/lwjgl/lwjgl_util/{revision}/lwjgl_util-{revision}.jar"
                    )),
                    false,
                ),
                (
                    format!("org.lwjgl.lwjgl:lwjgl-platform:{revision}"),
                    None,
                    false
                ),
            ]
        );
    }

    Ok(())
}

#[test]
fn rejects_unsupported_legacy_launches_and_mixed_bindings() {
    let platform = Platform::android_arm64();
    let old = legacy_layer("1.8", LEGACY_291);
    let loader = layer("forge", Vec::new());

    assert!(
        android_dependencies(
            &old.id,
            &old.libraries,
            Some((&loader, Loader::Forge)),
            &platform,
            "13"
        )
        .is_err()
    );

    for (version, revision) in [
        ("1.8", LEGACY_294),
        ("1.8.1", "2.9.2-nightly-20140822"),
        ("1.8.2", LEGACY_291),
        ("1.7.10", LEGACY_294),
        ("1.12.2", LEGACY_291),
        ("1.8.0", LEGACY_291),
    ] {
        let game = legacy_layer(version, revision);
        assert!(
            android_dependencies(&game.id, &game.libraries, None, &platform, "13").is_err(),
            "{version}"
        );
    }

    let mut mixed = legacy_layer("1.8.1", LEGACY_291);
    mixed.libraries[2].name = format!("org.lwjgl.lwjgl:lwjgl_util:{LEGACY_294}");
    assert!(android_dependencies(&mixed.id, &mixed.libraries, None, &platform, "13").is_err());

    let mut foreign = legacy_layer("1.8", LEGACY_291);
    foreign.libraries[2].name = "org.lwjgl:lwjgl_util:2.9.1".into();
    assert!(android_dependencies(&foreign.id, &foreign.libraries, None, &platform, "13").is_err());

    let mut missing = legacy_layer("1.8.1", LEGACY_291);
    missing.libraries.remove(2);
    assert!(android_dependencies(&missing.id, &missing.libraries, None, &platform, "13").is_err());
}

#[test]
fn launchwrapper_reuses_the_supported_legacy_binding() -> Result<()> {
    let platform = Platform::android_arm64();
    let mut game = legacy_layer("1.12.2", LEGACY_294);
    let mut forge = layer("1.12.2-forge1.12.2-14.23.5.2847", Vec::new());

    forge.inherits_from = Some(game.id.clone());
    forge.main_class = Some("net.minecraft.launchwrapper.Launch".into());
    let (libraries, bindings) = android_dependencies(
        &game.id,
        &game.libraries,
        Some((&forge, Loader::Forge)),
        &platform,
        "13",
    )?;
    assert_eq!(bindings, Lwjgl::Legacy);
    assert!(
        libraries
            .iter()
            .all(|entry| !entry.library.name.starts_with("org.lwjgl.lwjgl:lwjgl:"))
    );
    assert!(
        android_dependencies(
            &game.id,
            &game.libraries,
            Some((&forge, Loader::Fabric)),
            &platform,
            "13"
        )
        .is_err()
    );
    game.id = "1.13".into();
    forge.inherits_from = Some(game.id.clone());
    assert!(
        android_dependencies(
            &game.id,
            &game.libraries,
            Some((&forge, Loader::Forge)),
            &platform,
            "13"
        )
        .is_err()
    );

    Ok(())
}

#[test]
fn existing_lwjgl2_and_lwjgl3_launches_keep_their_bindings() -> Result<()> {
    let platform = Platform::android_arm64();
    let game = legacy_layer("1.12.2", LEGACY_294);
    let (libraries, bindings) =
        android_dependencies(&game.id, &game.libraries, None, &platform, "13")?;

    assert_eq!(bindings, Lwjgl::Legacy);
    assert!(
        libraries
            .iter()
            .any(|entry| entry.library.name == format!("org.lwjgl.lwjgl:lwjgl_util:{LEGACY_294}"))
    );
    assert!(
        !libraries
            .iter()
            .any(|entry| entry.library.name == format!("org.lwjgl.lwjgl:lwjgl:{LEGACY_294}"))
    );
    let game = legacy_layer("1.8.2", LEGACY_294);
    assert_eq!(
        android_dependencies(&game.id, &game.libraries, None, &platform, "13")?.1,
        Lwjgl::Legacy
    );

    for (revision, expected, module) in [
        ("3.3.3", Lwjgl::V333, "lwjgl-custom"),
        ("3.4.1", Lwjgl::V341, "lwjgl-spng"),
    ] {
        let mut game = layer(
            "modern",
            vec![
                library("org.lwjgl", "lwjgl", revision),
                library("org.lwjgl", module, revision),
            ],
        );
        let (libraries, bindings) =
            android_dependencies(&game.id, &game.libraries, None, &platform, "13")?;
        assert_eq!(
            (bindings, bindings.version(), libraries.len()),
            (expected, revision, 2)
        );
        game.libraries[1].name = format!("org.lwjgl:{module}:{LEGACY_291}");
        assert!(android_dependencies(&game.id, &game.libraries, None, &platform, "13").is_err());
    }

    Ok(())
}

#[test]
fn legacy_294_range_matches_supported_releases() {
    for version in ["1.8.2", "1.8.9", "1.9", "1.10.2", "1.11", "1.12", "1.12.2"] {
        assert!(legacy_294_vbo_release(version), "{version}");
    }

    for version in [
        "1.7.10",
        "1.8",
        "1.8.1",
        "1.12.2-pre2",
        "1.12.3",
        "1.13",
        "1.12.2.1",
    ] {
        assert!(!legacy_294_vbo_release(version), "{version}");
    }
}
