use std::{future::Future, sync::Arc};
use tokio::task::JoinHandle;

use serenity::{
    client::Context,
    futures::lock::Mutex,
    model::{
        guild::Role,
        id::{ChannelId, GuildId},
        prelude::{Activity, GuildChannel, Interaction, Ready},
        user::OnlineStatus,
    },
};

use crate::{
    cache::Cache,
    command::get_default_commands,
    config::{
        Config, PACEMANBOT_CHANNEL, PACEMANBOT_RUNNER_LEADERBOARD_CHANNEL,
        PACEMANBOT_RUNNER_NAMES_CHANNEL, ROLE_PREFIX, ROLE_PREFIX_115, ROLE_PREFIX_17,
        ROLE_PREFIX_AA,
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
            match handle_application_command_interaction(self, ctx, command).await {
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
        self.reload(ctx, guild_id, None).await;
    }

    pub async fn handle_channel_events(
        &self,
        ctx: &Context,
        channel: &GuildChannel,
        removed: bool,
    ) {
        let guild_id = channel.guild_id;
        match channel.name.as_str() {
            PACEMANBOT_RUNNER_NAMES_CHANNEL
            | PACEMANBOT_CHANNEL
            | PACEMANBOT_RUNNER_LEADERBOARD_CHANNEL => {
                let whitelist = channel.name == PACEMANBOT_RUNNER_NAMES_CHANNEL;
                if whitelist && !removed {
                    self.observe_whitelist(guild_id, channel.id).await;
                }
                self.reload(ctx, guild_id, (whitelist && removed).then_some(channel.id))
                    .await;
            }
            _ => (),
        }
    }

    pub async fn handle_message_events(
        &self,
        ctx: &Context,
        channel_id: ChannelId,
        guild_id: GuildId,
    ) {
        // A channel discovered via REST may still be missing from the gateway cache.
        match channel_id.name(&ctx.cache).await {
            Some(name) if name != PACEMANBOT_RUNNER_NAMES_CHANNEL => return,
            None => {
                let cache = self.cache.lock().await;
                if cache
                    .entries
                    .get(&guild_id)
                    .and_then(|e| e.runners.channel())
                    != Some(channel_id)
                {
                    return;
                }
            }
            _ => (),
        }
        self.reload(ctx, guild_id, None).await;
    }

    pub async fn handle_guild_delete(&self, guild_id: GuildId) {
        let mut locked_cache = self.cache.lock().await;
        locked_cache.refresh_locks.remove(&guild_id);
        match locked_cache.entries.remove(&guild_id) {
            Some(_) => self
                .log
                .info(format!("Removed guild from cache: {}", guild_id).as_str()),
            None => self
                .log
                .info(format!("Failed to remove guild from cache: {}", guild_id).as_str()),
        };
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
        self.reload(ctx, guild_id, None).await;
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

    async fn observe_whitelist(&self, guild_id: GuildId, channel: ChannelId) {
        let mut cache = self.cache.lock().await;
        if cache
            .entries
            .get(&guild_id)
            .is_some_and(|e| e.runners.channel().is_none())
        {
            self.log.info(&format!(
                "Guild {} switched from Public to Whitelist on detecting channel {}.",
                guild_id, channel
            ));
        }
        cache.observe_whitelist(guild_id, channel);
    }

    pub(super) async fn reload(
        &self,
        ctx: &Context,
        guild_id: GuildId,
        removed: Option<ChannelId>,
    ) {
        if let Err(err) = self.refresh_config(ctx, guild_id, removed).await {
            self.log.error(&format!(
                "Failed to refresh config for guild {}: {}",
                guild_id, err
            ));
        }
    }

    pub async fn refresh_config(
        &self,
        ctx: &Context,
        guild_id: GuildId,
        removed: Option<ChannelId>,
    ) -> Result<String, String> {
        // Serialize refreshes for this server without blocking other servers during HTTP calls.
        let lock = self
            .cache
            .lock()
            .await
            .refresh_locks
            .entry(guild_id)
            .or_default()
            .clone();
        let _guard = lock.lock().await;
        let channels = Config::channels(ctx, guild_id)
            .await
            .map_err(|err| err.to_string())?;
        if let Some(channel) = channels
            .iter()
            .find(|c| c.name == PACEMANBOT_RUNNER_NAMES_CHANNEL)
        {
            self.observe_whitelist(guild_id, channel.id).await;
        }
        let entry = Config::parse_config_for_guild(ctx, guild_id, &channels)
            .await
            .map_err(|err| err.to_string())?;
        let mut cache = self.cache.lock().await;
        if !cache
            .refresh_locks
            .get(&guild_id)
            .is_some_and(|current| Arc::ptr_eq(current, &lock))
        {
            return Err("Server left during configuration refresh.".into());
        }
        let previous = cache
            .entries
            .get(&guild_id)
            .map_or("Unconfigured", |e| e.runners.mode());
        let mode = entry.runners.mode();
        let summary = cache.install(guild_id, entry, removed)?;
        self.log.info(&format!(
            "Refreshed guild {} ({} -> {}). {}",
            guild_id, previous, mode, summary
        ));
        Ok(summary)
    }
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
