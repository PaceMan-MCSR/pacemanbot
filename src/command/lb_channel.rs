use std::error::Error;

use serenity::{
    async_trait, builder::CreateApplicationCommand, model::prelude::command::CommandOptionType,
};

use crate::{
    command::{is_postable_channel, Command, CommandContext},
    config::ensure_entry_for_command,
};

pub struct LbChannel;

#[async_trait]
impl Command for LbChannel {
    fn name(&self) -> &str {
        "lb_channel_115"
    }

    fn description(&self) -> &str {
        "Choose the channel where this server's leaderboard is shown."
    }

    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand {
        command
            .create_option(|option| {
                option
                    .name("set")
                    .description("Show the leaderboard in the channel this command is run in.")
                    .kind(CommandOptionType::SubCommand)
            })
            .create_option(|option| {
                option
                    .name("unset")
                    .description("Stop showing the leaderboard in this server.")
                    .kind(CommandOptionType::SubCommand)
            })
    }

    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>> {
        let ctx = context.ctx;
        let interaction = context.interaction;
        let guild_id = context.guild_id;
        let subcommand = interaction
            .data
            .options
            .first()
            .map(|option| option.name.clone())
            .unwrap_or_default();
        let reply = match subcommand.as_str() {
            "set" => {
                let channel = interaction.channel_id;
                if !is_postable_channel(ctx, guild_id, channel) {
                    "Pick a text or news channel for the leaderboard. Threads cannot be used."
                        .to_string()
                } else {
                    ensure_entry_for_command(ctx, context.cache, guild_id).await?;
                    let mut locked_cache = context.cache.lock().await;
                    if !locked_cache.modify(guild_id, |entry| {
                        // The board keeps its message only while the channel stays the same.
                        if entry.lb_channel != Some(channel) {
                            entry.lb_message = None;
                            entry.lb_legacy = false;
                        }
                        entry.lb_channel = Some(channel);
                        entry.lb_migrated = true;
                    }) {
                        return Err(
                            format!("failed to get config for guild id: {}", guild_id).into()
                        );
                    }
                    format!("The leaderboard is shown in <#{}>.", channel)
                }
            }
            "unset" => {
                ensure_entry_for_command(ctx, context.cache, guild_id).await?;
                let mut locked_cache = context.cache.lock().await;
                if !locked_cache.modify(guild_id, |entry| {
                    entry.lb_channel = None;
                    entry.lb_message = None;
                    entry.lb_legacy = false;
                    entry.lb_migrated = true;
                }) {
                    return Err(format!("failed to get config for guild id: {}", guild_id).into());
                }
                "This server has no leaderboard channel now.".to_string()
            }
            other => {
                return Err(
                    format!("unrecognized subcommand for '/lb_channel_115': '{}'", other).into(),
                )
            }
        };
        interaction
            .edit_original_interaction_response(&ctx.http, |data| data.content(reply))
            .await?;
        Ok(())
    }
}

pub const LB_CHANNEL: LbChannel = LbChannel {};
