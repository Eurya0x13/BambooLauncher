use super::*;
use transfer::SourcePolicy as _;

#[test]
fn api_header_is_scoped_to_the_api_and_never_the_file_policy() -> Result<()> {
    let client = Client {
        base: Url::parse(BASE)?,
        access: CurseForgeAccess::Official(HeaderValue::from_static("fixture")),
    };
    let api = client.url("mods/files")?;
    let cdn = Url::parse("https://edge.forgecdn.net/files/1/2/mod.jar")?;

    assert!(client.allows(&api, false));
    assert!(!client.allows(&api, true));
    assert!(!client.allows(&cdn, false));
    assert!(!client.allows(&client.url("../other")?, false));
    assert!(client.header().is_some());
    assert!(client.access.allows(&cdn, false));
    assert!(client.access.header().is_none());

    Ok(())
}

#[test]
fn api_queries_do_not_follow_redirects_or_repeat_posts() -> Result<()> {
    for (code, extra) in [
        (200, ""),
        (401, ""),
        (403, ""),
        (429, ""),
        (503, ""),
        (307, "Location: /v1/next\r\n"),
    ] {
        let response = format!(
            "HTTP/1.1 {code} Fixture\r\n{extra}Content-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (url, server) = transfer::serve(vec![response]);
        let base = Url::parse(&url)?.join("/v1/")?;
        let client = Client {
            base: base.clone(),
            access: CurseForgeAccess::Preview(base),
        };
        let result = client.post::<serde_json::Value>("mods", &serde_json::json!({}));

        if code == 200 {
            assert_eq!(result?, serde_json::json!({}));
        } else {
            let error = format!("{:#}", result.unwrap_err());
            if matches!(code, 401 | 403) {
                assert!(error.contains("未授权"));
            } else {
                assert!(error.contains(&code.to_string()), "{error}");
            }
        }

        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].post && !requests[0].has_api_key);
        assert_eq!(requests[0].body, b"{}");
    }

    Ok(())
}

#[test]
fn authorized_query_sends_the_header_only_inside_the_api_scope() -> Result<()> {
    let (url, server) = transfer::serve(vec![
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    ]);
    let client = Client {
        base: Url::parse(&url)?.join("/v1/")?,
        access: CurseForgeAccess::Official(HeaderValue::from_static("fixture")),
    };
    let response: serde_json::Value = client.get(client.url("mods")?)?;

    assert_eq!(response, serde_json::json!({}));
    let requests = server.join().unwrap();
    assert!(requests[0].has_api_key && !requests[0].post);

    Ok(())
}
