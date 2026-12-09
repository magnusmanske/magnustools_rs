//! Bounded concurrency for upstream requests.

use std::future::Future;
use tokio::task::JoinSet;

/// Runs `task` on each item, with at most `limit` in flight, and returns the
/// results in completion order. A task that panics is logged and skipped.
pub async fn map<T, R, F, Fut>(items: impl IntoIterator<Item = T>, limit: usize, task: F) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(T) -> Fut,
    Fut: Future<Output = R> + Send + 'static,
{
    let limit = limit.max(1);
    let mut items = items.into_iter();
    let mut tasks = JoinSet::new();
    let mut results = Vec::new();
    loop {
        while tasks.len() < limit {
            let Some(item) = items.next() else { break };
            tasks.spawn(task(item));
        }
        match tasks.join_next().await {
            Some(Ok(result)) => results.push(result),
            Some(Err(error)) => tracing::warn!("concurrent task: {error}"),
            None => break,
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn keeps_at_most_the_limit_in_flight() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let results = map(0..20, 3, {
            let (active, peak) = (active.clone(), peak.clone());
            move |item| {
                let (active, peak) = (active.clone(), peak.clone());
                async move {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::task::yield_now().await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    item * 2
                }
            }
        })
        .await;
        assert_eq!(results.len(), 20);
        assert!(peak.load(Ordering::SeqCst) <= 3);
    }
}
