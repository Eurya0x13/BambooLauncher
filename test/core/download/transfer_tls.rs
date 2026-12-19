use super::*;

#[test]
#[ignore = "requires access to the public Minecraft HTTPS endpoint"]
fn bundled_roots_work_with_both_http_clients() -> Result<()> {
    let url = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
    ensure!(ureq::get(url).call()?.status().is_success());

    super::super::run(async {
        let response = client(false, false)?.get(url).send().await?;
        ensure!(response.status().is_success());
        Ok(())
    })
}
