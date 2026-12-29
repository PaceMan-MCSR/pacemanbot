pub mod bot;
pub mod discord;
pub mod paceman;

use std::{future::Future, time::Duration};

pub use bot::Bot;
pub use discord::MockDiscord;
pub use paceman::MockPaceman;

/// What the bot logs each time it (re)loads a guild's config.
pub const CONFIG_LOADED: &str = "Loaded config for guild name:";

/// A sample pace payload, as the bot receives it on the feed.
pub fn fixture(name: &str) -> serde_json::Value {
    let path = format!(
        "{}/tests/e2e/fixtures/ars/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// The same pace as the PaceMan tracker reports it. The 1.15.2 fixtures come
/// from tests/json inputs whose itemData has only `crafted`. For 1.15.2 the
/// tracker also always sends `estimatedCounts` (blaze rods, `{}` when there are
/// none) next to `crafted` (ender pearls): PaceMan-Tracker
/// ItemTracker.constructItemData with IMPORTANT_ITEM_COUNTS_115.
pub fn from_tracker(mut pace: serde_json::Value) -> serde_json::Value {
    if let Some(item_data) = pace.get_mut("itemData") {
        if item_data.get("estimatedCounts").is_none() {
            item_data["estimatedCounts"] = serde_json::json!({});
        }
    }
    pace
}

/// The same pace while the runner streams on Twitch as `account`.
pub fn live(mut pace: serde_json::Value, account: &str) -> serde_json::Value {
    pace["user"]["liveAccount"] = account.into();
    pace
}

/// Polls `check` until it returns `Some`; after `timeout` it fails the test
/// with the bot's log.
pub async fn eventually<T, F, Fut>(
    what: &str,
    timeout: Duration,
    bot_log: &dyn Fn() -> String,
    mut check: F,
) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(value) = check().await {
            return value;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "timed out after {timeout:?} waiting for {what}\n\nbot log:\n{}",
                bot_log()
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// One bot process connected to fresh mocks, with its guild loaded.
pub struct World {
    pub discord: MockDiscord,
    pub paceman: MockPaceman,
    pub bot: Bot,
}

impl World {
    pub async fn start(guild: discord::GuildSpec) -> Self {
        let discord = MockDiscord::start(guild).await;
        let paceman = MockPaceman::start().await;
        let bot = Bot::spawn(&discord, &paceman);
        let world = Self {
            discord,
            paceman,
            bot,
        };
        let log = || world.report();
        world.discord.wait_for_commands(&log).await;
        world.paceman.wait_for_client(&log).await;
        world.wait_for_log(CONFIG_LOADED, 1).await;
        world
    }

    /// The bot's log and the Discord requests it made, for failure messages.
    pub fn report(&self) -> String {
        let requests: Vec<String> = self
            .discord
            .requests()
            .iter()
            .map(|r| format!("{} {} -> {}", r.method, r.path, r.status))
            .collect();
        format!(
            "{}\nDiscord requests:\n{}\n\nContract violations:\n{}\n\nGateway frames:\n{}",
            self.bot.log(),
            requests.join("\n"),
            self.discord.violations().join("\n"),
            self.discord.gateway_log().join("\n")
        )
    }

    /// Waits until the bot has printed `needle` at least `count` times.
    pub async fn wait_for_log(&self, needle: &str, count: usize) {
        let log = || self.report();
        eventually(
            &format!("{count}x {needle:?} in the bot log"),
            Duration::from_secs(30),
            &log,
            || {
                let seen = self.bot.log().matches(needle).count() >= count;
                async move { seen.then_some(()) }
            },
        )
        .await
    }

    pub fn log_count(&self, needle: &str) -> usize {
        self.bot.log().matches(needle).count()
    }

    /// Waits for the `n`th message (1-based) in a channel.
    pub async fn wait_for_message(&self, channel: &str, n: usize) -> serde_json::Value {
        let log = || self.report();
        eventually(
            &format!("message #{n} in #{channel}"),
            Duration::from_secs(20),
            &log,
            || {
                let message = self.discord.messages(channel).get(n - 1).cloned();
                async move { message }
            },
        )
        .await
    }

    /// Fails the test if any request broke Discord's contract. With
    /// `E2E_ARTIFACTS_DIR` set, first saves every message the bot left in
    /// #other-versions and its uploaded files under `<dir>/<test name>/`.
    pub fn assert_discord_contract(&self) {
        if let Some(dir) = std::env::var_os("E2E_ARTIFACTS_DIR") {
            let test = std::thread::current()
                .name()
                .unwrap_or("test")
                .replace("::", "-");
            let dir = std::path::Path::new(&dir).join(test);
            std::fs::create_dir_all(&dir).unwrap();
            let messages = self.discord.messages(discord::PACE_CHANNEL);
            for (i, message) in messages.iter().enumerate() {
                let id = message["id"].as_str().unwrap();
                for upload in self.discord.uploads(id) {
                    std::fs::write(
                        dir.join(format!("{}-{}", i + 1, upload.filename)),
                        &upload.bytes,
                    )
                    .unwrap();
                }
            }
            let json = serde_json::to_string_pretty(&messages).unwrap();
            std::fs::write(dir.join("messages.json"), json).unwrap();
        }
        let violations = self.discord.violations();
        assert!(
            violations.is_empty(),
            "bot sent requests Discord would reject or render wrongly:\n{}\n\nbot log:\n{}",
            violations.join("\n"),
            self.report()
        );
    }
}
