use std::{
    collections::{hash_map::Entry, HashMap},
    error::Error,
    sync::Arc,
};

use serenity::{
    async_trait,
    builder::CreateApplicationCommand,
    client::Context,
    futures::lock::Mutex,
    model::id::{ChannelId, GuildId, MessageId},
};

use crate::{
    cache::{Cache, GuildCacheEntry, Leaderboard, PlayerCacheEntry},
    command::{Command, CommandContext},
    config::{
        blank_entry, fetch_board_message, fetch_runner_message, find_legacy_channels,
        parse_whitelist_lenient, Config, RunnerMessage, LEGACY_LEADERBOARD_CHANNEL,
        LEGACY_RUNNER_NAMES_CHANNEL,
    },
    dispatcher::mins_secs_to_millis,
};

pub struct Migrate;

/// Discord's limit for a message's content.
const MESSAGE_LIMIT: usize = 2000;
const BOARD_HEADER: &str = "## Runner Leaderboard";

/// One line of a board: `` `m:ss` `` then two tabs and the runner. Returns None for anything
/// that does not read as that, including times that do not fit a u8.
fn parse_board_line(line: &str) -> Option<(String, u64)> {
    let (time, runner) = line.split_once("\t\t")?;
    let runner = runner.trim();
    if runner.is_empty() {
        return None;
    }
    let (minutes, seconds) = time.trim().trim_matches('`').split_once(':')?;
    let minutes: u8 = minutes.parse().ok()?;
    let seconds: u8 = seconds.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    Some((runner.to_string(), mins_secs_to_millis((minutes, seconds))))
}

/// A board read from the old message.
#[derive(Debug, Default, PartialEq)]
pub struct ParsedBoard {
    /// The best time of each runner.
    pub times: Leaderboard,
    /// How many lines were read, duplicates included.
    pub imported: usize,
    /// The lines that could not be read, as typed.
    pub skipped: Vec<String>,
}

pub fn parse_board(content: &str) -> ParsedBoard {
    let mut parsed = ParsedBoard::default();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line == BOARD_HEADER {
            continue;
        }
        match parse_board_line(line) {
            Some((runner, millis)) => {
                parsed.imported += 1;
                merge_time(&mut parsed.times, runner, millis);
            }
            None => parsed.skipped.push(line.to_string()),
        }
    }
    parsed
}

pub fn merge_time(board: &mut Leaderboard, runner: String, millis: u64) {
    board
        .entry(runner)
        .and_modify(|best| *best = (*best).min(millis))
        .or_insert(millis);
}

/// Keeps the faster time of each runner.
pub fn merge_board(into: &mut Leaderboard, from: &Leaderboard) {
    for (runner, millis) in from {
        merge_time(into, runner.clone(), *millis);
    }
}

/// Adds the runners that `into` does not have. Its splits win. Returns how many were added.
pub fn import_missing_runners(
    into: &mut HashMap<String, PlayerCacheEntry>,
    from: HashMap<String, PlayerCacheEntry>,
) -> usize {
    let mut added = 0;
    for (key, player) in from {
        if let Entry::Vacant(vacant) = into.entry(key) {
            vacant.insert(player);
            added += 1;
        }
    }
    added
}

/// What the old channels offer for one entry. Each part is None when there is nothing to move.
#[derive(Default)]
pub struct Plan {
    /// The old pace channel, used only if the entry has none.
    pub pace: Option<ChannelId>,
    /// The old board channel, used only if the entry has none and the admin never chose one.
    pub lb_channel: Option<ChannelId>,
    /// Runners read from the old whitelist message.
    pub whitelist: Option<HashMap<String, PlayerCacheEntry>>,
    /// The board read from the old message, and the message's id if the bot wrote it.
    pub board: Option<(Leaderboard, Option<MessageId>)>,
}

/// What `apply_plan` changed.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    pub pace_set: bool,
    pub lb_set: bool,
    pub whitelist_moved: bool,
    pub runners_added: usize,
    pub board_merged: bool,
}

impl Applied {
    pub fn moved(&self) -> bool {
        self.pace_set || self.lb_set || self.whitelist_moved || self.board_merged
    }
}

/// Moves what the entry does not have yet. Data the entry already holds wins, so running the
/// plan again changes nothing.
pub fn apply_plan(entry: &mut GuildCacheEntry, plan: &Plan) -> Applied {
    let mut applied = Applied::default();
    if entry.pace_channel.is_none() {
        if let Some(channel) = plan.pace {
            entry.pace_channel = Some(channel);
            applied.pace_set = true;
        }
    }
    if let Some(channel) = plan.lb_channel {
        if entry.lb_channel.is_none() && !entry.lb_migrated {
            entry.lb_channel = Some(channel);
            entry.lb_legacy = true;
            entry.lb_message = None;
            applied.lb_set = true;
        }
    }
    if let Some(runners) = &plan.whitelist {
        if !entry.whitelist_migrated {
            applied.runners_added =
                import_missing_runners(&mut entry.player_whitelist, runners.clone());
            // The old whitelist was a private one.
            entry.private = true;
            entry.whitelist_migrated = true;
            applied.whitelist_moved = true;
        }
    }
    if let Some((board, message)) = &plan.board {
        if entry.lb_legacy {
            merge_board(&mut entry.leaderboard, board);
            entry.lb_message = *message;
            entry.lb_legacy = false;
            applied.board_merged = true;
        }
    }
    applied
}

/// The runners of the old whitelist message. Lines that cannot be read are returned as skipped.
pub fn whitelist_from_message(
    message: Option<RunnerMessage>,
) -> Result<(HashMap<String, PlayerCacheEntry>, Vec<String>), String> {
    match message {
        None => Ok((HashMap::new(), Vec::new())),
        Some(message) if message.is_hidden() => Err(format!(
            "the newest message in #{} was not written by the bot and its content is hidden.",
            LEGACY_RUNNER_NAMES_CHANNEL
        )),
        Some(message) => Ok(parse_whitelist_lenient(&message.content)),
    }
}

/// The board of the old message, and the message's id if the bot wrote it.
pub fn board_from_message(
    message: Option<RunnerMessage>,
) -> Result<(ParsedBoard, Option<MessageId>), String> {
    match message {
        None => Ok((ParsedBoard::default(), None)),
        Some(message) if message.is_hidden() => Err(format!(
            "the newest message in #{} was not written by the bot and its content is hidden.",
            LEGACY_LEADERBOARD_CHANNEL
        )),
        Some(message) => {
            let id = message.by_bot.then_some(message.id);
            Ok((parse_board(&message.content), id))
        }
    }
}

/// The cause of a failed read, in words for the admin.
fn read_error(channel: ChannelId, err: &(dyn Error + 'static)) -> String {
    if let Some(serenity::Error::Http(http)) = err.downcast_ref::<serenity::Error>() {
        if let serenity::http::HttpError::UnsuccessfulRequest(response) = &**http {
            if response.status_code.as_u16() == 403 {
                return format!(
                    "the bot needs View Channel and Read Message History in <#{}>.",
                    channel
                );
            }
        }
    }
    err.to_string()
}

async fn read_whitelist(
    ctx: &Context,
    channel: ChannelId,
) -> Result<(HashMap<String, PlayerCacheEntry>, Vec<String>), String> {
    let message = fetch_runner_message(ctx, channel)
        .await
        .map_err(|err| read_error(channel, err.as_ref()))?;
    whitelist_from_message(message)
}

async fn read_board(
    ctx: &Context,
    channel: ChannelId,
) -> Result<(ParsedBoard, Option<MessageId>), String> {
    let message = fetch_board_message(ctx, channel)
        .await
        .map_err(|err| read_error(channel, err.as_ref()))?;
    board_from_message(message)
}

/// Which state the entry was in before this run.
#[derive(Clone, Copy, Default)]
struct Settled {
    exists: bool,
    lb_channel: Option<ChannelId>,
    lb_legacy: bool,
    lb_migrated: bool,
    whitelist_migrated: bool,
}

impl Settled {
    fn of(entry: Option<&GuildCacheEntry>) -> Self {
        match entry {
            Some(entry) => Self {
                exists: true,
                lb_channel: entry.lb_channel,
                lb_legacy: entry.lb_legacy,
                lb_migrated: entry.lb_migrated,
                whitelist_migrated: entry.whitelist_migrated,
            },
            None => Self::default(),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum WhitelistLine {
    Imported(usize),
    AlreadyMigrated,
    NoChannel {
        private: bool,
    },
    /// The failure is reported on the first line instead.
    Failed,
}

#[derive(Debug, PartialEq)]
pub enum BoardLine {
    Imported(usize),
    AlreadyMigrated,
    NoChannel,
    Failed(String),
}

/// Everything the reply says.
pub struct Report {
    /// The whitelist could not be read; nothing of it changed.
    pub failure: Option<String>,
    pub moved: bool,
    pub pace: Option<ChannelId>,
    pub whitelist: WhitelistLine,
    pub board: BoardLine,
    pub skipped: Vec<String>,
    pub delete_hint: bool,
}

/// The reply text. The skipped lines are cut, with a count, if the text would be too long.
pub fn render(report: &Report) -> String {
    let first = match &report.failure {
        Some(cause) => format!("Migration failed: {}", cause),
        None if report.moved => "Migration complete.".to_string(),
        None => "Nothing left to migrate.".to_string(),
    };
    let mut head = vec![first];
    head.push(match report.pace {
        Some(channel) => format!("Pace channel: <#{}>", channel),
        None => {
            "Pace channel: not set. Run /pace_channel_115 set in the channel that should get paces."
                .to_string()
        }
    });
    match report.whitelist {
        WhitelistLine::Imported(count) => {
            head.push(format!("Whitelist: {} runners imported.", count))
        }
        WhitelistLine::AlreadyMigrated => head.push("Whitelist: already migrated.".to_string()),
        WhitelistLine::NoChannel { private: false } => head.push(format!(
            "Whitelist: no #{} channel found, so paces of every live runner are sent.",
            LEGACY_RUNNER_NAMES_CHANNEL
        )),
        WhitelistLine::NoChannel { private: true } => head.push(format!(
            "Whitelist: no #{} channel found.",
            LEGACY_RUNNER_NAMES_CHANNEL
        )),
        WhitelistLine::Failed => {}
    }
    head.push(match &report.board {
        BoardLine::Imported(count) => format!("Leaderboard: {} times imported.", count),
        BoardLine::AlreadyMigrated => "Leaderboard: already migrated.".to_string(),
        BoardLine::NoChannel => {
            format!(
                "Leaderboard: no #{} channel found.",
                LEGACY_LEADERBOARD_CHANNEL
            )
        }
        BoardLine::Failed(cause) => format!("Leaderboard: could not be read: {}", cause),
    });
    let tail: Vec<String> = if report.delete_hint {
        vec![format!(
            "You can delete #{}. The bot no longer uses it.",
            LEGACY_RUNNER_NAMES_CHANNEL
        )]
    } else {
        Vec::new()
    };
    let mut shown = report.skipped.len();
    loop {
        let text = assemble(&head, &report.skipped, shown, &tail);
        if text.chars().count() <= MESSAGE_LIMIT || shown == 0 {
            return text;
        }
        shown -= 1;
    }
}

fn assemble(head: &[String], skipped: &[String], shown: usize, tail: &[String]) -> String {
    let mut lines: Vec<String> = head.to_vec();
    if !skipped.is_empty() {
        lines.push("Skipped lines that could not be read:".to_string());
        lines.push("```".to_string());
        // A backtick in a line could end the block early.
        lines.extend(skipped.iter().take(shown).map(|l| l.replace('`', "'")));
        if shown < skipped.len() {
            lines.push(format!("... and {} more", skipped.len() - shown));
        }
        lines.push("```".to_string());
    }
    lines.extend(tail.iter().cloned());
    lines.join("\n")
}

/// Runs the migration and returns the reply. Discord is read without the cache lock; the
/// merge is applied under it.
pub async fn run_migration(
    ctx: &Context,
    cache: &Arc<Mutex<Cache>>,
    guild_id: GuildId,
) -> Result<String, Box<dyn Error>> {
    let channels = find_legacy_channels(ctx, guild_id)
        .ok_or_else(|| format!("failed to get channels for guild id: {}", guild_id))?;
    let name = ctx
        .cache
        .guild_field(guild_id, |guild| guild.name.clone())
        .ok_or_else(|| format!("failed to construct guild from guild id: {}", guild_id))?;
    let settled = Settled::of(cache.lock().await.entries.get(&guild_id));

    // The board channel is decided from the state before the reads.
    let new_lb = if settled.lb_channel.is_none() && !settled.lb_migrated {
        channels.leaderboard
    } else {
        None
    };
    let board_channel = if settled.lb_legacy {
        settled.lb_channel
    } else {
        new_lb
    };
    let whitelist_channel = channels
        .runner_names
        .filter(|_| !settled.whitelist_migrated);

    let whitelist_read = match whitelist_channel {
        Some(channel) => Some(read_whitelist(ctx, channel).await),
        None => None,
    };
    if let Some(Err(cause)) = &whitelist_read {
        // Nothing is stored for a guild the import never stored: it must not turn public.
        if !settled.exists {
            return Ok(format!("Migration failed: {}", cause));
        }
    }
    let board_read = match board_channel {
        Some(channel) => Some(read_board(ctx, channel).await),
        None => None,
    };

    let plan = Plan {
        pace: channels.pace,
        lb_channel: new_lb,
        whitelist: match &whitelist_read {
            Some(Ok((runners, _))) => Some(runners.clone()),
            _ => None,
        },
        board: match &board_read {
            Some(Ok((parsed, message))) => Some((parsed.times.clone(), *message)),
            _ => None,
        },
    };

    let (applied, pace, private, whitelist_migrated) = {
        let mut locked_cache = cache.lock().await;
        if !locked_cache.entries.contains_key(&guild_id) {
            let roles = Config::parse_roles_for_guild(ctx, guild_id)
                .unwrap_or_default()
                .roles;
            locked_cache.set(guild_id, blank_entry(name, roles));
        }
        let mut applied = Applied::default();
        locked_cache.modify(guild_id, |entry| applied = apply_plan(entry, &plan));
        let entry = locked_cache
            .entries
            .get(&guild_id)
            .ok_or_else(|| format!("failed to get config for guild id: {}", guild_id))?;
        (
            applied,
            entry.pace_channel,
            entry.private,
            entry.whitelist_migrated,
        )
    };

    let failure = match &whitelist_read {
        Some(Err(cause)) => Some(cause.clone()),
        _ => None,
    };
    let whitelist = match &whitelist_read {
        Some(Ok(_)) if applied.whitelist_moved => WhitelistLine::Imported(applied.runners_added),
        Some(Ok(_)) => WhitelistLine::AlreadyMigrated,
        Some(Err(_)) => WhitelistLine::Failed,
        None if settled.whitelist_migrated => WhitelistLine::AlreadyMigrated,
        None => WhitelistLine::NoChannel { private },
    };
    let board = match &board_read {
        Some(Ok((parsed, _))) => BoardLine::Imported(parsed.imported),
        Some(Err(cause)) => BoardLine::Failed(cause.clone()),
        None if settled.lb_channel.is_some() => BoardLine::AlreadyMigrated,
        None if settled.lb_migrated && channels.leaderboard.is_some() => BoardLine::AlreadyMigrated,
        None => BoardLine::NoChannel,
    };
    let mut skipped = Vec::new();
    if let Some(Ok((_, lines))) = &whitelist_read {
        skipped.extend(lines.iter().cloned());
    }
    if let Some(Ok((parsed, _))) = &board_read {
        skipped.extend(parsed.skipped.iter().cloned());
    }
    let report = Report {
        failure,
        moved: applied.moved(),
        pace,
        whitelist,
        board,
        skipped,
        delete_hint: channels.runner_names.is_some() && whitelist_migrated,
    };
    Ok(render(&report))
}

#[async_trait]
impl Command for Migrate {
    fn name(&self) -> &str {
        "migrate_115"
    }

    fn description(&self) -> &str {
        "Move the settings of the old channel setup into the bot. Safe to run again."
    }

    fn create_options<'a>(
        &self,
        command: &'a mut CreateApplicationCommand,
    ) -> &'a mut CreateApplicationCommand {
        command
    }

    async fn execute(&self, context: CommandContext<'_>) -> Result<(), Box<dyn Error>> {
        let reply = run_migration(context.ctx, context.cache, context.guild_id).await?;
        context
            .interaction
            .edit_original_interaction_response(&context.ctx.http, |data| data.content(reply))
            .await?;
        Ok(())
    }
}

pub const MIGRATE: Migrate = Migrate {};

#[cfg(test)]
mod tests {
    use super::*;

    fn player(first: u8) -> PlayerCacheEntry {
        PlayerCacheEntry {
            name: String::new(),
            enter_nether: first,
            ..PlayerCacheEntry::default()
        }
    }

    fn entry() -> GuildCacheEntry {
        blank_entry("guild".to_string(), Vec::new())
    }

    fn runners(list: &[(&str, u8)]) -> HashMap<String, PlayerCacheEntry> {
        list.iter()
            .map(|(name, first)| (name.to_string(), player(*first)))
            .collect()
    }

    #[test]
    fn the_board_keeps_the_faster_time_of_each_runner() {
        let mut board = Leaderboard::new();
        merge_board(
            &mut board,
            &parse_board("`9:00`\t\talice\n`7:00`\t\tbob").times,
        );
        merge_board(
            &mut board,
            &parse_board("`8:00`\t\talice\n`6:00`\t\tbob").times,
        );
        merge_board(&mut board, &parse_board("`9:30`\t\talice").times);
        assert_eq!(board["alice"], 8 * 60_000);
        assert_eq!(board["bob"], 6 * 60_000);
    }

    #[test]
    fn a_board_is_merged_once_when_it_is_read_again() {
        let parsed = parse_board("## Runner Leaderboard\n\n`9:00`\t\talice");
        let mut board = Leaderboard::new();
        merge_board(&mut board, &parsed.times);
        let once = board.clone();
        merge_board(&mut board, &parsed.times);
        assert_eq!(board, once);
    }

    #[test]
    fn bad_board_lines_are_skipped_and_never_panic() {
        let content = "## Runner Leaderboard\n\n`ab`\t\tx\n`300:00`\t\ty\n`1:2:3`\t\tz\n`9:99`\t\tw\n`1:00`\t\t\nno tabs 1:00 q\n`7:00`\t\tbob";
        let parsed = parse_board(content);
        assert_eq!(parsed.imported, 1);
        assert_eq!(parsed.times["bob"], 7 * 60_000);
        assert_eq!(parsed.skipped.len(), 6);
        assert!(parsed.skipped.contains(&"`ab`\t\tx".to_string()));
        assert!(parsed.skipped.contains(&"`300:00`\t\ty".to_string()));
    }

    #[test]
    fn strange_input_never_panics() {
        for content in [
            "",
            "\t\t",
            "::",
            "`:`\t\t",
            "99999999999:1\t\ta",
            "\u{0}\t\t\u{1f600}",
        ] {
            let _ = parse_board(content);
            let _ = parse_whitelist_lenient(content);
        }
    }

    #[test]
    fn existing_runners_keep_their_splits() {
        let mut into = runners(&[("alice", 9)]);
        let added = import_missing_runners(&mut into, runners(&[("alice", 1), ("bob", 2)]));
        assert_eq!(added, 1);
        assert_eq!(into["alice"].enter_nether, 9);
        assert_eq!(into["bob"].enter_nether, 2);
    }

    #[test]
    fn the_plan_moves_once_and_a_second_run_changes_nothing() {
        let mut guild = entry();
        let plan = Plan {
            pace: Some(ChannelId(1)),
            lb_channel: Some(ChannelId(2)),
            whitelist: Some(runners(&[("alice", 1)])),
            board: Some((parse_board("`9:00`\t\talice").times, Some(MessageId(3)))),
        };
        let first = apply_plan(&mut guild, &plan);
        assert!(first.moved());
        assert_eq!(first.runners_added, 1);
        let after_first = (
            guild.pace_channel,
            guild.lb_channel,
            guild.lb_legacy,
            guild.leaderboard.clone(),
            guild.player_whitelist.len(),
        );
        let second = apply_plan(&mut guild, &plan);
        assert!(!second.moved());
        assert_eq!(second.runners_added, 0);
        assert_eq!(
            after_first,
            (
                guild.pace_channel,
                guild.lb_channel,
                guild.lb_legacy,
                guild.leaderboard.clone(),
                guild.player_whitelist.len(),
            )
        );
    }

    #[test]
    fn a_removed_runner_stays_removed_and_a_chosen_channel_stays() {
        let mut guild = entry();
        guild.pace_channel = Some(ChannelId(10));
        guild.whitelist_migrated = true;
        guild.lb_migrated = true;
        let plan = Plan {
            pace: Some(ChannelId(1)),
            lb_channel: Some(ChannelId(2)),
            whitelist: Some(runners(&[("alice", 1)])),
            board: None,
        };
        let applied = apply_plan(&mut guild, &plan);
        assert!(!applied.moved());
        assert!(guild.player_whitelist.is_empty());
        assert_eq!(guild.pace_channel, Some(ChannelId(10)));
        assert_eq!(guild.lb_channel, None);
    }

    #[test]
    fn the_board_message_id_is_kept_only_when_the_bot_wrote_it() {
        let mut guild = entry();
        guild.lb_legacy = true;
        guild.lb_channel = Some(ChannelId(2));
        let plan = Plan {
            board: Some((Leaderboard::new(), None)),
            ..Plan::default()
        };
        apply_plan(&mut guild, &plan);
        assert_eq!(guild.lb_message, None);
        assert!(!guild.lb_legacy);
    }

    #[test]
    fn a_hidden_user_message_is_an_error_and_a_bot_message_is_read() {
        let hidden = RunnerMessage {
            id: MessageId(1),
            content: "  ".to_string(),
            by_bot: false,
        };
        assert!(whitelist_from_message(Some(hidden)).is_err());
        let bot = RunnerMessage {
            id: MessageId(1),
            content: "```\nalice:1/2/3/4/5\nbad\n```".to_string(),
            by_bot: true,
        };
        let (runners, skipped) = whitelist_from_message(Some(bot)).unwrap();
        assert_eq!(runners.len(), 1);
        assert_eq!(skipped, ["bad"]);
    }

    fn report(skipped: Vec<String>) -> Report {
        Report {
            failure: None,
            moved: false,
            pace: None,
            whitelist: WhitelistLine::AlreadyMigrated,
            board: BoardLine::AlreadyMigrated,
            skipped,
            delete_hint: false,
        }
    }

    #[test]
    fn an_empty_run_says_nothing_is_left() {
        let text = render(&report(Vec::new()));
        assert!(text.starts_with("Nothing left to migrate.\n"));
        assert!(text.contains("Pace channel: not set."));
    }

    #[test]
    fn a_failure_comes_first_and_skipped_lines_are_cut_with_a_count() {
        let skipped: Vec<String> = (0..400)
            .map(|i| format!("line number {i:04} is bad"))
            .collect();
        let mut failed = report(skipped);
        failed.failure = Some("the bot needs View Channel".to_string());
        let text = render(&failed);
        assert!(text.starts_with("Migration failed: the bot needs View Channel\n"));
        assert!(text.chars().count() <= MESSAGE_LIMIT);
        assert!(text.contains("... and "));
        assert!(text.ends_with("```"));
    }

    #[test]
    fn the_hint_follows_the_whitelist_state() {
        let mut shown = report(Vec::new());
        shown.delete_hint = true;
        assert!(
            render(&shown).contains(&format!("You can delete #{}.", LEGACY_RUNNER_NAMES_CHANNEL))
        );
    }
}
