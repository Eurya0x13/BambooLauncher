use super::*;

fn challenge(now: Instant) -> MicrosoftLogin {
    MicrosoftLogin::Running {
        id: Arc::new(()),
        _cancel: mpsc::channel().0,
        progress: Some(microsoft::SignInProgress::AwaitingAuthorization(
            microsoft::Verification {
                code: "EXAMPLE".into(),
                uri: "https://www.microsoft.com/link".into(),
            },
        )),
        open_at: Some(now + Duration::from_secs(2)),
    }
}

#[test]
fn browser_opens_once_after_two_seconds_or_immediately_on_manual_open() {
    let now = Instant::now();
    let due = now + Duration::from_secs(2);
    let mut login = challenge(now);

    assert_eq!(
        login.browser_uri(Some(due - Duration::from_millis(1))),
        None
    );
    assert_eq!(
        login.browser_uri(Some(due)),
        Some("https://www.microsoft.com/link")
    );
    assert_eq!(login.browser_uri(Some(due)), None);
    let mut login = challenge(now);
    assert!(login.browser_uri(None).is_some());
    assert_eq!(login.browser_uri(Some(due)), None);
    assert!(login.browser_uri(None).is_some());
    assert!(MicrosoftLogin::Idle.browser_uri(Some(due)).is_none());

    if let MicrosoftLogin::Running { progress, .. } = &mut login {
        *progress = Some(microsoft::SignInProgress::CheckingXbox);
    }

    assert!(login.browser_uri(None).is_none());
}

#[test]
fn auth_results_and_profile_lists_fit_their_contents() {
    let pending = challenge(Instant::now());
    let success = MicrosoftLogin::Complete {
        uuid: Uuid::nil(),
        name: "Test".into(),
    };
    let failure = MicrosoftLogin::Failed("offline".into());
    assert!(AccountStep::Microsoft.reserve_auth_height(&pending, false));
    assert!(!AccountStep::Microsoft.reserve_auth_height(&success, false));
    assert!(!AccountStep::Microsoft.reserve_auth_height(&failure, false));
    assert!(AccountStep::External.reserve_auth_height(&MicrosoftLogin::Idle, false));
    assert!(!AccountStep::External.reserve_auth_height(&MicrosoftLogin::Idle, true));
}
