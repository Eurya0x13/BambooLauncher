use super::*;
use crate::download::{FileAdmission, Priority};
use futures_util::stream;
use std::{cell::RefCell, time::Duration};
use tokio::sync::watch;

#[test]
fn a_later_batch_runs_before_the_first_origin_is_released() -> Result<()> {
    crate::download::run(async {
        let sent = RefCell::new(Vec::new());
        let gate = watch::Sender::new(false);
        let full = tokio::sync::Notify::new();
        let batches = stream::iter([Ok(0..64), Ok(64..128)]).chain(stream::once(async {
            full.notified().await;
            Ok(128..129)
        }));
        let control = Control::default();
        let work = dispatch(
            &control,
            batches,
            |i| {
                let url = if *i < 128 {
                    "http://localhost:8000"
                } else {
                    "http://localhost:8001"
                };

                Some(url::Url::parse(url).unwrap().origin())
            },
            |_, i, candidate| {
                sent.borrow_mut().push(i);
                let mut rx = gate.subscribe();
                let gate = &gate;
                let control = &control;
                let full = &full;

                async move {
                    let _file = FileAdmission::acquire(
                        control,
                        Priority::Content,
                        Some(1),
                        Some(&candidate),
                    )
                    .await?;

                    if i == HOST_LIMIT - 1 {
                        full.notify_one();
                    }

                    if i == 128 {
                        gate.send_replace(true);
                    } else {
                        rx.wait_for(|open| *open).await?;
                    }

                    Ok(())
                }
            },
        );

        tokio::time::timeout(Duration::from_secs(3), work).await??;
        let mut sent = sent.into_inner();
        assert!(sent.iter().position(|&i| i == 128).unwrap() <= HOST_LIMIT);
        sent.retain(|&i| i != 128);
        assert_eq!(sent, (0..128).collect::<Vec<_>>());

        Ok(())
    })
}

#[test]
fn scan_failure_cancels_pending_work_and_keeps_the_cause() -> Result<()> {
    crate::download::run(async {
        let control = Control::default();
        let batches = stream::iter([Ok(0..32), Err(anyhow::anyhow!("scan failed"))]);
        let err = dispatch(
            &control,
            batches,
            |_| None,
            |_, _, _| async {
                control
                    .until_interrupted(std::future::pending::<()>())
                    .await
            },
        )
        .await
        .unwrap_err();

        assert_eq!(err.to_string(), "scan failed");
        assert!(control.check_cancelled().is_err());

        Ok(())
    })
}
