use std::error::Error;

use serenity::{
    async_trait, builder::CreateApplicationCommand, model::prelude::command::CommandOptionType,
};

use crate::{
    cache::Split,
    command::{create_guild_role, remove_runner_pings, Command, CommandContext},
    config::{
        ensure_entry_for_command, Config, ROLE_PREFIX, ROLE_PREFIX_115, ROLE_PREFIX_17,
        ROLE_PREFIX_AA,
    },
};

pub struct SetupPings;

#[async_trait]
impl Command for SetupPings {
    fn name(&self) -> &str {
        "setup_pings"
    }

    fn description(&self) -> &str {
        "Setup pings for specific runners."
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
                    .name("ign")
                    .description("In-game name of the runner you want to setup pings for.")
                    .required(true)
                    .kind(CommandOptionType::String)
            })
            .create_option(|option| {
                option
                    .name("split")
                    .description("Split name for the runner that you want to change.")
                    .required(true)
                    .kind(CommandOptionType::String)
                    .add_string_choice("First Structure", Split::FirstStructure.to_str())
                    .add_string_choice("Second Structure", Split::SecondStructure.to_str())
                    .add_string_choice("Blind", Split::Blind.to_str())
                    .add_string_choice("Eye Spy", Split::EyeSpy.to_str())
                    .add_string_choice("End Enter", Split::EndEnter.to_str())
            })
            .create_option(|option| {
                option
                    .name("time")
                    .description("The time of the split that you want for the runner.")
                    .kind(CommandOptionType::Integer)
            })
    }

    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>> {
        let ctx = context.ctx;
        let guild_id = context.guild_id;
        let command = context.interaction;

        let mut action = String::new();
        let mut ign = String::new();
        let mut split = String::new();
        let mut time = 0;
        for option in command.data.options.iter() {
            match option.name.as_str() {
                "action" => {
                    action = match option.value.to_owned() {
                        Some(value) => match value.as_str() {
                            Some(str) => str.to_owned(),
                            None => {
                                return Err(
                                    "failed to setup pings: convert 'action' value to string."
                                        .into(),
                                )
                            }
                        },
                        None => {
                            return Err(
                                "failed to setup pings: get value for 'action' for command".into()
                            )
                        }
                    }
                }
                "ign" => {
                    ign = match option.value.to_owned() {
                        Some(value) => match value.as_str() {
                            Some(str) => str.to_owned(),
                            None => {
                                return Err(
                                    "failed to setup pings: convert 'ign' value to string.".into()
                                )
                            }
                        },
                        None => {
                            return Err(
                                "failed to setup pings: get value for 'ign' for command".into()
                            )
                        }
                    }
                }
                "split" => {
                    split = match option.value.to_owned() {
                        Some(value) => match value.as_str() {
                            Some(str) => str.to_owned(),
                            None => {
                                return Err(
                                    "failed to setup pings: convert 'split' value to string."
                                        .into(),
                                )
                            }
                        },
                        None => {
                            return Err(
                                "failed to setup pings: get value for 'split' for command.".into()
                            )
                        }
                    }
                }
                "time" => {
                    time = match option.value.to_owned() {
                        Some(value) => match value.as_u64() {
                            Some(int) => int as u8,
                            None => {
                                return Err(
                                    "failed to setup pings: convert 'time' value to u64".into()
                                )
                            }
                        },
                        None => {
                            return Err(
                                "failed to setup pings: get value for 'time' for command.".into()
                            )
                        }
                    }
                }
                _ => (),
            }
        }
        let split = match Split::from_str(split.as_str()) {
            Some(split) => split,
            None => {
                return Err(format!(
                    "failed to setup pings: construct Split from str: '{}'.",
                    split
                )
                .into())
            }
        };
        if let Err(err) = ensure_entry_for_command(ctx, context.cache, guild_id).await {
            return Err(format!("failed to setup pings: {}", err).into());
        }
        // The pace roles are checked here, so a bad role is reported as before.
        Config::parse_roles_for_guild(ctx, guild_id)?.check()?;
        let (is_private, has_runner) = {
            let locked_cache = context.cache.lock().await;
            match locked_cache.entries.get(&guild_id) {
                Some(entry) => (
                    entry.private,
                    entry.player_whitelist.contains_key(&ign.to_lowercase()),
                ),
                None => {
                    return Err(format!(
                        "failed to setup pings: no config for guild id: {}",
                        guild_id
                    )
                    .into())
                }
            }
        };
        if is_private && !has_runner {
            let response_content = format!(
                "failed to setup pings: Runner with name: '{}' not found in guild.",
                ign
            );
            return Err(response_content.into());
        }
        let mut sender = match command.member.to_owned() {
            Some(sender) => sender,
            None => return Err("failed to setup pings: get member for '/setup_pings'.".into()),
        };
        match action.as_str() {
            "add_or_update" => {
                if time == 0 {
                    return Err(
                        "failed to setup pings: Parameter 'time' is undefined for 'add_or_update'."
                            .into(),
                    );
                }
                remove_runner_pings(
                    ctx,
                    &guild_id,
                    &mut sender,
                    ROLE_PREFIX,
                    split.to_owned(),
                    ign.to_owned(),
                )
                .await?;
                let role_name = format!("{}{}{}:0+{}", ROLE_PREFIX, split.to_str(), time, ign);
                let roles = guild_id.roles(&ctx.http).await?;
                let guild_has_role = roles.iter().any(|(_, r)| r.name == role_name);
                if !guild_has_role {
                    create_guild_role(ctx, &guild_id, &role_name).await?;
                }
                let roles = guild_id.roles(&ctx.http).await?;
                sender
                    .add_role(
                        &ctx.http,
                        roles.iter().find(|(_, r)| r.name == role_name).unwrap().0,
                    )
                    .await?;
                command
                .edit_original_interaction_response(&ctx.http, |m| {
                    m.content(format!(
                        "Added/Updated pings for runner with ign: '{}' for split: '{}' with time: '{}m'",
                        ign,
                        split.alt_desc(),
                        time
                    ))
                })
                .await?;
            }
            "remove" => {
                let roles = guild_id.roles(&ctx.http).await?;
                let role = match roles.iter().find(|(_, r)| {
                    r.name.contains(split.to_str().as_str())
                        && r.name.starts_with(ROLE_PREFIX)
                        && !r.name.starts_with(ROLE_PREFIX_115)
                        && !r.name.starts_with(ROLE_PREFIX_17)
                        && !r.name.starts_with(ROLE_PREFIX_AA)
                        && r.name.contains(ign.as_str())
                }) {
                    Some(name) => name,
                    None => {
                        return Err(
                            "failed to setup pings: get role name for 'remove' action.".into()
                        );
                    }
                };
                let role_name = role.1.name.as_str();
                remove_runner_pings(
                    ctx,
                    &guild_id,
                    &mut sender,
                    ROLE_PREFIX,
                    split.to_owned(),
                    ign.to_owned(),
                )
                .await?;
                let roles = guild_id.roles(&ctx.http).await?;
                let guild_has_role = roles.iter().any(|(_, r)| r.name == role_name);
                if guild_has_role {
                    guild_id
                        .delete_role(
                            ctx,
                            roles.iter().find(|(_, r)| r.name == role_name).unwrap().0,
                        )
                        .await?;
                }
                command
                    .edit_original_interaction_response(&ctx.http, |m| {
                        m.content(format!(
                            "Removed pings for runner with ign: '{}' for split: '{}'",
                            ign,
                            split.alt_desc()
                        ))
                    })
                    .await?;
            }
            _ => (),
        }
        Ok(())
    }
}

pub const SETUP_PINGS: SetupPings = SetupPings {};
