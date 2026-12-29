use std::{collections::HashMap, sync::Arc};

use serenity::{
    futures::lock::Mutex,
    model::id::{ChannelId, GuildId},
};

use crate::cache::{GuildCacheEntry, Runners};

pub type CacheKey = GuildId;
pub struct Cache {
    pub refresh_locks: HashMap<GuildId, Arc<Mutex<()>>>,
    pub entries: HashMap<CacheKey, GuildCacheEntry>,
}

impl Cache {
    pub fn new() -> Self {
        Self {
            refresh_locks: HashMap::new(),
            entries: HashMap::new(),
        }
    }

    // Suppress public posts immediately, even if reading the new list subsequently fails.
    pub fn observe_whitelist(&mut self, id: GuildId, channel: ChannelId) {
        if let Some(entry) = self.entries.get_mut(&id) {
            if entry.runners.channel() != Some(channel) {
                entry.runners = Runners::Whitelist {
                    channel,
                    players: HashMap::new(),
                };
            }
        }
    }

    pub fn install(
        &mut self,
        id: GuildId,
        entry: GuildCacheEntry,
        removed: Option<ChannelId>,
    ) -> Result<String, String> {
        if let Some(channel) = self.entries.get(&id).and_then(|e| e.runners.channel()) {
            if entry.runners.channel().is_none() && removed != Some(channel) {
                return Err(format!(
                    "Expected whitelist channel <#{}> is missing. Keeping whitelist mode.",
                    channel
                ));
            }
        }
        let summary = format!(
            "Alerts in <#{}>. {}",
            entry.pace_channel,
            entry.runners.summary()
        );
        self.entries.insert(id, entry);
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const GUILD: GuildId = GuildId(1);
    const CHANNEL: ChannelId = ChannelId(42);

    fn entry(runners: Runners) -> GuildCacheEntry {
        GuildCacheEntry {
            name: "Test".into(),
            pace_channel: ChannelId(7),
            lb_channel: None,
            runners,
            roles: vec![],
        }
    }

    fn whitelist(content: &str) -> GuildCacheEntry {
        entry(Runners::Whitelist {
            channel: CHANNEL,
            players: Config::parse_players(content).unwrap(),
        })
    }

    #[test]
    fn public_requires_live_and_strictly_sub_ten() {
        let runners = Runners::Public;
        assert!(runners.player("Runner", "id", false).is_none());
        let runner = runners.player("Runner", "id", true).unwrap();
        assert!(runners.allows_finish(&runner, 599_999));
        assert!(!runners.allows_finish(&runner, 600_000));
        assert!(!runners.allows_finish(&runner, 650_000));
        assert!(!runners.allows_finish(&runner, 256 * 60_000));
    }

    #[test]
    fn public_runners_never_become_whitelist_members() {
        let mut cache = Cache::new();
        let public = cache.install(GUILD, entry(Runners::Public), None).unwrap();
        assert!(public.contains("Public mode"));
        for name in ["Czelco", "Marvon_"] {
            let runners = &cache.entries[&GUILD].runners;
            let player = runners.player(name, "id", true).unwrap();
            assert!(runners.allows_finish(&player, 540_000));
        }

        // A newly created or renamed channel may not yet have a readable config.
        cache.observe_whitelist(GUILD, CHANNEL);
        assert!(cache.entries[&GUILD]
            .runners
            .player("Czelco", "id", true)
            .is_none());
        let summary = cache
            .install(
                GUILD,
                whitelist("```\nGrooble_:3/7/9/11/12\nFriend:3/6/8/10/11/13\n```"),
                None,
            )
            .unwrap();
        assert!(summary.contains("Whitelist mode"));
        assert!(summary.contains("Configured runners: 2"));
        assert!(summary.contains("<#42>"));
        let runners = &cache.entries[&GUILD].runners;
        for name in ["Czelco", "Marvon_", "NewRunner"] {
            assert!(runners.player(name, "id", true).is_none());
        }
        let player = runners.player("GROOBLE_", "id", false).unwrap();
        assert!(runners.allows_finish(&player, 15 * 60_000));
        let friend = runners.player("friend", "id", true).unwrap();
        assert!(runners.allows_finish(&friend, 13 * 60_000 - 1));
        assert!(!runners.allows_finish(&friend, 13 * 60_000));
    }

    #[test]
    fn missing_channel_does_not_downgrade_without_matching_removal() {
        let mut cache = Cache::new();
        cache
            .install(GUILD, whitelist("Friend:1/2/3/4/5"), None)
            .unwrap();
        cache.observe_whitelist(GUILD, CHANNEL);
        for removed in [None, Some(ChannelId(99))] {
            assert!(cache
                .install(GUILD, entry(Runners::Public), removed)
                .is_err());
            let runners = &cache.entries[&GUILD].runners;
            assert!(runners.player("Friend", "a", false).is_some());
            assert!(runners.player("Other", "b", true).is_none());
        }
        cache
            .install(GUILD, entry(Runners::Public), Some(CHANNEL))
            .unwrap();
        let runners = &cache.entries[&GUILD].runners;
        assert!(runners.player("Other", "b", true).is_some());
        assert!(runners.player("Friend", "a", false).is_none());
    }

    #[test]
    fn reload_replaces_whitelist_and_empty_list_stays_private() {
        let mut cache = Cache::new();
        cache
            .install(GUILD, whitelist("Friend:1/2/3/4/5"), None)
            .unwrap();
        let summary = cache.install(GUILD, whitelist("```\n\n```"), None).unwrap();
        assert!(summary.contains("Configured runners: 0"));
        assert!(cache.entries[&GUILD]
            .runners
            .player("Friend", "a", true)
            .is_none());
    }

    #[test]
    fn failed_refresh_keeps_only_the_last_valid_list_for_the_same_channel() {
        let mut cache = Cache::new();
        cache
            .install(GUILD, whitelist("Friend:1/2/3/4/5"), None)
            .unwrap();
        cache.observe_whitelist(GUILD, CHANNEL);
        assert!(Config::parse_players("Other:1/2/3/4/5\nbroken").is_err());
        let runners = &cache.entries[&GUILD].runners;
        assert!(runners.player("Friend", "a", true).is_some());
        assert!(runners.player("Other", "b", true).is_none());

        // A replacement channel must not inherit the old channel's runners.
        cache.observe_whitelist(GUILD, ChannelId(43));
        assert!(cache.entries[&GUILD]
            .runners
            .player("Friend", "a", true)
            .is_none());
        assert!(cache
            .install(GUILD, entry(Runners::Public), Some(CHANNEL))
            .is_err());
    }

    #[test]
    fn uuid_precedes_name_and_zero_finish_disables_finishes() {
        let guild = whitelist("Runner:1/2/3/4/5/9\nAABB:2/3/4/5/6/0");
        let runners = guild.runners;
        let renamed = runners.player("Renamed", "aabb", false).unwrap();
        assert_eq!(renamed.first_structure, 2);
        let both = runners.player("Runner", "AABB", true).unwrap();
        assert!(!runners.allows_finish(&both, 1));
    }
}
