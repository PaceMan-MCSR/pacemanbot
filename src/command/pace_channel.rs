use std::error::Error;

use serenity::{
    async_trait, builder::CreateApplicationCommand, model::prelude::command::CommandOptionType,
};

use crate::{
    command::{is_postable_channel, Command, CommandContext},
    config::ensure_entry_for_command,
};

pub struct PaceChannel;

#[async_trait]
impl Command for PaceChannel {
    fn name(&self) -> &str {
        "pace_channel_115"
    }

    fn description(&self) -> &str {
        "Choose the channel where this server gets paces."
    }

    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand {
        command.create_option(|option| {
            option
                .name("set")
                .description("Send paces to the channel this command is run in.")
                .kind(CommandOptionType::SubCommand)
        })
    }

    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>> {
        let ctx = context.ctx;
        let interaction = context.interaction;
        let subcommand = interaction
            .data
            .options
            .first()
            .map(|option| option.name.as_str());
        if subcommand != Some("set") {
            return Err("unrecognized subcommand for '/pace_channel_115'.".into());
        }
        let channel = interaction.channel_id;
        let reply = if !is_postable_channel(ctx, context.guild_id, channel) {
            "Pick a text or news channel for paces. Threads cannot be used.".to_string()
        } else {
            ensure_entry_for_command(ctx, context.cache, context.guild_id).await?;
            let mut locked_cache = context.cache.lock().await;
            if !locked_cache.modify(context.guild_id, |entry| entry.pace_channel = Some(channel)) {
                return Err(
                    format!("failed to get config for guild id: {}", context.guild_id).into(),
                );
            }
            format!("Paces will be sent in <#{}>.", channel)
        };
        interaction
            .edit_original_interaction_response(&ctx.http, |data| data.content(reply))
            .await?;
        Ok(())
    }
}

pub const PACE_CHANNEL: PaceChannel = PaceChannel {};
