use std::{collections::HashMap, sync::Arc};

use serenity::model::id::GuildId;

use crate::{
    cache::GuildCacheEntry,
    store::{GuildRecord, Store},
};

pub type CacheKey = GuildId;
pub struct Cache {
    pub entries: HashMap<CacheKey, GuildCacheEntry>,
    store: Arc<Store>,
}

impl Cache {
    /// Starts with the guilds stored in the database. Their roles come from GUILD_CREATE.
    pub fn restore(store: Arc<Store>) -> Self {
        let entries = store
            .snapshot()
            .into_iter()
            .map(|record| (GuildId(record.guild_id), record.into_entry()))
            .collect();
        Self { entries, store }
    }

    /// Updates the map first, then queues the database write.
    pub fn set(&mut self, guild_id: GuildId, entry: GuildCacheEntry) {
        let record = GuildRecord::from_entry(guild_id.0, &entry);
        self.entries.insert(guild_id, entry);
        self.store.set(record);
    }

    pub fn remove(&mut self, guild_id: GuildId) -> Option<GuildCacheEntry> {
        let removed = self.entries.remove(&guild_id);
        self.store.remove(guild_id.0);
        removed
    }

    /// Changes a cached guild in place and queues the result. Returns false if the guild
    /// is not cached.
    pub fn modify(&mut self, guild_id: GuildId, change: impl FnOnce(&mut GuildCacheEntry)) -> bool {
        let Some(entry) = self.entries.get_mut(&guild_id) else {
            return false;
        };
        change(entry);
        let record = GuildRecord::from_entry(guild_id.0, entry);
        self.store.set(record);
        true
    }
}
