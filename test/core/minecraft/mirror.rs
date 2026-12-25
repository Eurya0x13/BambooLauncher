use super::*;
use crate::minecraft::settings::{GameDownloadSource, GlobalSettings};

#[test]
fn maps_supported_game_and_loader_origins() {
    for (official, path) in [
        (
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
            "/mc/game/version_manifest_v2.json",
        ),
        (
            "https://piston-data.mojang.com/v1/objects/abc/client.jar",
            "/v1/objects/abc/client.jar",
        ),
        (
            "https://launcher.mojang.com/v1/objects/abc/client.jar",
            "/v1/objects/abc/client.jar",
        ),
        (
            "https://launchermeta.mojang.com/v1/packages/abc/1.12.2.json",
            "/v1/packages/abc/1.12.2.json",
        ),
        (
            "https://resources.download.minecraft.net/ab/abc",
            "/assets/ab/abc",
        ),
        (
            "https://libraries.minecraft.net/org/example/lib.jar",
            "/maven/org/example/lib.jar",
        ),
        (
            "https://meta.fabricmc.net/v2/versions/loader/1.21.4",
            "/fabric-meta/v2/versions/loader/1.21.4",
        ),
        (
            "https://maven.fabricmc.net/net/fabricmc/lib.jar",
            "/maven/net/fabricmc/lib.jar",
        ),
        (
            "https://maven.minecraftforge.net/net/minecraftforge/lib.jar",
            "/maven/net/minecraftforge/lib.jar",
        ),
        (
            "https://files.minecraftforge.net/maven/net/minecraftforge/lib.jar",
            "/maven/net/minecraftforge/lib.jar",
        ),
        (
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml",
            "/maven/net/neoforged/neoforge/maven-metadata.xml",
        ),
        (
            "https://maven.neoforged.net/releases/cpw/mods/modlauncher/\
             11.0.4/modlauncher-11.0.4.jar",
            "/maven/cpw/mods/modlauncher/11.0.4/modlauncher-11.0.4.jar",
        ),
    ] {
        let (mirrored, _) = mirror_url(official).unwrap();
        assert_eq!(mirrored.as_str(), format!("{BMCLAPI}{path}"));
    }
}

#[test]
fn leaves_other_providers_and_untrusted_urls_outside_the_mirror() {
    for url in [
        "https://cdn.modrinth.com/data/download.jar",
        "https://edge.forgecdn.net/files/download.jar",
        "https://meta.quiltmc.org/v3/versions/loader/1.21.4",
        "https://maven.neoforged.net/snapshots/net/neoforged/artifact.jar",
        "https://piston-meta.mojang.com.example.com/version.json",
        "https://someone@piston-meta.mojang.com/version.json",
        "http://piston-meta.mojang.com/version.json",
    ] {
        assert!(mirror_url(url).is_none(), "{url}");
    }

    for url in [
        "http://mirror.example.org/file",
        "https://someone@mirror.example.org/file",
        "https://127.0.0.1/file",
        "https://mirror.localhost/file",
        "https://mirror.local/file",
    ] {
        assert!(!secure_node(&Url::parse(url).unwrap()), "{url}");
    }

    assert!(secure_node(
        &Url::parse("https://node.example.org:443/file").unwrap()
    ));
}

#[test]
fn invalid_mirror_payload_falls_back_and_keeps_both_failures() -> Result<()> {
    assert_eq!(
        transfer::run(fallback(Ok(42), Source::Bmclapi, async || panic!(
            "official source was called"
        )))?,
        42
    );
    assert_eq!(
        transfer::run(fallback(
            Err(anyhow::anyhow!("invalid checksum")),
            Source::Bmclapi,
            async || Ok(73)
        ))?,
        73
    );
    let error = transfer::run(fallback::<()>(
        Err(anyhow::anyhow!("invalid checksum")),
        Source::Bmclapi,
        async || anyhow::bail!("official timed out"),
    ))
    .unwrap_err();
    let report = format!("{error:#}");
    assert!(report.contains("invalid checksum"));
    assert!(report.contains("official timed out"));

    Ok(())
}

#[test]
fn automatic_selection_uses_recent_transfers_and_resamples_the_slower_source() {
    let now = Instant::now();
    let mut route = RouteTimings::default();
    assert_eq!(route.preferred(now), Source::Bmclapi);
    assert_eq!(route.preferred(now), Source::Official);
    route.record(Source::Official, now, Some(0.8));
    route.record(Source::Bmclapi, now, Some(0.2));

    for _ in 2..RESAMPLE_EVERY - 1 {
        assert_eq!(route.preferred(now), Source::Bmclapi);
    }

    assert_eq!(route.preferred(now), Source::Official);
    assert_eq!(route.preferred(now), Source::Bmclapi);
    assert_eq!(route.preferred(now + SAMPLE_LIFETIME), Source::Official);
    assert_eq!(route.preferred(now + SAMPLE_LIFETIME), Source::Bmclapi);
}

#[test]
fn automatic_selection_fails_over_and_reconsiders_a_recovered_source() {
    let now = Instant::now();
    let mut route = RouteTimings::default();
    route.record(Source::Official, now, Some(0.1));
    route.record(Source::Bmclapi, now, Some(0.5));
    route.record(Source::Official, now, None);
    assert_eq!(route.preferred(now), Source::Bmclapi);
    assert_eq!(route.preferred(now + FAILURE_COOLDOWN), Source::Official);
    let result = transfer::run(fallback(
        Err(anyhow::anyhow!("official timed out")),
        Source::Official,
        async || Ok(73),
    ));
    assert_eq!(result.unwrap(), 73);
}

#[test]
fn download_source_is_persisted_and_defaults_for_existing_settings() -> Result<()> {
    let old: GlobalSettings = serde_json::from_str("{}")?;
    assert_eq!(old.download_source, GameDownloadSource::Official);
    assert_eq!(
        GlobalSettings::default().download_source,
        GameDownloadSource::Auto
    );

    for (download_source, _) in GameDownloadSource::OPTIONS {
        let selected = GlobalSettings {
            download_source,
            ..GlobalSettings::default()
        };
        let round_trip: GlobalSettings = serde_json::from_slice(&serde_json::to_vec(&selected)?)?;
        assert_eq!(round_trip, selected);
    }

    Ok(())
}

#[test]
fn loader_catalogs_use_current_mirror_indexes_and_official_mode_bypasses_them() -> Result<()> {
    for (catalog, path) in [
        (Catalog::Forge("1.21.4"), "/forge/minecraft/1.21.4"),
        (Catalog::ForgePromos, "/forge/promos"),
        (Catalog::NeoForge("26.3"), "/neoforge/list/26.3"),
    ] {
        assert_eq!(catalog.target().0.as_str(), format!("{BMCLAPI}{path}"));
    }

    let result = Catalog::NeoForge("26.3").fetch(
        &Control::with_source(GameDownloadSource::Official),
        |_| panic!("unexpected mirror request"),
        async |_| Ok(42),
    )?;
    assert_eq!(result, 42);
    Ok(())
}

#[test]
fn metadata_and_installer_routes_do_not_share_failed_sidecars() {
    let jar = "https://maven.neoforged.net/releases/net/neoforged/neoforge/\
        21.4.161/neoforge-21.4.161-installer.jar";
    let sidecar = format!("{jar}.sha1");
    assert!(mirror_url(&sidecar).unwrap().1 != mirror_url(jar).unwrap().1);
    let control = Control::with_source(GameDownloadSource::Bmclapi);
    for url in [
        super::super::VERSION_MANIFEST,
        "https://piston-meta.mojang.com/v1/packages/abc/26.3.json",
        "https://maven.neoforged.net/releases/net/neoforged/bus/8.0.2/bus-8.0.2.jar",
        jar,
    ] {
        let endpoints = choices(url, None, &control);
        assert!(endpoints[0].0.starts_with(BMCLAPI));
        assert_eq!(endpoints[1].0, url);
        assert_eq!(choices(url, None, &Control::default()).len(), 1);
    }
}

#[test]
fn mirror_tolerates_single_node_failures_and_retries_before_fallback() {
    let now = Instant::now();
    let mut route = RouteTimings::default();
    route.record(Source::Official, now, Some(0.8));
    route.record(Source::Bmclapi, now, Some(0.2));

    // One or two flaky community edge nodes should not ban the whole mirror route.
    route.record(Source::Bmclapi, now, None);
    assert_eq!(route.preferred(now), Source::Bmclapi);
    route.record(Source::Bmclapi, now, None);
    assert_eq!(route.preferred(now), Source::Bmclapi);

    // Reaching the consecutive failure threshold cools down the mirror with backoff.
    route.record(Source::Bmclapi, now, None);
    assert_eq!(route.preferred(now), Source::Official);
    assert_eq!(route.preferred(now + FAILURE_COOLDOWN), Source::Bmclapi);

    let url = "https://libraries.minecraft.net/org/example/lib.jar";
    let manual = choices(
        url,
        None,
        &Control::with_source(GameDownloadSource::Bmclapi),
    );
    assert_eq!(manual[0].2, 3);
    assert_eq!(manual[1].2, 2);

    let auto = choices(url, None, &Control::with_source(GameDownloadSource::Auto));
    assert!(
        auto.iter()
            .any(|(u, _, attempts, _)| u.starts_with(BMCLAPI) && *attempts == 2)
    );
}

#[test]
fn global_source_health_guides_cold_routes_away_from_slow_or_failing_official() {
    let now = Instant::now();
    let mut timings = Timings::default();
    timings.record(
        (Route::VersionCatalog, Metric::Metadata),
        Source::Bmclapi,
        now,
        Ok(0.1),
    );
    let eof = std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into();
    timings.record(
        (Route::VersionCatalog, Metric::Metadata),
        Source::Official,
        now,
        Err(&eof),
    );

    // A brand-new route immediately prefers BMCLAPI while Official is globally cooling down.
    assert_eq!(
        timings.preferred((Route::Assets, Metric::SmallFile), now),
        Source::Bmclapi
    );
    assert_eq!(
        timings.preferred((Route::Assets, Metric::SmallFile), now),
        Source::Bmclapi
    );

    let later = now + FAILURE_COOLDOWN + Duration::from_secs(1);
    timings.record(
        (Route::Assets, Metric::SmallFile),
        Source::Bmclapi,
        later,
        Ok(0.05),
    );
    timings.record(
        (Route::Assets, Metric::SmallFile),
        Source::Official,
        later,
        Ok(0.5),
    );

    // When BMCLAPI is decisively faster globally, a cold Maven route avoids poking Official.
    assert_eq!(
        timings.preferred((Route::MojangMaven, Metric::SmallFile), later),
        Source::Bmclapi
    );
    assert_eq!(
        timings.preferred((Route::MojangMaven, Metric::SmallFile), later),
        Source::Bmclapi
    );
}

#[test]
fn catalog_latency_does_not_compete_with_file_throughput() {
    let mut timings = Timings::default();
    let now = Instant::now();
    timings.record(
        (Route::VersionCatalog, Metric::Metadata),
        Source::Official,
        now,
        Ok(0.05),
    );
    timings.record(
        (Route::Assets, Metric::SmallFile),
        Source::Bmclapi,
        now,
        Ok(1e-6),
    );

    let key = (Route::MojangMaven, Metric::SmallFile);
    assert_eq!(timings.preferred(key, now), Source::Bmclapi);
    assert_eq!(timings.preferred(key, now), Source::Official);
}

#[test]
fn small_and_large_files_have_independent_sampling() {
    let mut timings = Timings::default();
    let now = Instant::now();
    timings.record(
        (Route::Client, Metric::LargeFile),
        Source::Official,
        now,
        Ok(1e-8),
    );
    timings.record(
        (Route::Client, Metric::LargeFile),
        Source::Bmclapi,
        now,
        Ok(1e-6),
    );

    assert_eq!(
        timings.preferred((Route::Assets, Metric::SmallFile), now),
        Source::Bmclapi
    );
    assert_eq!(
        timings.preferred((Route::MojangMaven, Metric::LargeFile), now),
        Source::Official
    );
}

#[test]
fn missing_checksum_does_not_cool_down_other_downloads() {
    let mut timings = Timings::default();
    let now = Instant::now();
    let eof = std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into();
    for _ in 0..MIRROR_FAILURE_THRESHOLD {
        timings.record(
            (Route::MavenChecksum, Metric::Metadata),
            Source::Bmclapi,
            now,
            Err(&eof),
        );
    }
    assert_eq!(
        timings.preferred((Route::NeoForgeMaven, Metric::SmallFile), now),
        Source::Bmclapi
    );
}

#[test]
fn rejected_payload_stays_local_to_its_route() {
    let mut timings = Timings::default();
    let now = Instant::now();
    let key = (Route::ForgeCatalog, Metric::Metadata);
    let error = anyhow::anyhow!("invalid catalog");
    timings.record(key, Source::Official, now, Err(&error));

    for _ in 0..2 {
        assert_eq!(timings.preferred(key, now), Source::Bmclapi);
    }

    let other = (Route::NeoForgeCatalog, Metric::Metadata);
    assert_eq!(timings.preferred(other, now), Source::Bmclapi);
    assert_eq!(timings.preferred(other, now), Source::Official);
}

#[test]
fn expired_failures_do_not_accumulate_into_a_new_cooldown() {
    let mut timing = Health::default();
    let now = Instant::now();
    for _ in 1..MIRROR_FAILURE_THRESHOLD {
        timing.record(Source::Bmclapi, now, false);
    }
    let later = now + SAMPLE_LIFETIME;
    timing.record(Source::Bmclapi, later, false);
    assert!(!timing.cooling_down(Source::Bmclapi, later));
}
