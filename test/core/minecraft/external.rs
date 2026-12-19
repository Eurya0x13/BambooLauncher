use super::*;

fn reply(id: Uuid) -> Response {
    serde_json::from_value(json!({
        "accessToken":"fixture","clientToken":"client",
        "availableProfiles":[{"id":id.simple().to_string(),"name":"Alice"}]
    }))
    .unwrap()
}

#[test]
fn roots_and_role_selection_are_bound_to_site_and_client() -> Result<()> {
    assert_eq!(
        root(" https://EXAMPLE.org/api/yggdrasil ")?,
        "https://example.org/api/yggdrasil/"
    );

    for input in [
        "http://example.org/",
        "https://user:pw@example.org/",
        "https://example.org/?code=value",
        "https://example.org/#key",
        "file:///tmp/server",
    ] {
        assert!(root(input).is_err());
    }

    let id = Uuid::from_u128(12);
    assert!(parse("a".into(), "other", reply(id)).is_err());

    let Login::Choose(list) = parse("a".into(), "client", reply(id))? else {
        panic!()
    };

    assert!(list.choose(Uuid::nil()).is_err());
    let mut none = reply(id);
    none.available_profiles.clear();
    assert!(parse("a".into(), "client", none).is_err());
    let mut duplicate = reply(id);
    duplicate
        .available_profiles
        .push(duplicate.available_profiles[0].clone());
    assert!(parse("a".into(), "client", duplicate).is_err());

    Ok(())
}

#[test]
fn different_sites_can_use_the_same_profile_and_stale_refreshes_cannot_overwrite_login()
-> Result<()> {
    let id = Uuid::from_u128(12);
    let mut data = reply(id);
    data.selected_profile = data.available_profiles.pop();

    let Login::Complete(first) = parse("https://one.example/".into(), "client", data)? else {
        panic!()
    };

    let mut second = first.clone();
    second.server = "https://two.example/".into();
    let mut accounts = store::Accounts::default();
    accounts.set_external(first.clone())?;
    accounts.set_external(second.clone())?;
    assert_ne!(first.key(), second.key());
    assert_ne!(first.key(), id);
    assert_eq!(accounts.active, Some(first.key()));
    accounts.select(second.key())?;
    let mut renewed = first.clone();
    renewed.token = "new".into();
    replace(&mut accounts, &first, &renewed)?;
    assert!(replace(&mut accounts, &first, &renewed).is_err());
    let json = serde_json::to_string(&accounts)?;
    assert!(!json.contains("password"));
    let mut saved: store::Accounts = serde_json::from_str(&json)?;
    saved.remove(second.key())?;
    assert_eq!(saved.active, Some(first.key()));
    assert_eq!(saved.external[0].token, "new");

    Ok(())
}

#[test]
fn expired_sessions_refresh_only_once_and_never_switch_role() -> Result<()> {
    fn fixture(status: u16, data: Value) -> Reply {
        Ok(ureq::http::Response::builder()
            .status(status)
            .body(ureq::Body::builder().data(serde_json::to_vec(&data)?))?)
    }

    let mut data = reply(Uuid::from_u128(777));
    data.selected_profile = data.available_profiles.pop();

    let Login::Complete(account) = parse("https://auth.example/".into(), "client", data)? else {
        panic!()
    };

    let calls = |status, id| {
        let mut requests = Vec::new();
        let result = validate(&account, |server, method, payload| {
            assert_eq!(server, account.server);
            assert_eq!(payload, &tokens(&account));
            requests.push(method.to_string());

            match method {
                "validate" => fixture(403, Value::Null),
                "refresh" => fixture(
                    status,
                    json!({"clientToken":"client","accessToken":"new",
                   "selectedProfile":{"id":id,"name":"Updated"}}),
                ),
                _ => panic!(),
            }
        });
        assert_eq!(requests, ["validate", "refresh"]);
        result
    };
    let refreshed = calls(200, account.profile.id)?;

    assert_eq!(refreshed.token, "new");
    assert_eq!(refreshed.profile.name, "Updated");
    assert!(calls(200, Uuid::from_u128(888)).is_err());
    assert!(
        calls(403, account.profile.id)
            .err()
            .unwrap()
            .is::<ReauthorizationRequired>()
    );

    for status in [204, 429, 503] {
        let result = validate(&account, |_, method, _| {
            assert_eq!(method, "validate");
            fixture(status, Value::Null)
        });
        assert_eq!(result.is_ok(), status == 204);
    }

    refresh(&account, true, |_, _, body| {
        assert_eq!(
            body["selectedProfile"]["id"],
            account.profile.id.simple().to_string()
        );

        fixture(
            200,
            json!({"clientToken":"client","accessToken":"bound","selectedProfile":account.profile}),
        )
    })?;

    Ok(())
}
