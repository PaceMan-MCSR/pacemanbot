use std::error::Error;

use serenity::{async_trait, builder::CreateApplicationCommand};

use crate::{
    command::{Command, CommandContext},
    config::{ensure_entry_for_command, Config},
};

pub struct ValidateConfig;

#[async_trait]
impl Command for ValidateConfig {
    fn name(&self) -> &str {
        "validate_config_115"
    }

    fn description(&self) -> &str {
        "Check if the current server configuration is valid and if the bot will work properly or not."
    }

    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand {
        command
    }

    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>> {
        let ctx = context.ctx;
        let command = context.interaction;

        let reply_content = match validate(context).await {
            Ok(content) => content,
            Err(err) => format!("Error: {}", err),
        };

        command
            .edit_original_interaction_response(&ctx.http, |m| m.content(reply_content))
            .await?;
        Ok(())
    }
}

async fn validate(context: CommandContext<'_>) -> Result<String, Box<dyn Error>> {
    let ctx = context.ctx;
    let guild_id = context.guild_id;
    ensure_entry_for_command(ctx, context.cache, guild_id).await?;
    let pace_channel = {
        let locked_cache = context.cache.lock().await;
        match locked_cache
            .entries
            .get(&guild_id)
            .and_then(|entry| entry.pace_channel)
        {
            Some(channel) => channel,
            None => {
                return Err("no pace channel is set. Run /pace_channel_115 set in the channel that should get paces.".into())
            }
        }
    };
    Config::parse_roles_for_guild(ctx, guild_id)?.check()?;
    Ok(format!(
        "Config validation successful! Bot will send paces in <#{}>.",
        pace_channel
    ))
}

pub const VALIDATE_CONFIG: ValidateConfig = ValidateConfig {};
