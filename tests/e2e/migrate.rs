//! /migrate: moves what the automatic import could not, says what it did, and
//! never overwrites what the database already holds.

use rusqlite::{params, Connection};
use serde_json::json;

use crate::harness::{
    db::{self, wait_for_db},
    discord::{
        Fault, GuildSpec, BOT_ID, BOT_NAME, LEADERBOARD_CHANNEL, OWNER_ID, OWNER_NAME,
        PACE_CHANNEL, RUNNER_NAMES_CHANNEL,
    },
    fixture, from_tracker, live, string_option, subcommand, Ready, World, CONFIG_LOADED,
};

const CONFIG_FAILED: &str = "Failed to parse config for guild";
const WHITELIST: &str = "```\nalice:1/2/3/4/5\n```";
const BOARD: &str = "## Runner Leaderboard\n\n";
const RUNNER: &str = "e2eˍrunner";

/// Runs `/migrate` in #other-versions and returns the reply.
async fn migrate(world: &World) -> String {
    let token = world.discord.run_command("migrate_115", json!([]));
    world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn lines(reply: &str) -> Vec<String> {
    reply.lines().map(str::to_owned).collect()
}

/// The lines of `/whitelist list` (`name:splits`), after the header.
async fn whitelist(world: &World) -> Vec<String> {
    let token = world
        .discord
        .run_command("whitelist_115", subcommand("list", vec![]));
    let reply = world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    reply
        .lines()
        .filter(|l| l.contains(':'))
        .map(str::to_owned)
        .collect()
}

fn snowflake(id: &str) -> i64 {
    id.parse::<u64>().unwrap() as i64
}

/// Rows of one guild. The other guild of these tests is imported as usual.
fn guild_count(conn: &Connection, guild: i64) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM guilds WHERE guild_id = ?1",
        params![guild],
        |r| r.get(0),
    )
}

/// Discord GET requests for the messages of one channel.
fn gets_of(world: &World, channel: &str) -> usize {
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == "GET" && r.path == format!("/api/v10/channels/{channel}/messages"))
        .count()
}

/// A completion by the runner `RUNNER` at `igt` ms.
fn completion(igt: u64) -> serde_json::Value {
    let mut finish = from_tracker(fixture("1.15.2/06-completion.json"));
    let last = finish["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    last["igt"] = json!(igt);
    last["rta"] = json!(igt);
    finish
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_old_setup_is_migrated_once_and_survives_a_restart() {
    // MIG-01: the automatic import already moved the whitelist; /migrate reads
    // the board. A second run finds nothing left. Restarts keep the result.
    let mut world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST)
            .message(
                LEADERBOARD_CHANNEL,
                BOT_NAME,
                &format!("{BOARD}`9:00`\t\talice"),
            ),
    )
    .await;
    let pace = world.discord.channel_id(PACE_CHANNEL).unwrap();
    let reply = migrate(&world).await;
    let l = lines(&reply);
    assert_eq!(l[0], "Migration complete.", "{reply}");
    assert!(l.contains(&format!("Pace channel: <#{pace}>")), "{reply}");
    assert!(
        l.contains(&"Whitelist: already migrated.".to_owned()),
        "{reply}"
    );
    assert!(
        l.contains(&"Leaderboard: 1 times imported.".to_owned()),
        "{reply}"
    );
    assert!(l.contains(
        &"You can delete #pacemanbot-runner-names-115. The bot no longer uses it.".to_owned()
    ));

    let again = lines(&migrate(&world).await);
    assert_eq!(again[0], "Nothing left to migrate.");

    let db = world.bot.db_path();
    let guild = snowflake(world.discord.guild_id());
    world.stop_and_save().await;
    let board = db::read(&db, |c| {
        let mut stmt = c.prepare("SELECT runner, time_ms FROM leaderboard WHERE guild_id = ?1")?;
        let rows = stmt.query_map(params![guild], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
    .unwrap();
    assert_eq!(board, [("alice".to_owned(), 540_000)]);

    world.start_bot().await;
    assert_eq!(whitelist(&world).await, ["alice:1/2/3/4/5"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_line_imports_the_rest_and_stays_private() {
    // MIG-02: the automatic import fails on the bad line and posts nothing;
    // /migrate imports the readable runners, lists the bad line and keeps
    // the server private.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\nbad line\n```"),
    )
    .guild(GuildSpec::public().roles(&["*115F2:0"]))
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;
    let reply = migrate(&world).await;
    let l = lines(&reply);
    assert_eq!(l[0], "Migration complete.", "{reply}");
    assert!(
        l.contains(&"Whitelist: 1 runners imported.".to_owned()),
        "{reply}"
    );
    let skipped = l
        .iter()
        .position(|x| x == "Skipped lines that could not be read:")
        .unwrap_or_else(|| panic!("{reply}"));
    assert!(l[skipped..].iter().any(|x| x == "bad line"), "{reply}");

    let mut unlisted = live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "unlisted_runner",
    );
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

/// A failed fetch in the automatic import and in the first /migrate: nothing
/// is stored and the server is never public; the third fetch succeeds.
async fn a_failed_fetch_changes_nothing(status: u16, code: u64, cause: &str) {
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST),
    )
    .guild(GuildSpec::public().roles(&["*115F2:0"]))
    .setup(move |discord, _| {
        discord.fail(Fault::new("GET", "/channels/*/messages", status, code).nth(1));
        discord.fail(Fault::new("GET", "/channels/*/messages", status, code).nth(2));
    })
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;

    let reply = migrate(&world).await;
    assert!(reply.starts_with("Migration failed: "), "{reply}");
    assert!(reply.contains(cause), "{reply}");
    let db = world.bot.db_path();
    let guild = snowflake(world.discord.guild_id());
    assert_eq!(db::read(&db, |c| guild_count(c, guild)).unwrap(), 0);

    // Never public: the second guild shows the pace was dispatched.
    let mut unlisted = live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "unlisted_runner",
    );
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());

    // The fault is gone for the third request.
    let reply = migrate(&world).await;
    assert_eq!(lines(&reply)[0], "Migration complete.", "{reply}");
    assert_eq!(whitelist(&world).await, ["alice:1/2/3/4/5"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_403_on_the_whitelist_message_names_the_permissions() {
    // MIG-03: 403 names the permissions the bot needs in the channel.
    a_failed_fetch_changes_nothing(403, 50001, "View Channel and Read Message History in <#").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_500_on_the_whitelist_message_is_reported_and_retried() {
    // MIG-04.
    a_failed_fetch_changes_nothing(500, 0, "").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_user_written_message_is_reported_and_changes_nothing() {
    // MIG-05: Discord hides a user's message content from the bot. The guild
    // starts private with no runners, and /migrate explains why.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"]).message(
        RUNNER_NAMES_CHANNEL,
        OWNER_NAME,
        "e2e_runner:1/1/1/1/1",
    ))
    .await;
    let reply = migrate(&world).await;
    assert!(reply.starts_with("Migration failed: "), "{reply}");
    let token = world
        .discord
        .run_command("whitelist_115", subcommand("list", vec![]));
    let list = world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(list, "Whitelist is on. 0 runners.");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_with_bad_lines_is_imported_then_edited_without_a_fetch() {
    // MIG-06: /migrate keeps the readable board times and lists the others;
    // the next finish edits the board without reading the channel again.
    // A board is kept by whitelist servers only, so the runner is listed.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\ne2e_runner:1/1/1/1/1\n```")
            .message(
                LEADERBOARD_CHANNEL,
                BOT_NAME,
                &format!("{BOARD}`9:00`\t\talice\nnot a line\n`7:00`\t\tbob"),
            ),
    )
    .await;
    let reply = migrate(&world).await;
    let l = lines(&reply);
    assert!(
        l.contains(&"Leaderboard: 2 times imported.".to_owned()),
        "{reply}"
    );
    assert!(l.iter().any(|x| x == "not a line"), "{reply}");

    let channel = world.discord.channel_id(LEADERBOARD_CHANNEL).unwrap();
    let gets = gets_of(&world, &channel);
    world.paceman.send(&completion(500_000));
    world.wait_for_log("Updated leaderboard", 1).await;
    assert_eq!(gets_of(&world, &channel), gets);
    let board = world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        board,
        format!("{BOARD}`7:00`\t\tbob\n`8:20`\t\t{RUNNER}\n`9:00`\t\talice")
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_run_does_not_undo_what_the_admin_chose() {
    // MIG-07: a removed runner stays removed, a chosen pace channel stays, and
    // an unset leaderboard stays unset.
    let mut world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\nbob:1/2/3/4/5\n```")
            .channel("elsewhere")
            .message(
                LEADERBOARD_CHANNEL,
                BOT_NAME,
                &format!("{BOARD}`9:00`\t\talice"),
            ),
    )
    .start()
    .await;
    assert_eq!(
        migrate(&world).await.lines().next(),
        Some("Migration complete.")
    );

    let token = world.discord.run_command(
        "whitelist_115",
        subcommand("remove", vec![string_option("ign", "alice")]),
    );
    world.discord.reply(&token, &|| world.report()).await;
    let token = world.discord.run_command_as(
        OWNER_ID,
        "elsewhere",
        "pace_channel_115",
        subcommand("set", vec![]),
    );
    world.discord.reply(&token, &|| world.report()).await;
    let token = world
        .discord
        .run_command("lb_channel_115", subcommand("unset", vec![]));
    world.discord.reply(&token, &|| world.report()).await;

    let reply = migrate(&world).await;
    assert_eq!(lines(&reply)[0], "Nothing left to migrate.", "{reply}");
    assert_eq!(whitelist(&world).await, ["bob:1/2/3/4/5"]);
    let db = world.bot.db_path();
    let guild = snowflake(world.discord.guild_id());
    world.stop_and_save().await;
    let (pace, lb) = db::read(&db, |c| {
        c.query_row(
            "SELECT pace_channel, lb_channel FROM guilds WHERE guild_id = ?1",
            params![guild],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
        )
    })
    .unwrap();
    assert_eq!(
        pace,
        snowflake(&world.discord.channel_id("elsewhere").unwrap())
    );
    assert_eq!(lb, None);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn runners_already_in_the_database_keep_their_splits() {
    // MIG-08: /migrate adds only the missing runners; the stored splits win.
    let mut world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\ne2e_runner:1/1/1/1/1\n```"),
    )
    .await;
    let db = world.bot.db_path();
    let guild = snowflake(world.discord.guild_id());
    wait_for_db(&world, &db, "the import to be stored", |c| {
        Ok(c.query_row(
            "SELECT 1 FROM players WHERE guild_id = ?1 AND runner = 'e2e_runner'",
            params![guild],
            |_| Ok(()),
        )
        .ok())
    })
    .await;
    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.wait_for_log("Database is up to date.", 1).await;
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute("DELETE FROM players WHERE runner = 'alice'", [])
            .unwrap();
        conn.execute(
            "UPDATE players SET blind = 7 WHERE runner = 'e2e_runner'",
            [],
        )
        .unwrap();
        conn.execute("UPDATE guilds SET whitelist_migrated = 0", [])
            .unwrap();
    }
    world.start_bot().await;

    let reply = migrate(&world).await;
    assert!(
        lines(&reply).contains(&"Whitelist: 1 runners imported.".to_owned()),
        "{reply}"
    );
    world.stop_and_save().await;
    let (alice, runner) = db::read(&db, |c| {
        let row = |name: &str| {
            c.query_row(
                "SELECT enter_nether, blind FROM players WHERE guild_id = ?1 AND runner = ?2",
                params![guild, name],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
        };
        Ok((row("alice")?, row("e2e_runner")?))
    })
    .unwrap();
    assert_eq!(alice, (1, 3));
    assert_eq!(runner, (1, 7));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn old_channels_created_after_the_first_start_are_picked_up() {
    // MIG-09: the pace channel and the whitelist message appear after the bot
    // started; /migrate finds them.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .without_pace_channel()
            .channel("general"),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.discord.create_channel(PACE_CHANNEL);
    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    world
        .discord
        .post_message(BOT_ID, RUNNER_NAMES_CHANNEL, WHITELIST);

    let token = world
        .discord
        .run_command_as(OWNER_ID, "general", "migrate_115", json!([]));
    let reply = world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    let l = lines(&reply);
    let pace = world.discord.channel_id(PACE_CHANNEL).unwrap();
    assert!(l.contains(&format!("Pace channel: <#{pace}>")), "{reply}");
    assert!(
        l.contains(&"Whitelist: 1 runners imported.".to_owned()),
        "{reply}"
    );
    assert!(l.contains(
        &"You can delete #pacemanbot-runner-names-115. The bot no longer uses it.".to_owned()
    ));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_no_old_channels_says_what_is_missing() {
    // MIG-10: nothing to import; the reply says what to run and what is missing.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .without_pace_channel()
            .channel("general"),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    let token = world
        .discord
        .run_command_as(OWNER_ID, "general", "migrate_115", json!([]));
    let reply = world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    let l = lines(&reply);
    assert!(
        l.contains(
            &"Pace channel: not set. Run /pace_channel_115 set in the channel that should get paces."
                .to_owned()
        ),
        "{reply}"
    );
    assert!(
        l.contains(&"Whitelist: no #pacemanbot-runner-names-115 channel found, so paces of every live runner are sent.".to_owned()),
        "{reply}"
    );
    assert!(
        l.contains(&"Leaderboard: no #pacemanbot-runner-leaderboard-115 channel found.".to_owned()),
        "{reply}"
    );
    world.assert_discord_contract();
}
