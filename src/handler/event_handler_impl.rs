use serenity::{
    async_trait,
    client::{Context, EventHandler},
    model::{
        guild::{Guild, Role, UnavailableGuild},
        id::{GuildId, RoleId},
        prelude::{GuildChannel, Interaction, Ready},
    },
};

use crate::handler::Handler;

#[async_trait]
impl EventHandler for Handler {
    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        self.handle_interaction_create(&ctx, interaction).await
    }

    async fn guild_role_delete(
        &self,
        ctx: Context,
        guild_id: GuildId,
        _removed_role_id: RoleId,
        removed_role_data_if_available: Option<Role>,
    ) {
        let role = match removed_role_data_if_available {
            Some(role) => role,
            None => {
                return self
                    .log
                    .error("Failed to delete role: no role data available.");
            }
        };
        self.handle_guild_role_events(&ctx, role, guild_id).await;
    }

    async fn guild_role_create(&self, ctx: Context, new: Role) {
        let guild_id = new.guild_id;
        self.handle_guild_role_events(&ctx, new, guild_id).await;
    }

    async fn channel_create(&self, ctx: Context, channel: &GuildChannel) {
        self.handle_channel_create(&ctx, channel).await;
    }

    async fn channel_delete(&self, _ctx: Context, channel: &GuildChannel) {
        self.handle_channel_delete(channel).await;
    }

    async fn guild_delete(
        &self,
        _ctx: Context,
        incomplete: UnavailableGuild,
        _full: Option<Guild>,
    ) {
        self.handle_guild_delete(incomplete).await
    }

    async fn guild_create(&self, ctx: Context, guild: Guild, _is_new: bool) {
        self.handle_guild_create(&ctx, guild.id).await;
    }

    async fn ready(&self, ctx: Context, ready: Ready) {
        self.handle_ready(ctx, ready).await;
    }
}
