use std::{collections::HashSet, future::Future, sync::Arc};
use tokio::task::JoinHandle;

use serenity::{
    client::Context,
    futures::lock::Mutex,
    model::{
        guild::{Role, UnavailableGuild},
        id::{ChannelId, GuildId},
        prelude::{Activity, ChannelType, GuildChannel, Interaction, Ready},
        user::OnlineStatus,
    },
};

use crate::{
    cache::{Cache, GuildCacheEntry},
    command::get_default_commands,
    config::{
        ensure_entry, find_legacy_channels, Config, ParsedRoles, LEGACY_PACE_CHANNEL, ROLE_PREFIX,
        ROLE_PREFIX_115, ROLE_PREFIX_17, ROLE_PREFIX_AA,
    },
    interaction::{handle_application_command_interaction, handle_message_component_interaction},
    log::Log,
    ws::WS,
};

pub struct Handler {
    pub log: Arc<Log>,
    pub cache: Arc<Mutex<Cache>>,
    pub ws: Arc<WS>,
    pub ws_task: Mutex<Option<JoinHandle<()>>>,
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

impl Handler {
    pub async fn handle_interaction_create(&self, ctx: &Context, interaction: Interaction) {
        let mut interaction_error: Option<String> = None;
        if let Some(command) = interaction.as_application_command() {
            match command.defer_ephemeral(&ctx.http).await {
                Ok(_) => (),
                Err(err) => {
                    self.log.error(
                        format!(
                            "Failed to defer_ephemeral on application command interaction: {}",
                            err
                        )
                        .as_str(),
                    );
                }
            };
            match handle_application_command_interaction(ctx, command, &self.cache).await {
                Ok(_) => (),
                Err(err) => {
                    let content =
                        format!("Failed to handle application command interaction: {}", err);
                    interaction_error = Some(content.to_string());
                }
            };
            if let Some(application_command_error) = interaction_error.as_ref() {
                match command
                    .edit_original_interaction_response(&ctx.http, |m| {
                        m.content(application_command_error.to_string())
                    })
                    .await
                {
                    Ok(_) => (),
                    Err(err) => {
                        self.log
                            .error(format!("Failed to edit application command: {}", err).as_str());
                    }
                };
                return self.log.error(application_command_error.as_str());
            }
        }
        if let Some(message_component) = interaction.as_message_component() {
            match message_component.defer_ephemeral(&ctx).await {
                Ok(_) => (),
                Err(err) => {
                    return self.log.error(
                        format!(
                            "Failed to defer_ephemeral on message_component failed: {}",
                            err
                        )
                        .as_str(),
                    );
                }
            };
            match handle_message_component_interaction(ctx, message_component).await {
                Ok(_) => (),
                Err(err) => {
                    let content =
                        format!("Failed to handle message component interaction: {}", err);
                    interaction_error = Some(content.to_string());
                }
            };
            if let Some(message_component_error) = interaction_error.as_ref() {
                match message_component
                    .edit_original_interaction_response(&ctx.http, |m| {
                        m.content(message_component_error.to_string())
                    })
                    .await
                {
                    Ok(_) => (),
                    Err(err) => {
                        self.log
                            .error(format!("Failed to edit message component: {}", err).as_str());
                    }
                };
                return self.log.error(message_component_error.as_str());
            }
        }
    }

    pub async fn handle_guild_role_events(&self, ctx: &Context, new: Role, guild_id: GuildId) {
        if !new.name.starts_with(ROLE_PREFIX)
            || new.name.starts_with(ROLE_PREFIX_115)
            || new.name.starts_with(ROLE_PREFIX_17)
            || new.name.starts_with(ROLE_PREFIX_AA)
        {
            return self.log.info(
                format!(
                    "Skipping role create event because it is not something that concerns the bot."
                )
                .as_str(),
            );
        }
        self.update_cache(ctx, guild_id).await;
    }

    /// Uses a new #pacemanbot for paces when the guild has no pace channel, as the setup
    /// did before /pace_channel existed. A channel that was already chosen stays.
    pub async fn handle_channel_create(&self, ctx: &Context, channel: &GuildChannel) {
        if channel.name != LEGACY_PACE_CHANNEL
            || !matches!(channel.kind, ChannelType::Text | ChannelType::News)
        {
            return;
        }
        let guild_id = channel.guild_id;
        if let Err(err) = ensure_entry(ctx, &self.cache, guild_id).await {
            return self
                .log
                .error(format!("Failed to parse config for guild: {}", err).as_str());
        }
        let has_runner_list =
            find_legacy_channels(ctx, guild_id).is_some_and(|found| found.runner_names.is_some());
        let mut locked_cache = self.cache.lock().await;
        let unset = locked_cache
            .entries
            .get(&guild_id)
            .is_some_and(|entry| entry.pace_channel.is_none());
        if !unset {
            return;
        }
        locked_cache.modify(guild_id, |entry| {
            entry.pace_channel = Some(channel.id);
            // The old runner list channel means a private setup. Without this, the paces of
            // every live runner would start here before the admin adds the first runner.
            if has_runner_list && !entry.whitelist_migrated {
                entry.private = true;
            }
        });
        self.log.info(
            format!(
                "Set the pace channel in guild id: {} because #{} was created.",
                guild_id, channel.name
            )
            .as_str(),
        );
    }

    pub async fn handle_channel_delete(&self, channel: &GuildChannel) {
        let guild_id = channel.guild_id;
        let mut locked_cache = self.cache.lock().await;
        let configured = match locked_cache.entries.get(&guild_id) {
            Some(entry) => is_configured_channel(entry, channel.id),
            None => false,
        };
        if !configured {
            return;
        }
        let mut cleared = Vec::new();
        locked_cache.modify(guild_id, |entry| cleared = clear_channel(entry, channel.id));
        self.log.info(
            format!(
                "Cleared {} in guild id: {} because channel #{} was deleted.",
                cleared.join(" and "),
                guild_id,
                channel.name
            )
            .as_str(),
        );
    }

    pub async fn handle_guild_delete(&self, guild: UnavailableGuild) {
        if guild.unavailable {
            return self
                .log
                .info(format!("Guild {} is unavailable, keeping its config.", guild.id).as_str());
        }
        let mut locked_cache = self.cache.lock().await;
        match locked_cache.remove(guild.id) {
            Some(_) => self
                .log
                .info(format!("Removed guild from cache: {}", guild.id).as_str()),
            None => self
                .log
                .info(format!("Failed to remove guild from cache: {}", guild.id).as_str()),
        };
    }

    /// Clears the pace and leaderboard channels that were deleted while the bot was offline.
    async fn forget_missing_channels(&self, ctx: &Context, guild_id: GuildId) {
        let present: HashSet<ChannelId> = match ctx.cache.guild_channels(guild_id) {
            Some(channels) => channels.iter().map(|c| c.id).collect(),
            None => return,
        };
        let mut locked_cache = self.cache.lock().await;
        let missing: Vec<ChannelId> = match locked_cache.entries.get(&guild_id) {
            Some(entry) => [entry.pace_channel, entry.lb_channel]
                .into_iter()
                .flatten()
                .filter(|channel| !present.contains(channel))
                .collect(),
            None => return,
        };
        for channel in missing {
            let mut cleared = Vec::new();
            locked_cache.modify(guild_id, |entry| cleared = clear_channel(entry, channel));
            self.log.info(
                format!(
                    "Cleared {} in guild id: {} because channel id: {} no longer exists.",
                    cleared.join(" and "),
                    guild_id,
                    channel
                )
                .as_str(),
            );
        }
    }

    pub async fn handle_guild_create(&self, ctx: &Context, guild_id: GuildId) {
        match GuildId::set_application_commands(&guild_id, &ctx.http, |commands| {
            let default_commands = get_default_commands();
            for command in default_commands {
                commands.create_application_command(move |c| {
                    c.name(command.name()).description(command.description());
                    command.create_options(c)
                });
            }
            commands
        })
        .await
        {
            Ok(_) => (),
            Err(err) => self
                .log
                .error(format!("Error creating command: {}", err).as_str()),
        }
        ctx.set_presence(Some(Activity::watching("paceman.gg")), OnlineStatus::Online)
            .await;
        self.update_cache(ctx, guild_id).await;
        self.forget_missing_channels(ctx, guild_id).await;
    }

    pub async fn handle_ready(&self, ctx: Context, ready: Ready) {
        self.log
            .info(format!("{} is connected!", ready.user.name).as_str());
        let ws = self.ws.clone();
        let log = self.log.clone();
        let cache = self.cache.clone();
        match ensure_listener(&self.ws_task, async move {
            ws.start_event_loop(Arc::new(ctx), log, cache).await;
        })
        .await
        {
            ListenerStatus::Started => self.log.info("Started PaceMan WebSocket listener."),
            ListenerStatus::AlreadyRunning => self
                .log
                .info("PaceMan WebSocket listener already running. Skipping startup."),
            ListenerStatus::Restarted => self
                .log
                .warn("PaceMan WebSocket listener exited unexpectedly. Started replacement."),
        }
    }

    /// Makes sure the guild has an entry, then refreshes its name and roles. Roles
    /// that cannot be read are logged and left out.
    pub async fn update_cache(&self, ctx: &Context, guild_id: GuildId) {
        if let Err(err) = ensure_entry(ctx, &self.cache, guild_id).await {
            return self
                .log
                .error(format!("Failed to parse config for guild: {}", err).as_str());
        }
        // The roles are read under the lock, so concurrent updates apply in the order they
        // read them. Reading the serenity cache makes no Discord request.
        let mut locked_cache = self.cache.lock().await;
        let name = ctx.cache.guild_field(guild_id, |guild| guild.name.clone());
        // The error is turned into text now: a Box<dyn Error> must not live across an await.
        let roles = Config::parse_roles_for_guild(ctx, guild_id).map_err(|err| err.to_string());
        match (name, roles) {
            (Some(name), Ok(ParsedRoles { roles, problems })) => {
                let role_count = roles.len();
                if !problems.is_empty() {
                    self.log.error(role_problems_message(&problems).as_str());
                }
                locked_cache.modify(guild_id, |entry| {
                    entry.name = name.clone();
                    entry.roles = roles;
                });
                self.log.info(
                    format!(
                        "Loaded config for guild name: {} with {} pace roles.",
                        name, role_count
                    )
                    .as_str(),
                );
            }
            (_, Err(err)) => self
                .log
                .error(format!("Failed to parse config for guild: {}", err).as_str()),
            (None, Ok(_)) => self
                .log
                .error(format!("Failed to parse config for guild: {}", guild_id).as_str()),
        }
    }
}

/// One log message for all unreadable roles of a guild. The log webhook accepts at most 2000
/// characters, so only the first few are named.
fn role_problems_message(problems: &[String]) -> String {
    const NAMED: usize = 3;
    let named: Vec<&str> = problems.iter().take(NAMED).map(String::as_str).collect();
    let mut message = format!("Failed to parse config for guild: {}", named.join(" "));
    if problems.len() > NAMED {
        message.push_str(&format!(" {} more roles skipped.", problems.len() - NAMED));
    }
    message
}

fn is_configured_channel(entry: &GuildCacheEntry, channel: ChannelId) -> bool {
    entry.pace_channel == Some(channel) || entry.lb_channel == Some(channel)
}

/// Clears the pace or leaderboard setting that points at `channel`. The leaderboard's
/// message and its legacy flag go with it. Returns what was cleared.
fn clear_channel(entry: &mut GuildCacheEntry, channel: ChannelId) -> Vec<&'static str> {
    let mut cleared = Vec::new();
    if entry.pace_channel == Some(channel) {
        entry.pace_channel = None;
        cleared.push("the pace channel");
    }
    if entry.lb_channel == Some(channel) {
        entry.lb_channel = None;
        entry.lb_message = None;
        entry.lb_legacy = false;
        cleared.push("the leaderboard channel");
    }
    cleared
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
        let id = task.lock().await.as_ref().unwrap().id();
        for _ in 0..100 {
            assert_eq!(
                ensure_listener(&task, pending()).await,
                ListenerStatus::AlreadyRunning
            );
        }
        assert_eq!(task.lock().await.as_ref().unwrap().id(), id);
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
