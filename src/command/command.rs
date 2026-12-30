use std::{error::Error, sync::Arc};

use serenity::{
    async_trait,
    builder::CreateApplicationCommand,
    client::Context,
    futures::lock::Mutex,
    model::{id::GuildId, prelude::application_command::ApplicationCommandInteraction},
};

use crate::cache::Cache;

pub struct CommandContext<'a> {
    pub ctx: &'a Context,
    pub guild_id: GuildId,
    pub interaction: &'a ApplicationCommandInteraction,
    pub cache: &'a Arc<Mutex<Cache>>,
}

#[async_trait]
pub trait Command: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand;
    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>>;
}
