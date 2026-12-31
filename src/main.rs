mod cache;
mod command;
mod config;
mod dispatcher;
mod env;
mod handler;
mod interaction;
mod log;
mod store;
mod ws;

use serenity::client::ClientBuilder;
use serenity::framework::standard::StandardFramework;
use serenity::futures::lock::Mutex;
use serenity::http::HttpBuilder;
use serenity::prelude::GatewayIntents;
use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use env::Env;
use log::Log;

use crate::cache::Cache;
use crate::handler::Handler;
use crate::store::Store;
use crate::ws::WS;

/// A startup failure. Returned from main, it is printed once, as its message.
struct StartupError(String);

impl fmt::Debug for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Error for StartupError {}

/// Closes the store when main returns or unwinds, so pending writes are saved.
struct StoreGuard(Arc<Store>);

impl Drop for StoreGuard {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(unix)]
struct Signals {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
    hangup: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Signals {
    /// Installs the handlers, so a signal during startup is handled too.
    fn install() -> std::io::Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            hangup: signal(SignalKind::hangup())?,
        })
    }

    async fn next(&mut self) -> &'static str {
        tokio::select! {
            _ = self.interrupt.recv() => "SIGINT",
            _ = self.terminate.recv() => "SIGTERM",
            _ = self.hangup.recv() => "SIGHUP",
        }
    }
}

#[cfg(not(unix))]
struct Signals;

#[cfg(not(unix))]
impl Signals {
    fn install() -> std::io::Result<Self> {
        Ok(Self)
    }

    async fn next(&mut self) -> &'static str {
        let _ = tokio::signal::ctrl_c().await;
        "Ctrl+C"
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let env = match Env::new() {
        Ok(env) => env,
        Err(e) => {
            eprintln!("Environment parse error: {}", e);
            return Err(e);
        }
    };
    let mut signals = Signals::install()
        .map_err(|err| StartupError(format!("Failed to install signal handlers: {}", err)))?;
    let log = Arc::new(Log::new(&env));

    // Before anything contacts Discord: the stored state is what the bot starts from.
    let store = Store::open(env.db_path.clone(), log.clone()).map_err(|err| {
        StartupError(format!(
            "Database unavailable: {}: {}",
            env.db_path.display(),
            err
        ))
    })?;
    let _store_guard = StoreGuard(store.clone());
    let cache = Arc::new(Mutex::new(Cache::restore(store.clone())));

    dispatcher::start_heads();
    let ws = WS::new(
        env.ws_url.clone(),
        env.ws_host.clone(),
        env.api_auth_key.clone(),
    );
    let framework = StandardFramework::new();

    let mut intents = GatewayIntents::all();
    intents.remove(GatewayIntents::GUILD_MEMBERS);
    intents.remove(GatewayIntents::GUILD_PRESENCES);
    intents.remove(GatewayIntents::MESSAGE_CONTENT);

    let mut http = HttpBuilder::new(&env.bot_token);
    if let Some(url) = &env.discord_api_url {
        // Serenity applies the proxy only with its own rate limiter disabled.
        http = http.proxy(url.as_str())?.ratelimiter_disabled(true);
    }
    let run_cache = cache.clone();
    let run_log = log.clone();
    let run = async move {
        let mut client = ClientBuilder::new_with_http(http.build(), intents)
            .event_handler(Handler {
                log: run_log,
                cache: run_cache,
                ws: Arc::new(ws),
                ws_task: Mutex::new(None),
            })
            .framework(framework)
            .await?;
        client.start().await?;
        Ok::<(), Box<dyn Error>>(())
    };

    tokio::select! {
        result = run => result?,
        signal = signals.next() => {
            log.info(&format!("Received {}, saving the cache before exit.", signal));
            // Holding the cache lock keeps any update from being half-way when the store closes.
            let _cache_lock = tokio::time::timeout(Duration::from_secs(5), cache.lock())
                .await
                .ok();
            tokio::task::block_in_place(|| store.close());
            std::process::exit(0);
        }
    }
    Ok(())
}
