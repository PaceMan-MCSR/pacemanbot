use std::error::Error;

use serenity::{async_trait, builder::CreateApplicationCommand};

use crate::command::{Command, CommandContext};

pub struct ValidateConfig;

#[async_trait]
impl Command for ValidateConfig {
    fn name(&self) -> &str {
        "validate_config"
    }

    fn description(&self) -> &str {
        "Reload the server configuration and show the active runner mode and whitelist count."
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

        let reply_content = match context
            .handler
            .refresh_config(ctx, context.guild_id, None)
            .await
        {
            Ok(summary) => format!("Configuration refreshed. {}", summary),
            Err(err) => format!("Configuration refresh failed. {}", err),
        };

        command
            .edit_original_interaction_response(&ctx.http, |m| m.content(reply_content))
            .await?;
        Ok(())
    }
}

pub const VALIDATE_CONFIG: ValidateConfig = ValidateConfig {};
