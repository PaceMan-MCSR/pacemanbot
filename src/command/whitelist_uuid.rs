use std::error::Error;

use serenity::{
    async_trait, builder::CreateApplicationCommand, model::prelude::command::CommandOptionType,
};

use super::whitelist::{action_of, apply_change, parse_runner_options, Change};

use crate::command::{Command, CommandContext};

pub struct WhitelistUUID;

#[async_trait]
impl Command for WhitelistUUID {
    fn name(&self) -> &str {
        "whitelist_uuid"
    }

    fn description(&self) -> &str {
        "Whitelist new players or edit old players' configurations in the server based on uuid."
    }

    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand {
        command
            .create_option(|option| {
                option
                    .name("action")
                    .description("Action to perform out of 'add_or_update' or 'remove'.")
                    .required(true)
                    .kind(CommandOptionType::String)
                    .add_string_choice("Add or Update", "add_or_update")
                    .add_string_choice("Remove", "remove")
            })
            .create_option(|option| {
                option
                    .name("uuid")
                    .description("UUID (with hyphens '-') of the runner that you want to add.")
                    .required(true)
                    .kind(CommandOptionType::String)
            })
            .create_option(|option| {
                option
                    .name("first_structure")
                    .description(
                        "The time for first structure that you want to setup for the runner.",
                    )
                    .kind(CommandOptionType::Integer)
            })
            .create_option(|option| {
                option
                    .name("second_structure")
                    .description(
                        "The time for second structure that you want to setup for the runner.",
                    )
                    .kind(CommandOptionType::Integer)
            })
            .create_option(|option| {
                option
                    .name("blind")
                    .description("The time for blind that you want to setup for the runner.")
                    .kind(CommandOptionType::Integer)
            })
            .create_option(|option| {
                option
                    .name("eye_spy")
                    .description("The time for eye spy that you want to setup for the runner.")
                    .kind(CommandOptionType::Integer)
            })
            .create_option(|option| {
                option
                    .name("end_enter")
                    .description("The time for end enter that you want to setup for the runner.")
                    .kind(CommandOptionType::Integer)
            })
            .create_option(|option| {
                option
                    .name("finish")
                    .description(
                        "The time for completion that you want to setup for the runner(optional).",
                    )
                    .kind(CommandOptionType::Integer)
            })
    }

    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>> {
        let options = &context.interaction.data.options;
        let action = action_of(options)?;
        let (key, splits) = parse_runner_options(options, "uuid", &action)?;
        let change = if action == "remove" {
            Change::Remove { key }
        } else {
            Change::Add { key, splits }
        };
        apply_change(context.ctx, context.cache, context.guild_id, change).await?;
        context
            .interaction
            .edit_original_interaction_response(&context.ctx.http, |data| {
                data.content("Updated config!")
            })
            .await?;
        Ok(())
    }
}

pub const WHITELIST_UUID: WhitelistUUID = WhitelistUUID {};
