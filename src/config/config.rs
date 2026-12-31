use std::error::Error;

use serenity::{
    client::Context,
    model::{guild::Role, id::GuildId},
};

use crate::{
    cache::{RoleCacheEntry, Split},
    config::{
        extract_split_from_pb_role_name, extract_split_from_role_name,
        extract_splits_and_name_from_role_name, ROLE_PREFIX, ROLE_PREFIX_115, ROLE_PREFIX_17,
        ROLE_PREFIX_AA,
    },
};

pub struct Config;

/// The pace roles of a guild. A role that cannot be read is left out and described in
/// `problems`, so it does not cost the guild its other pings.
#[derive(Default)]
pub struct ParsedRoles {
    pub roles: Vec<RoleCacheEntry>,
    pub problems: Vec<String>,
}

impl ParsedRoles {
    /// The first problem as an error, for commands that report a bad role to the admin.
    pub fn check(self) -> Result<(), Box<dyn Error>> {
        match self.problems.into_iter().next() {
            Some(problem) => Err(problem.into()),
            None => Ok(()),
        }
    }
}

impl Config {
    /// Parses the pace roles of a guild from the serenity cache. No Discord request.
    pub fn parse_roles_for_guild(
        ctx: &Context,
        guild_id: GuildId,
    ) -> Result<ParsedRoles, Box<dyn Error>> {
        let guild = match ctx.cache.guild(guild_id) {
            Some(guild) => guild,
            None => {
                return Err(format!("failed to construct guild from guild id: {}", guild_id).into())
            }
        };
        let name = guild.name;

        let mut parsed = ParsedRoles::default();
        for role in guild
            .roles
            .iter()
            .map(|(_, role)| role)
            .filter(|r| {
                r.name.starts_with(ROLE_PREFIX)
                    && !r.name.starts_with(ROLE_PREFIX_115)
                    && !r.name.starts_with(ROLE_PREFIX_17)
                    && !r.name.starts_with(ROLE_PREFIX_AA)
            })
            .collect::<Vec<_>>()
        {
            match RoleCacheEntry::new(role.to_owned()) {
                Ok(role) => parsed.roles.push(role),
                Err(err) => parsed.problems.push(format!(
                    "failed to make role data for role: {} in guild name: {} due to: {}",
                    role.name, name, err
                )),
            };
        }
        // Discord's cache has no order; the same problem should be reported each time.
        parsed.problems.sort();
        Ok(parsed)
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
