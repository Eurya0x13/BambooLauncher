use super::*;
use futures_util::poll;
use url::Url;

fn origin(port: u16) -> Origin {
    Url::parse(&format!("http://127.0.0.1:{port}"))
        .unwrap()
        .origin()
}

async fn fill(pool: &Network, job: Job) -> Vec<Slot<'_>> {
    let mut slots = Vec::new();
    for _ in 0..LIMIT {
        slots.push(pool.acquire(job, origin(1)).await);
    }

    slots
}

#[test]
fn loans_idle_capacity_then_balances_jobs_and_actual_origins() {
    crate::download::run(async {
        let pool = Network::default();
        let busy = Job::default();
        let mut slots = fill(&pool, busy).await;
        let mut backlog = Box::pin(pool.acquire(busy, origin(1)));
        let mut other = Box::pin(pool.acquire(busy, origin(2)));
        let mut late = Box::pin(pool.acquire(Job::default(), origin(2)));

        assert!(poll!(&mut backlog).is_pending());
        assert!(poll!(&mut other).is_pending());
        assert!(poll!(&mut late).is_pending());
        slots.pop();
        let newcomer = poll!(&mut late);
        assert!(newcomer.is_ready());
        assert!(poll!(&mut other).is_pending());
        drop(newcomer);
        let healthy = poll!(&mut other);
        assert!(healthy.is_ready());
        assert!(poll!(&mut backlog).is_pending());
        drop(healthy);
        assert!(poll!(&mut backlog).is_ready());
        drop(slots);
        let state = pool.0.lock().unwrap();
        assert!(state.queue.is_empty());
        assert_eq!(state.active.len(), 0);

        Ok(())
    })
    .unwrap();
}

#[test]
fn cancellation_before_and_after_grant_returns_exactly_one_slot() {
    crate::download::run(async {
        let pool = Network::default();
        let job = Job::default();
        let mut slots = fill(&pool, job).await;
        let mut cancelled = Box::pin(pool.acquire(job, origin(1)));
        let mut assigned = Box::pin(pool.acquire(job, origin(1)));
        let mut next = Box::pin(pool.acquire(job, origin(1)));

        assert!(poll!(&mut cancelled).is_pending());
        assert!(poll!(&mut assigned).is_pending());
        assert!(poll!(&mut next).is_pending());
        drop(cancelled);
        assert_eq!(pool.0.lock().unwrap().queue.len(), 2);
        slots.pop();
        assert!(poll!(&mut next).is_pending());
        drop(assigned);
        assert!(poll!(&mut next).is_ready());
        assert_eq!(pool.0.lock().unwrap().active.len(), LIMIT - 1);
        drop(slots);
        assert_eq!(pool.0.lock().unwrap().active.len(), 0);

        Ok(())
    })
    .unwrap();
}

#[test]
fn continuous_newcomers_do_not_starve_old_requests() {
    crate::download::run(async {
        let pool = Network::default();
        let busy = Job::default();
        let mut slots = fill(&pool, busy).await;
        let mut old = Box::pin(pool.acquire(busy, origin(1)));

        assert!(poll!(&mut old).is_pending());

        for i in 0..LIMIT {
            let mut newcomer = Box::pin(pool.acquire(Job::default(), origin(2)));
            assert!(poll!(&mut newcomer).is_pending());
            slots.pop();
            assert!(poll!(&mut old).is_pending());
            slots.push(newcomer.await);

            // Reset Tokio's 128-poll cooperative budget so the final synchronous
            // poll!(&mut old) observes the granted oneshot immediately.
            if i % 64 == 63 {
                tokio::task::yield_now().await;
            }
        }

        let mut newcomer = Box::pin(pool.acquire(Job::default(), origin(2)));
        assert!(poll!(&mut newcomer).is_pending());
        slots.pop();
        assert!(poll!(&mut old).is_ready());
        assert!(poll!(&mut newcomer).is_ready());

        Ok(())
    })
    .unwrap();
}

#[test]
fn a_saturated_origin_cannot_delay_another_origin_for_an_entire_second_wave() {
    crate::download::run(async {
        let pool = Network::default();
        let busy = Job::default();
        let mut slots = fill(&pool, busy).await;

        // New jobs may have no active requests yet, but all target the same
        // saturated server. The busy job also needs a different server.
        let mut queue = Vec::new();

        for _ in 0..LIMIT * 2 {
            let mut pending = Box::pin(pool.acquire(Job::default(), origin(1)));
            assert!(poll!(&mut pending).is_pending());
            queue.push(pending);
        }

        let mut healthy = Box::pin(pool.acquire(busy, origin(2)));
        assert!(poll!(&mut healthy).is_pending());
        slots.pop();
        assert!(poll!(&mut healthy).is_ready());

        for _ in 0..LIMIT - 2 {
            slots.pop();
        }

        let mut later = Box::pin(pool.acquire(busy, origin(2)));
        assert!(poll!(&mut later).is_pending());

        // The final original slot goes to the aged head of the queue.
        drop(slots.pop().unwrap());
        assert!(poll!(&mut later).is_pending());

        // Complete one of the requests already granted a slot in wave two.
        assert!(poll!(&mut queue[0]).is_ready());
        assert!(poll!(&mut later).is_ready());
        drop(queue);
        drop(slots);
        assert_eq!(pool.0.lock().unwrap().active.len(), 0);

        Ok(())
    })
    .unwrap();
}
