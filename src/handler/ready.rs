use std::{future::Future, sync::Arc, time::Duration};

use serenity::{client::Context, futures::lock::Mutex, model::prelude::Ready};
use tokio::{task::JoinHandle, time::sleep};

use crate::{
    cache::CacheManager,
    dispatcher::Dispatcher,
    eprintln,
    ws::{consts::WS_TIMEOUT_FOR_RETRY, WSManager},
};

use super::ArcMutex;

pub async fn ws_event_loop(
    ctx: Arc<Context>,
    cache_manager: ArcMutex<CacheManager>,
    ws_manager: ArcMutex<WSManager>,
) {
    loop {
        loop {
            let mut locked_ws_mgr = ws_manager.lock().await;
            let response = match locked_ws_mgr.get_next().await {
                Some(response) => response,
                None => break,
            };
            let dispatcher = Dispatcher {
                ctx: ctx.clone(),
                response,
                cache_manager: cache_manager.clone(),
            };
            match dispatcher.dispatch().await {
                Ok(_) => (),
                Err(err) => {
                    eprintln!("Dispatch error: {}", err);
                    continue;
                }
            };
        }
        let mut locked_ws_mgr = ws_manager.lock().await;
        *locked_ws_mgr = match WSManager::new().await {
            Ok(mgr) => mgr,
            Err(err) => {
                eprintln!("WSManager init error: {}", err);
                println!("Trying again in {} seconds...", WS_TIMEOUT_FOR_RETRY);
                sleep(Duration::from_secs(WS_TIMEOUT_FOR_RETRY)).await;
                continue;
            }
        }
    }
}

pub async fn handle_ready(
    ctx: Context,
    ready: Ready,
    cache_manager: ArcMutex<CacheManager>,
    ws_manager: ArcMutex<WSManager>,
    ws_task: &Mutex<Option<JoinHandle<()>>>,
) {
    println!("{} is connected!", ready.user.name);
    let listener = ws_event_loop(Arc::new(ctx), cache_manager, ws_manager);
    match ensure_listener(ws_task, listener).await {
        ListenerStatus::Started => println!("Started PaceMan WebSocket listener."),
        ListenerStatus::AlreadyRunning => {
            println!("PaceMan WebSocket listener already running. Skipping startup.");
        }
        ListenerStatus::Restarted => {
            eprintln!("PaceMan WebSocket listener exited unexpectedly. Started replacement.");
        }
    }
}

#[derive(Debug, PartialEq)]
enum ListenerStatus {
    Started,
    AlreadyRunning,
    Restarted,
}

async fn ensure_listener(
    task: &Mutex<Option<JoinHandle<()>>>,
    listener: impl Future<Output = ()> + Send + 'static,
) -> ListenerStatus {
    // READY can repeat after Discord re-identifies. Keep the check and spawn atomic.
    let mut task = task.lock().await;
    let status = match task.as_ref() {
        Some(handle) if !handle.is_finished() => return ListenerStatus::AlreadyRunning,
        Some(_) => ListenerStatus::Restarted,
        None => ListenerStatus::Started,
    };
    *task = Some(tokio::spawn(listener));
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;

    #[tokio::test]
    async fn repeated_ready_keeps_the_waiting_listener() {
        let task = Mutex::new(None);
        assert_eq!(
            ensure_listener(&task, pending()).await,
            ListenerStatus::Started
        );

        for _ in 0..100 {
            assert_eq!(
                ensure_listener(&task, pending()).await,
                ListenerStatus::AlreadyRunning
            );
        }
        assert!(!task.lock().await.as_ref().unwrap().is_finished());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_ready_starts_only_one_listener() {
        let task = Arc::new(Mutex::new(None));
        let barrier = Arc::new(tokio::sync::Barrier::new(16));
        let mut calls = tokio::task::JoinSet::new();
        for _ in 0..16 {
            let task = task.clone();
            let barrier = barrier.clone();
            calls.spawn(async move {
                barrier.wait().await;
                ensure_listener(&task, pending()).await
            });
        }
        let mut starts = 0;
        while let Some(result) = calls.join_next().await {
            match result.unwrap() {
                ListenerStatus::Started => starts += 1,
                ListenerStatus::AlreadyRunning => (),
                ListenerStatus::Restarted => panic!("listener should still be waiting"),
            }
        }
        assert_eq!(starts, 1);
    }

    #[tokio::test]
    async fn next_ready_replaces_a_finished_or_panicked_listener() {
        for should_panic in [false, true] {
            let handle = tokio::spawn(async move {
                assert!(!should_panic, "simulated listener failure");
            });
            while !handle.is_finished() {
                tokio::task::yield_now().await;
            }
            let task = Mutex::new(Some(handle));
            assert_eq!(
                ensure_listener(&task, pending()).await,
                ListenerStatus::Restarted
            );
            assert_eq!(
                ensure_listener(&task, pending()).await,
                ListenerStatus::AlreadyRunning
            );
        }
    }
}
