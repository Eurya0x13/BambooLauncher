use std::task::Poll;

use super::*;

#[test]
fn byte_budget_caps_large_files_and_still_admits_small_files() -> Result<()> {
    super::super::run(async {
        let a = Admission::default();
        let archive = Request::new(Priority::Content, Some(180 * MIB));
        let first = a.acquire(archive).await;
        let second = a.acquire(archive).await;
        let third = a.acquire(archive);

        tokio::pin!(third);
        assert!(futures_util::poll!(&mut third).is_pending());
        let small = a
            .acquire(Request::new(Priority::Launch, Some(32 * MIB)))
            .await;
        assert_eq!(a.state.lock().unwrap().bytes, BYTE_BUDGET);
        let too_much = a.acquire(Request::new(Priority::Content, Some(1)));
        tokio::pin!(too_much);
        assert!(futures_util::poll!(&mut too_much).is_pending());
        drop(first);

        let Poll::Ready(next) = futures_util::poll!(&mut third) else {
            panic!("a waiting archive must acquire the returned budget");
        };

        assert_eq!(a.state.lock().unwrap().large, LARGE_SLOTS);
        drop((small, second, next));
        assert!(futures_util::poll!(&mut too_much).is_ready());

        Ok(())
    })
}

#[test]
fn ready_metadata_precedes_an_older_asset() -> Result<()> {
    super::super::run(async {
        let a = Admission::default();
        let request = Request::new(Priority::Content, Some(1));
        let mut held = Vec::new();

        for _ in 0..WORKERS {
            held.push(a.acquire(request).await);
        }

        let asset = a.acquire(request);
        let metadata = a.acquire(Request::new(Priority::Metadata, Some(1)));
        tokio::pin!(asset, metadata);
        assert!(futures_util::poll!(&mut asset).is_pending());
        assert!(futures_util::poll!(&mut metadata).is_pending());
        held.pop();
        assert!(futures_util::poll!(&mut asset).is_pending());
        assert!(futures_util::poll!(&mut metadata).is_ready());

        Ok(())
    })
}
