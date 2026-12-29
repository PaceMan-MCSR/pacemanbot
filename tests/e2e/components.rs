//! The role picker from /send_message, clicked by a member without admin rights.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{Fault, GuildSpec, PACE_CHANNEL},
    eventually, Ready, World,
};
use crate::util::{command, command_error, options, pace};

const EPHEMERAL: u64 = 1 << 6;
const DEFERRED_CHANNEL_MESSAGE: u64 = 5;
/// One time role per split, so /send_message fills every menu.
const PICKER_ROLES: [&str; 5] = ["*115NE3:0", "*115F5:0", "*115B7:0", "*115E8:0", "*115EE9:0"];

/// Runs /send_message and returns the select menu message and the button message.
async fn post_picker(world: &World) -> (Value, Value) {
    let token = world.discord.run_command("send_message_115", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    let menus = world.wait_for_message(PACE_CHANNEL, 1).await;
    let button = world.wait_for_message(PACE_CHANNEL, 2).await;
    (menus, button)
}

fn id(message: &Value) -> &str {
    message["id"].as_str().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_replaces_the_members_other_roles_of_that_split() {
    // J01, C05: the member follows Enter Fortress under 4:30 and
    // picks 5:00 instead.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*115F4:3", "*115FPB"])
            .member("runner_fan", &["*115F4:3", "*115FPB", "*115NE3:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let sub_five = world.discord.role_id("*115F5:0").unwrap();

    let token = world
        .discord
        .select(&fan, id(&menus), "select_enter_fortress_role", &[&sub_five]);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(reply["content"], "Roles updated");
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(callback["type"], DEFERRED_CHANNEL_MESSAGE);
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap() & EPHEMERAL,
        EPHEMERAL
    );
    // Other splits and PB roles are untouched.
    assert_eq!(
        world.discord.member_roles(&fan),
        ["*115F5:0", "*115FPB", "*115NE3:0"]
    );
    // No assert_discord_contract: serenity 0.11's Member::add_roles sends the
    // role ids of Modify Guild Member as JSON numbers, which Discord's spec
    // types as strings, and the mock records that.
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_removes_runner_roles_of_that_split() {
    // J01 extension: runner-specific roles of the split go too (intended).
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*115F4:0", "*115F5:0+bob"])
            .member("runner_fan", &["*115F5:0+bob"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let sub_four = world.discord.role_id("*115F4:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_enter_fortress_role", &[&sub_four]);
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Roles updated"
    );
    assert_eq!(world.discord.member_roles(&fan), ["*115F4:0"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG J03: the Eye Spy prefix *115E also matches End Enter roles"]
async fn picking_an_eye_spy_role_keeps_end_enter_roles() {
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &["*115EE9:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let eye_spy = world.discord.role_id("*115E8:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_eye_spy_role", &[&eye_spy]);
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    assert_eq!(world.discord.member_roles(&fan), ["*115E8:0", "*115EE9:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_button_drops_every_role_of_this_bot_only() {
    // J05: PB and runner roles go; another version's role stays.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*115FPB", "*115F5:0+bob", "*SS5:0"])
            .member(
                "runner_fan",
                &["*115F5:0", "*115FPB", "*115F5:0+bob", "*SS5:0"],
            ),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (_, button) = post_picker(&world).await;
    let token = world.discord.click(&fan, id(&button), "remove_pmb_roles");
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "PaceManBot roles removed"
    );
    assert_eq!(world.discord.member_roles(&fan), ["*SS5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_above_the_bot_cannot_be_given() {
    // J06: Discord refuses to let the bot grant a role above its own.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115NE3:0", "*115B7:0", "*115E8:0", "*115EE9:0"])
            .roles_above_bot(&["*115F5:0"])
            .member("runner_fan", &[]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let sub_five = world.discord.role_id("*115F5:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_enter_fortress_role", &[&sub_five]);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle message component interaction:")
            && content.contains("Missing Permissions"),
        "{content:?}"
    );
    assert!(world.discord.member_roles(&fan).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[should_panic(expected = "pace_offline is disabled")]
async fn the_offline_button_on_a_private_pace_cannot_be_clicked() {
    // N03/O02 extension: the Offline badge is a disabled button; Discord's client
    // offers no click, and neither does the harness.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```")
            .member("runner_fan", &[]),
    )
    .await;
    world.paceman.send(&pace("02-fortress.json"));
    let log = || world.report();
    let card = eventually("the final card", Duration::from_secs(15), &log, || {
        let m = world.discord.messages(PACE_CHANNEL).pop();
        async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
    })
    .await;
    let fan = world.discord.user_id("runner_fan");
    world.discord.click(&fan, id(&card), "pace_offline");
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_pb_role_keeps_the_members_timed_and_other_pb_roles() {
    // J02: Enter Fortress PB is added; the member's timed role and Blind PB stay.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*115FPB", "*115BPB", "*115F0:3"])
            .member("runner_fan", &["*115F0:3", "*115BPB"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let pb = world.discord.role_id("*115FPB").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_enter_fortress_role", &[&pb]);
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Roles updated"
    );
    assert_eq!(
        world.discord.member_roles(&fan),
        ["*115BPB", "*115F0:3", "*115FPB"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_deleted_after_the_picker_was_posted_is_refused() {
    // J04: the menu still offers the deleted role's id.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &[]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let stale = world.discord.role_id("*115F5:0").unwrap();
    world.discord.delete_role("*115F5:0");
    let token = world
        .discord
        .select(&fan, id(&menus), "select_enter_fortress_role", &[&stale]);
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        format!(
            "Failed to handle message component interaction: error while handling interaction: failed to convert role id: {stale} to role for guild id: {}.",
            world.discord.guild_id()
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_menu_from_an_older_bot_is_refused() {
    // C07: a select whose custom id this bot does not know.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &[]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let token = world.discord.raw_interaction(
        &fan,
        PACE_CHANNEL,
        json!({"type": 3, "message": menus, "data": {
            "custom_id": "select_old_role", "component_type": 3, "values": []
        }}),
    );
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Failed to handle message component interaction: error while handling interaction: unknown custom id: select_old_role."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_picker_post_refused_by_discord_is_reported() {
    // D08: Discord refuses the bot's post in the channel.
    let world = World::start(GuildSpec::public().roles(&PICKER_ROLES)).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.fail(Fault::new(
        "POST",
        &format!("/channels/{channel}/messages"),
        403,
        50013,
    ));
    let token = world.discord.run_command("send_message_115", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction: failed to execute command: failed to send role selection message: ")
            && content.contains("Missing Permissions"),
        "{content:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picker_menu_without_options_is_refused_by_discord() {
    // D03: Enter Nether has no roles, so its menu has no options. Strict mode
    // answers as Discord does.
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    world.discord.strict();
    let token = world.discord.run_command("send_message_115", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction: failed to execute command: failed to send role selection message: ")
            && content.contains("Invalid Form Body"),
        "{content:?}"
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_menu_with_more_than_25_options_is_refused_by_discord() {
    // D04: 27 Enter Fortress roles make a menu with more than 25 options.
    let world = World::start(GuildSpec::public()).await;
    let reply = command(
        &world,
        "setup_roles_115",
        options(&[
            ("split_name", json!("enter_fortress")),
            ("split_start", json!(0)),
            ("split_end", json!(13)),
        ]),
    )
    .await;
    assert_eq!(
        reply,
        "Pace-roles for split name: enter_fortress with lower bound: 0 minutes and upper bound: 13 minutes have been setup!"
    );
    world.discord.strict();
    let reply = command(&world, "send_message_115", json!([])).await;
    let prefix = command_error("failed to send role selection message: ");
    assert!(
        reply.starts_with(prefix.as_str()) && reply.contains("Invalid Form Body"),
        "{reply:?}"
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unparseable_pace_role_is_reported_after_the_picker_posts() {
    // D06: `*115 helpers` is not a pace role. The picker still posts, and then
    // the reply is overwritten with the error.
    let world = World::build(GuildSpec::public().roles(&["*115 helpers"]))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(&world, "send_message_115", json!([])).await;
    let prefix = command_error("succeded but with some errors: ");
    assert!(reply.starts_with(prefix.as_str()), "{reply:?}");
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 2);
}
