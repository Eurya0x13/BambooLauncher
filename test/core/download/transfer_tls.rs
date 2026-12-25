use super::*;

#[test]
#[ignore = "requires access to the public Minecraft HTTPS endpoint"]
fn bundled_roots_work_with_http_client() -> Result<()> {
    let url = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

    super::super::run(async {
        let response = client(false, false)?.get(url).send().await?;
        ensure!(response.status().is_success());
        Ok(())
    })
}
