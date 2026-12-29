use std::{collections::HashMap, error::Error};

use serenity::{
    client::Context,
    model::{channel::GuildChannel, guild::Role, id::GuildId},
};

use crate::{
    cache::{GuildCacheEntry, PlayerCacheEntry, RoleCacheEntry, Runners, Split},
    config::{
        extract_name_or_uuid_and_splits_from_config_line, extract_split_from_pb_role_name,
        extract_split_from_role_name, extract_splits_and_name_from_role_name, PACEMANBOT_CHANNEL,
        PACEMANBOT_RUNNER_LEADERBOARD_CHANNEL, PACEMANBOT_RUNNER_NAMES_CHANNEL, ROLE_PREFIX,
        ROLE_PREFIX_115, ROLE_PREFIX_17, ROLE_PREFIX_AA,
    },
};

pub struct Config;

impl Config {
    pub fn channels(ctx: &Context, guild_id: GuildId) -> Result<Vec<GuildChannel>, String> {
        let channels = ctx
            .cache
            .guild_channels(guild_id)
            .ok_or_else(|| format!("failed to get channels for guild id: {}", guild_id))?;
        Ok(channels.into_iter().map(|(_, channel)| channel).collect())
    }

    pub async fn parse_config_for_guild(
        ctx: &Context,
        guild_id: GuildId,
        channels: &[GuildChannel],
    ) -> Result<GuildCacheEntry, Box<dyn Error>> {
        let guild = match ctx.cache.guild(guild_id) {
            Some(name) => name,
            None => {
                return Err(format!("failed to construct guild from guild id: {}", guild_id).into())
            }
        };
        let name = guild.name;

        let pace_channel = match channels.iter().find(|c| c.name == PACEMANBOT_CHANNEL) {
            Some(channel) => channel.id,
            None => {
                return Err(format!(
                    "failed to find #{} in guild name: {}",
                    PACEMANBOT_CHANNEL, name,
                )
                .into());
            }
        };
        let lb_channel = channels
            .iter()
            .find(|c| c.name == PACEMANBOT_RUNNER_LEADERBOARD_CHANNEL)
            .map(|c| c.id);

        let runners = if let Some(players_channel) = channels
            .iter()
            .find(|c| c.name == PACEMANBOT_RUNNER_NAMES_CHANNEL)
        {
            let messages = players_channel.messages(&ctx.http, |m| m.limit(1)).await?;
            let first_message = match messages.last() {
                Some(msg) => msg,
                None => {
                    return Err(format!(
                        "failed to get first message from #{} in guild name: {}.",
                        PACEMANBOT_RUNNER_NAMES_CHANNEL, name
                    )
                    .into())
                }
            };
            Runners::Whitelist {
                channel: players_channel.id,
                players: Self::parse_players(&first_message.content)?,
            }
        } else {
            Runners::Public
        };

        let mut roles: Vec<RoleCacheEntry> = vec![];
        for role in guild.roles.values().filter(|r| {
            r.name.starts_with(ROLE_PREFIX)
                && !r.name.starts_with(ROLE_PREFIX_115)
                && !r.name.starts_with(ROLE_PREFIX_17)
                && !r.name.starts_with(ROLE_PREFIX_AA)
        }) {
            let role_data = match RoleCacheEntry::new(role.to_owned()) {
                Ok(data) => data,
                Err(err) => {
                    return Err(format!(
                        "failed to make role data for role: {} in guild name: {} due to: {}",
                        role.name, name, err
                    )
                    .into())
                }
            };
            roles.push(role_data);
        }
        Ok(GuildCacheEntry {
            name,
            pace_channel,
            lb_channel,
            runners,
            roles,
        })
    }

    pub(crate) fn parse_players(
        content: &str,
    ) -> Result<HashMap<String, PlayerCacheEntry>, Box<dyn Error>> {
        let mut players = HashMap::new();
        for line in content.lines() {
            if line == "```" || line.is_empty() {
                continue;
            }
            let (name_or_uuid, splits) = extract_name_or_uuid_and_splits_from_config_line(line)?;
            players.insert(name_or_uuid.to_lowercase(), splits);
        }
        Ok(players)
    }

    pub fn parse_role_config_for_role(role: Role) -> Result<RoleCacheEntry, Box<dyn Error>> {
        let split: Split;
        let mut minutes: u8 = 0;
        let mut seconds: u8 = 0;
        let mut runner: String = String::new();
        if role.name.contains("PB") {
            split = match extract_split_from_pb_role_name(role.name.as_str()) {
                Some(tup) => tup,
                None => {
                    return Err(format!(
                        "failed to extract split from pb role name: {}.",
                        role.name
                    )
                    .into())
                }
            };
        } else if role.name.contains("+") {
            (split, minutes, seconds, runner) =
                match extract_splits_and_name_from_role_name(role.name.as_str()) {
                    Ok(tup) => tup,
                    Err(err) => {
                        return Err(format!(
                            "failed to extract split from pb role name: {} due to: {}",
                            role.name, err
                        )
                        .into())
                    }
                }
        } else {
            (split, minutes, seconds) = match extract_split_from_role_name(role.name.as_str()) {
                Ok(tup) => tup,
                Err(err) => {
                    return Err(format!(
                        "failed to extract split from role name: {} due to: {}",
                        role.name, err
                    )
                    .into())
                }
            };
        }
        Ok(RoleCacheEntry {
            role,
            split,
            minutes,
            seconds,
            runner,
        })
    }
}
