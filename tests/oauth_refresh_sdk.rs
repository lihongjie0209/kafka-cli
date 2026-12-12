//! Real-clock regression tests for public SDK proactive refresh and shutdown.
use krafka::{
    auth::{AuthConfig, OAuthBearerToken, OAuthBearerTokenProviderHandle},
    network::{ConnectionConfig, ConnectionPool},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::Notify, task::JoinHandle};

fn epoch_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}
fn token(remaining_ms: i64) -> OAuthBearerToken {
    OAuthBearerToken::new("synthetic-refresh-token").with_lifetime_ms(epoch_ms() + remaining_ms)
}
struct AbortOnDrop(JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
async fn called(counter: &AtomicUsize, minimum: usize) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while counter.load(Ordering::Acquire) < minimum {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("refresh did not recalculate the cached token deadline");
}

#[tokio::test]
async fn initial_cache_update_wakes_a_task_started_before_first_retrieval() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let provider = OAuthBearerTokenProviderHandle::new(move || {
        let seen = seen.clone();
        async move {
            let call = seen.fetch_add(1, Ordering::AcqRel);
            Ok(token(if call == 0 { 31_100 } else { 120_000 }))
        }
    });
    let _task = AbortOnDrop(provider.start_refresh_task());
    // Ensure the original implementation has entered its cache=None sleep.
    tokio::time::sleep(Duration::from_millis(20)).await;
    provider.provide_token().await.unwrap();
    called(&calls, 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(calls.load(Ordering::Acquire), 2);
}

#[tokio::test]
async fn short_lifetime_has_a_minimum_schedule_instead_of_a_busy_loop() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let provider = OAuthBearerTokenProviderHandle::new(move || {
        let seen = seen.clone();
        async move {
            seen.fetch_add(1, Ordering::AcqRel);
            Ok(token(10_000))
        }
    });
    provider.provide_token().await.unwrap();
    let _task = AbortOnDrop(provider.start_refresh_task());
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        calls.load(Ordering::Acquire) <= 2,
        "short token caused unbounded refresh calls"
    );
}

struct InFlight(Arc<AtomicBool>);
impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[tokio::test]
async fn shutdown_drops_inflight_future_and_releases_refresh_serialization() {
    let calls = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(Notify::new());
    let seen = calls.clone();
    let observed_drop = dropped.clone();
    let observed_enter = entered.clone();
    let provider = OAuthBearerTokenProviderHandle::new(move || {
        let (seen, dropped, entered) =
            (seen.clone(), observed_drop.clone(), observed_enter.clone());
        async move {
            let call = seen.fetch_add(1, Ordering::AcqRel);
            if call == 1 {
                let _inflight = InFlight(dropped);
                entered.notify_one();
                std::future::pending::<()>().await;
            }
            Ok(token(if call == 0 { 30_250 } else { 120_000 }))
        }
    });
    provider.provide_token().await.unwrap();
    let mut task = AbortOnDrop(provider.start_refresh_task());
    tokio::time::timeout(Duration::from_secs(3), entered.notified())
        .await
        .unwrap();
    task.0.abort();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut task.0)
            .await
            .unwrap()
            .unwrap_err()
            .is_cancelled()
    );
    assert!(dropped.load(Ordering::Acquire));
    // The cancelled HTTP-equivalent future must not retain the coalescing lock.
    tokio::time::timeout(Duration::from_secs(1), provider.provide_token())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(calls.load(Ordering::Acquire), 3);
}

#[tokio::test]
async fn cancelled_sleep_does_not_retain_a_later_timer_wakeup() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let provider = OAuthBearerTokenProviderHandle::new(move || {
        let seen = seen.clone();
        async move {
            seen.fetch_add(1, Ordering::AcqRel);
            Ok(token(30_400))
        }
    });
    provider.provide_token().await.unwrap();
    let mut task = AbortOnDrop(provider.start_refresh_task());
    tokio::time::sleep(Duration::from_millis(20)).await;
    task.0.abort();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut task.0)
            .await
            .unwrap()
            .unwrap_err()
            .is_cancelled()
    );
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(calls.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn failed_refresh_never_returns_the_stale_cached_credential() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let provider = OAuthBearerTokenProviderHandle::new(move || {
        let seen = seen.clone();
        async move {
            if seen.fetch_add(1, Ordering::AcqRel) == 0 {
                Ok(token(30_100))
            } else {
                Err(krafka::error::KrafkaError::auth(
                    "synthetic refresh refusal",
                ))
            }
        }
    });
    provider.provide_token().await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(provider.provide_token().await.is_err());
    assert_eq!(calls.load(Ordering::Acquire), 2);
}

#[tokio::test]
async fn pool_shutdown_cancels_its_timer_and_releases_provider_ownership() {
    let calls = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let owned = Arc::new(InFlight(dropped.clone()));
    let seen = calls.clone();
    let auth = AuthConfig::sasl_oauthbearer_provider(move || {
        let (seen, owned) = (seen.clone(), owned.clone());
        async move {
            let _keep = owned;
            seen.fetch_add(1, Ordering::AcqRel);
            Ok(token(30_400))
        }
    });
    let provider = auth.oauthbearer_provider().unwrap().clone();
    let pool = Arc::new(
        ConnectionPool::new(ConnectionConfig::builder().auth(auth).build().unwrap())
            .with_max_idle(None),
    );
    pool.start_idle_evictor();
    tokio::time::sleep(Duration::from_millis(20)).await;
    provider.provide_token().await.unwrap();
    pool.close_all().await;
    drop(provider);
    drop(pool);
    tokio::time::timeout(Duration::from_secs(1), async {
        while !dropped.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(calls.load(Ordering::Acquire), 1);
}
