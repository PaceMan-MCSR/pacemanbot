//! The e2e harness. A test starts a [`World`]: mock Discord guilds
//! ([`discord::GuildSpec`]), a mock PaceMan ([`MockPaceman`]) and the real bot
//! ([`Bot`]). Use [`World::start`] for one loaded guild, or [`World::build`]
//! for more guilds, environment overrides, mock setup before the bot starts
//! and a weaker [`Ready`] point (for configs that fail or bots that exit).
//!
//! Then act through the mocks: [`MockDiscord`] runs commands, clicks
//! components, posts messages, changes roles, channels and guilds, injects
//! [`discord::Fault`]s and can turn contract violations into 400s;
//! [`MockPaceman`] sends paces, refuses the feed and breaks UserService or
//! live-runs endpoints. Wait on conditions with [`eventually`],
//! [`World::wait_for_log`] and [`World::wait_for_message`], never with sleeps.

pub mod bot;
pub mod db;
pub mod discord;
pub mod paceman;

use std::{future::Future, process::ExitStatus, time::Duration};

use serde_json::Value;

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

/// The tracker includes estimatedCounts alongside crafted items for 1.15.2.
/// Keep the raw fixtures unchanged so malformed-feed tests can still use them.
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

/// Options for a slash command's subcommand, as Discord sends them
/// (`/whitelist add_or_update ign:...`): one option of type 1 holding the
/// subcommand's own options. `options` are built with [`string_option`] and
/// [`int_option`].
pub fn subcommand(name: &str, options: Vec<Value>) -> Value {
    serde_json::json!([{"name": name, "type": 1, "options": options}])
}

/// A string option (type 3) for [`subcommand`] or a plain command.
pub fn string_option(name: &str, value: &str) -> Value {
    serde_json::json!({"name": name, "type": 3, "value": value})
}

/// An integer option (type 4) for [`subcommand`] or a plain command.
pub fn int_option(name: &str, value: u64) -> Value {
    serde_json::json!({"name": name, "type": 4, "value": value})
}

/// The split options of `/whitelist add_or_update` and `/whitelist_uuid`
/// for one runner, in their usual order.
pub fn split_options(times: &[(&str, u64)]) -> Vec<Value> {
    times.iter().map(|(name, v)| int_option(name, *v)).collect()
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

/// How far [`WorldBuilder::start`] waits; each step includes the ones before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ready {
    /// The bot process was started.
    Spawned,
    /// It registered its slash commands in every guild.
    Registered,
    /// It joined the PaceMan feed.
    Connected,
    /// It loaded the config of every guild (the default).
    Loaded,
}

type Setup = Box<dyn FnOnce(&MockDiscord, &MockPaceman)>;

/// Options for a [`World`] that [`World::start`] does not cover.
pub struct WorldBuilder {
    guilds: Vec<discord::GuildSpec>,
    env: Vec<(String, Option<String>)>,
    setup: Vec<Setup>,
    until: Ready,
}

impl WorldBuilder {
    /// Another guild; the nth has id [`discord::GUILD_ID`] + n.
    pub fn guild(mut self, spec: discord::GuildSpec) -> Self {
        self.guilds.push(spec);
        self
    }

    /// Sets (`Some`) or removes (`None`) one of the bot's environment variables.
    pub fn env(mut self, key: &str, value: Option<&str>) -> Self {
        self.env.push((key.into(), value.map(str::to_owned)));
        self
    }

    /// Prepares the mocks before the bot starts, e.g. a [`discord::Fault`].
    pub fn setup(mut self, f: impl FnOnce(&MockDiscord, &MockPaceman) + 'static) -> Self {
        self.setup.push(Box::new(f));
        self
    }

    /// Waits only until this point, e.g. [`Ready::Connected`] for a guild
    /// whose config fails to load.
    pub fn until(mut self, until: Ready) -> Self {
        self.until = until;
        self
    }

    pub async fn start(self) -> World {
        let discord = MockDiscord::start(self.guilds).await;
        let paceman = MockPaceman::start().await;
        for f in self.setup {
            f(&discord, &paceman);
        }
        let bot = Bot::spawn(&discord, &paceman, &self.env);
        let world = World {
            discord,
            paceman,
            bot,
            until: self.until,
        };
        world.wait_ready(0, 0).await;
        world
    }
}

/// One bot process connected to fresh mocks, with its guilds loaded.
pub struct World {
    pub discord: MockDiscord,
    pub paceman: MockPaceman,
    pub bot: Bot,
    until: Ready,
}

impl World {
    /// One guild, waiting until its config is loaded.
    pub async fn start(guild: discord::GuildSpec) -> Self {
        Self::build(guild).start().await
    }

    pub fn build(guild: discord::GuildSpec) -> WorldBuilder {
        WorldBuilder {
            guilds: vec![guild],
            env: vec![],
            setup: vec![],
            until: Ready::Loaded,
        }
    }

    /// Waits for the start-up steps after `feed_attempts` feed connections
    /// and `loads` config loads had happened.
    async fn wait_ready(&self, feed_attempts: usize, loads: usize) {
        self.wait_until(self.until, feed_attempts, loads).await
    }

    /// [`World::wait_ready`] up to `until` instead of the world's own point.
    async fn wait_until(&self, until: Ready, feed_attempts: usize, loads: usize) {
        let log = || self.report();
        if until >= Ready::Registered {
            self.discord.wait_for_commands(&log).await;
        }
        if until >= Ready::Connected {
            eventually(
                "the bot to join the PaceMan feed",
                Duration::from_secs(30),
                &log,
                || {
                    let joined = self.paceman.requests_to("/ws").len() > feed_attempts
                        && self.paceman.client_count() > 0;
                    async move { joined.then_some(()) }
                },
            )
            .await;
        }
        if until >= Ready::Loaded {
            let guilds = self.discord.joined_guilds();
            self.wait_for_log(CONFIG_LOADED, loads + guilds).await;
        }
    }

    /// Kills the bot and starts it again with the same environment and head
    /// cache directory, waiting as far as the world first did. Changes the bot
    /// has not written to the database yet are lost; see [`World::stop_and_save`].
    pub async fn restart_bot(&mut self) {
        let until = self.until;
        self.restart_bot_until(until).await
    }

    /// [`World::restart_bot`], waiting only up to `until`, e.g.
    /// [`Ready::Connected`] when the restarted config is meant to fail.
    pub async fn restart_bot_until(&mut self, until: Ready) {
        let attempts = self.paceman.requests_to("/ws").len();
        let loads = self.log_count(CONFIG_LOADED);
        self.discord.forget_commands();
        self.bot.kill();
        let log = || self.report();
        eventually(
            "the old bot to leave the feed",
            Duration::from_secs(10),
            &log,
            || {
                let gone = self.paceman.client_count() == 0;
                async move { gone.then_some(()) }
            },
        )
        .await;
        self.bot.relaunch();
        self.wait_until(until, attempts, loads).await;
    }

    /// Sends `signal` (e.g. `"TERM"`) to the bot and waits for it to exit on
    /// its own. Returns its status; the exit code of a graceful stop is 0.
    pub async fn stop_bot(&mut self, signal: &str) -> ExitStatus {
        self.discord.forget_commands();
        self.bot.signal(signal);
        self.bot.wait_exit(Duration::from_secs(30)).await
    }

    /// Stops the bot with SIGTERM. Changes reach the database after the reply or
    /// log line that reports them; once this returns, all of them are in it.
    pub async fn stop_and_save(&mut self) {
        let status = self.stop_bot("TERM").await;
        assert_eq!(status.code(), Some(0), "{status:?}\n{}", self.report());
    }

    /// Starts a stopped bot again with the same environment, waiting up to `until`.
    pub async fn start_bot_until(&mut self, until: Ready) {
        let attempts = self.paceman.requests_to("/ws").len();
        let loads = self.log_count(CONFIG_LOADED);
        self.discord.forget_commands();
        self.bot.relaunch();
        self.wait_until(until, attempts, loads).await;
    }

    /// [`World::start_bot_until`] with the world's own stop point.
    pub async fn start_bot(&mut self) {
        let until = self.until;
        self.start_bot_until(until).await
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
            let messages = match self.discord.channel_id(discord::PACE_CHANNEL) {
                Some(_) => self.discord.messages(discord::PACE_CHANNEL),
                None => vec![],
            };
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
