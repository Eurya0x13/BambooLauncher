use super::transfer;
use anyhow::Result;
use std::time::Duration;

#[test]
fn paused_installations_leave_capacity_for_new_jobs_and_cancel_without_running() -> Result<()> {
    use crate::minecraft::{DownloadOptions, Job};
    let queued = (0..24)
        .map(|_| {
            Job::spawn(
                DownloadOptions {
                    paused: true,
                    ..Default::default()
                },
                "paused",
                |_| Ok(1),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let active = Job::spawn(DownloadOptions::default(), "active", |_| {
        transfer::run(async {
            tokio::task::yield_now().await;
            Ok(2)
        })
    })?;
    assert_eq!(active.result.recv_timeout(Duration::from_secs(3))??, 2);

    for (i, job) in queued.into_iter().enumerate() {
        if i == 0 {
            job.set_paused(false);
            assert_eq!(job.result.recv_timeout(Duration::from_secs(3))??, 1);
        } else {
            job.cancel();
            assert!(job.result.recv_timeout(Duration::from_secs(3))?.is_err());
        }
    }

    Ok(())
}
