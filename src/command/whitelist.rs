use std::{error::Error, sync::Arc};

use serenity::{
    async_trait,
    builder::CreateApplicationCommand,
    client::Context,
    futures::lock::Mutex,
    model::{
        id::GuildId,
        prelude::{
            application_command::{ApplicationCommandInteraction, CommandDataOption},
            command::CommandOptionType,
        },
    },
};

use crate::{
    cache::{Cache, PlayerCacheEntry},
    command::{whitelist_lines, Command, CommandContext},
    config::ensure_entry_for_command,
};

pub struct Whitelist;

/// The split options, in the order they are checked. The label is the wording of the errors.
const SPLITS: [(&str, &str); 5] = [
    ("enter_nether", "enter nether"),
    ("enter_fortress", "enter fortress"),
    ("blind", "blind"),
    ("eye_spy", "eye spy"),
    ("end_enter", "end enter"),
];

/// Discord's limit for a message's content.
const MESSAGE_LIMIT: usize = 2000;

/// A change to the whitelist, made by the runner's name or uuid.
pub(super) enum Change {
    Add {
        key: String,
        splits: PlayerCacheEntry,
    },
    Remove {
        key: String,
    },
}

#[async_trait]
impl Command for Whitelist {
    fn name(&self) -> &str {
        "whitelist_115"
    }

    fn description(&self) -> &str {
        "Manage the runners whose paces are sent in this server."
    }

    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand {
        command
            .create_option(|option| {
                option
                    .name("add_or_update")
                    .description("Add a runner or change its splits. Turns the whitelist on.")
                    .kind(CommandOptionType::SubCommand)
                    .create_sub_option(|o| {
                        o.name("ign")
                            .description("In-game name of the runner.")
                            .required(true)
                            .kind(CommandOptionType::String)
                    });
                for (name, label) in SPLITS {
                    option.create_sub_option(|o| {
                        o.name(name)
                            .description(format!("The time for {} for the runner.", label))
                            .kind(CommandOptionType::Integer)
                    });
                }
                option.create_sub_option(|o| {
                    o.name("finish")
                        .description("The time for completion for the runner (optional).")
                        .kind(CommandOptionType::Integer)
                })
            })
            .create_option(|option| {
                option
                    .name("remove")
                    .description("Remove a runner from the whitelist.")
                    .kind(CommandOptionType::SubCommand)
                    .create_sub_option(|o| {
                        o.name("ign")
                            .description("In-game name of the runner.")
                            .required(true)
                            .kind(CommandOptionType::String)
                    })
            })
            .create_option(|option| {
                option
                    .name("list")
                    .description("Show whether the whitelist is on and its runners.")
                    .kind(CommandOptionType::SubCommand)
            })
            .create_option(|option| {
                option
                    .name("enable")
                    .description("Only whitelisted runners get pings in this server.")
                    .kind(CommandOptionType::SubCommand)
            })
            .create_option(|option| {
                option
                    .name("disable")
                    .description("Paces of every live runner are sent in this server.")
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
            .ok_or("failed to get the subcommand for '/whitelist_115'.")?;
        let messages = match subcommand.name.as_str() {
            "add_or_update" => {
                let (key, splits) =
                    parse_runner_options(&subcommand.options, "ign", "add_or_update")?;
                apply_change(ctx, context.cache, guild_id, Change::Add { key, splits }).await?;
                vec!["Updated config!".to_string()]
            }
            "remove" => {
                let (key, _) = parse_runner_options(&subcommand.options, "ign", "remove")?;
                apply_change(ctx, context.cache, guild_id, Change::Remove { key }).await?;
                vec!["Updated config!".to_string()]
            }
            "list" => {
                let (header, lines) = whitelist_listing(ctx, context.cache, guild_id).await?;
                list_messages(&header, &lines)
            }
            "enable" => {
                set_private(ctx, context.cache, guild_id, true).await?;
                vec![
                    "Whitelist is on. Only whitelisted runners get pings in this server."
                        .to_string(),
                ]
            }
            "disable" => {
                set_private(ctx, context.cache, guild_id, false).await?;
                vec!["Whitelist is off. Paces of every live runner are sent.".to_string()]
            }
            other => {
                return Err(
                    format!("unrecognized subcommand for '/whitelist_115': '{}'", other).into(),
                )
            }
        };
        reply_all(ctx, interaction, messages).await
    }
}

/// Edits the deferred reply with the first message and sends the rest as ephemeral follow-ups.
async fn reply_all(
    ctx: &Context,
    interaction: &ApplicationCommandInteraction,
    messages: Vec<String>,
) -> Result<(), Box<dyn Error>> {
    let mut messages = messages.into_iter();
    let first = messages.next().unwrap_or_default();
    interaction
        .edit_original_interaction_response(&ctx.http, |data| data.content(first))
        .await?;
    for message in messages {
        interaction
            .create_followup_message(&ctx.http, |data| data.content(message).ephemeral(true))
            .await?;
    }
    Ok(())
}

/// The header and the `name:splits` lines of `/whitelist_115 list`. Ensures the entry first.
async fn whitelist_listing(
    ctx: &Context,
    cache: &Arc<Mutex<Cache>>,
    guild_id: GuildId,
) -> Result<(String, Vec<String>), Box<dyn Error>> {
    ensure_entry_for_command(ctx, cache, guild_id).await?;
    let locked_cache = cache.lock().await;
    let entry = locked_cache
        .entries
        .get(&guild_id)
        .ok_or_else(|| format!("failed to get config for guild id: {}", guild_id))?;
    let header = format!(
        "Whitelist is {}. {} runners.",
        if entry.private { "on" } else { "off" },
        entry.player_whitelist.len()
    );
    Ok((header, whitelist_lines(&entry.player_whitelist)))
}

/// Splits the header and lines into messages of at most 2000 characters. Each runner line
/// stays whole. Follow-up messages are a block each, without the header.
pub(super) fn list_messages(header: &str, lines: &[String]) -> Vec<String> {
    let mut messages = Vec::new();
    let mut head = header;
    let mut page: Vec<&str> = Vec::new();
    for line in lines {
        page.push(line.as_str());
        if page.len() > 1 && render(head, &page).chars().count() > MESSAGE_LIMIT {
            let last = page.pop().unwrap_or_default();
            messages.push(render(head, &page));
            head = "";
            page = vec![last];
        }
    }
    if messages.is_empty() && page.is_empty() {
        return vec![header.to_string()];
    }
    messages.push(render(head, &page));
    messages
}

fn render(head: &str, page: &[&str]) -> String {
    let block = if page.is_empty() {
        String::new()
    } else {
        format!("```\n{}\n```", page.join("\n"))
    };
    match (head.is_empty(), block.is_empty()) {
        (_, true) => head.to_string(),
        (true, false) => block,
        (false, false) => format!("{}\n{}", head, block),
    }
}

/// Turns the whitelist on or off. Keeps the runners.
async fn set_private(
    ctx: &Context,
    cache: &Arc<Mutex<Cache>>,
    guild_id: GuildId,
    private: bool,
) -> Result<(), Box<dyn Error>> {
    ensure_entry_for_command(ctx, cache, guild_id).await?;
    let mut locked_cache = cache.lock().await;
    if !locked_cache.modify(guild_id, |entry| entry.private = private) {
        return Err(format!("failed to get config for guild id: {}", guild_id).into());
    }
    Ok(())
}

/// Applies a change and queues it in the database. Ensures the entry first.
pub(super) async fn apply_change(
    ctx: &Context,
    cache: &Arc<Mutex<Cache>>,
    guild_id: GuildId,
    change: Change,
) -> Result<(), Box<dyn Error>> {
    ensure_entry_for_command(ctx, cache, guild_id).await?;
    let mut locked_cache = cache.lock().await;
    let mut players = match locked_cache.entries.get(&guild_id) {
        Some(entry) => entry.player_whitelist.clone(),
        None => return Err(format!("failed to get config for guild id: {}", guild_id).into()),
    };
    match change {
        Change::Remove { key } => {
            if players.is_empty() {
                return Err(
                    format!("failed to remove names from in guild id: {}", guild_id).into(),
                );
            }
            // Runner keys are lower-cased, so removal does not depend on the case typed.
            players.remove(&key.to_lowercase());
            locked_cache.modify(guild_id, |entry| entry.player_whitelist = players);
        }
        Change::Add { key, mut splits } => {
            splits.name = key.clone();
            players.insert(key.to_lowercase(), splits);
            // Adding a runner turns the whitelist on.
            locked_cache.modify(guild_id, |entry| {
                entry.player_whitelist = players;
                entry.private = true;
            });
        }
    }
    Ok(())
}

/// The string value of an option, or the error for a missing or non-string value.
pub(super) fn string_value(option: &CommandDataOption) -> Result<String, Box<dyn Error>> {
    match option.value.as_ref() {
        Some(value) => match value.as_str() {
            Some(text) => Ok(text.to_owned()),
            None => Err(format!("failed to parse string for {} option.", option.name).into()),
        },
        None => Err(format!("failed to get value for {} option.", option.name).into()),
    }
}

/// The value of the `action` option of `/whitelist_uuid_115`.
pub(super) fn action_of(options: &[CommandDataOption]) -> Result<String, Box<dyn Error>> {
    match options.iter().find(|option| option.name == "action") {
        Some(option) => string_value(option),
        None => Err("failed to get value for action option.".into()),
    }
}

/// Reads the runner's key and splits from the options. `key_name` is `ign` or `uuid`. The
/// splits default to 0, which never pings, and are ignored for `remove`.
pub(super) fn parse_runner_options(
    options: &[CommandDataOption],
    key_name: &str,
    action: &str,
) -> Result<(String, PlayerCacheEntry), Box<dyn Error>> {
    let mut key = None;
    let mut splits: [Option<u8>; 5] = [None; 5];
    let mut finish = None;
    for option in options {
        let name = option.name.as_str();
        if name == "action" {
            continue;
        }
        if name == key_name {
            key = Some(string_value(option)?);
        } else if name == "finish" {
            finish = Some(split_value(option, "finish")?);
        } else if let Some(index) = SPLITS.iter().position(|(split, _)| *split == name) {
            splits[index] = Some(split_value(option, SPLITS[index].1)?);
        } else {
            return Err(format!("unrecognized command option: '{}'", name).into());
        }
    }
    let key = key.ok_or_else(|| format!("failed to get value for {} option.", key_name))?;
    let mut entry = PlayerCacheEntry {
        name: key.clone(),
        finish,
        ..PlayerCacheEntry::default()
    };
    if action != "remove" {
        let mut values = [0u8; 5];
        for (index, value) in splits.iter().enumerate() {
            values[index] = value.unwrap_or(0);
        }
        entry.enter_nether = values[0];
        entry.enter_fortress = values[1];
        entry.blind = values[2];
        entry.eye_spy = values[3];
        entry.end_enter = values[4];
    }
    Ok((key, entry))
}

/// A time option as a u8. Larger values are refused rather than wrapped.
fn split_value(option: &CommandDataOption, label: &str) -> Result<u8, Box<dyn Error>> {
    let value = option
        .value
        .as_ref()
        .ok_or_else(|| format!("failed to get value for {} option.", label))?;
    value
        .as_u64()
        .and_then(|int| u8::try_from(int).ok())
        .ok_or_else(|| format!("failed to parse u8 for {} option.", label).into())
}

pub const WHITELIST: Whitelist = Whitelist {};
