# pacemanbot

A Discord bot to query [paceman.gg](https://paceman.gg), ping pace-roles, and assign pace-roles to users.

## Usage (in your own Discord Server)

1. **Add the Bot**
   - Use [this link](https://discord.com/oauth2/authorize?client_id=1321540208377991259) to add the bot to your Discord server.

2. **Restrict Bot Commands to Admins**
   - Go to your server settings and open the `Integrations` tab.
   - Select `PaceManBot1.15` and disable the `@everyone` option under `Role & Members`.
   - Add an `admin` role and enable it for PaceManBot1.15 in this tab.

3. **Choose the Channels**
   - Run `/pace_channel_115 set` in the channel where pace pings should go. Any text channel works, but not a thread.
     - Give the `PaceManBot1.15` role permissions to send, read, and mention roles in this channel.
     - **Already using PaceManBot1.15?** If you added the bot before the pace card update, allow **Attach Files** for `PaceManBot1.15` in this channel. Without it, the bot keeps using embeds and needs **Embed Links**. You don’t need to reinvite the bot or recreate roles.
   - Running `/pace_channel_115 set` in another channel moves the pings there.
   - If no channel is set yet, creating a text channel named `#other-versions` sets it too.
   - `/validate_config_115` tells you which channel the paces go to, or what to run if none is set.

4. **Whitelist Runners**
   - The whitelist is stored by the bot, so it needs no channel. Use these commands:
     - `/whitelist_115 add_or_update ign:<name> [enter_nether enter_fortress blind eye_spy end_enter finish]`: adds a runner or updates its splits. Adding a runner turns the whitelist on.
     - `/whitelist_115 remove ign:<name>`: removes a runner. The name is not case-sensitive.
     - `/whitelist_115 list`: shows whether the whitelist is on or off, and every runner with its splits.
     - `/whitelist_115 enable`: only whitelisted runners get pings in this server.
     - `/whitelist_115 disable`: paces of every live runner are sent. The runners stay stored.
   - `/whitelist_uuid_115` works like `/whitelist_115`, but takes the runner's UUID (with hyphens) instead of the name.
   - Splits that are not given default to `0` (never pings for that split). If `finish` is skipped, it is not written in the splits.
   - **Examples:**
     - `/whitelist_115 add_or_update ign:Its_Saanvi enter_nether:10 enter_fortress:20 blind:30 eye_spy:40 end_enter:50`
     - `/whitelist_115 add_or_update ign:Its_Saanvi enter_nether:10 enter_fortress:20 blind:30 eye_spy:40 end_enter:50 finish:60`
   - Removing the last runner leaves the whitelist on, so nobody is pinged until a runner is added or the whitelist is disabled.
   - With the whitelist off, paces of every live runner are sent, and finishes of 15 minutes or more are not.

5. **Setup PB Roles**
   - Run `/setup_pb_roles_115` in any channel to set up valid PB roles to ping for these runners.
   - Pinging works rounded to the minute (e.g., sub 3:30 enter nether not possible).
   - Useful for servers with many runners and varied PBs.
   - With the whitelist off, PB roles never ping.

6. **Setup Leaderboard (Optional)**
   - Run `/lb_channel_115 set` in the channel that should show the leaderboard. Running it in another channel moves the board there with the next finish.
   - Run `/lb_channel_115 unset` to stop showing it.
   - Give `PaceManBot1.15` permissions: `Read Messages` and `Manage Messages`.
   - The leaderboard is kept for runners on the whitelist while the whitelist is on. It updates automatically as completions come in.

7. **Configure Pace Roles**
   - In any channel, use:
     ```
     /setup_roles_115 <split_name> <split_start> <split_end>
     ```
     - `split_name`: `enter_nether`, `enter_fortress`, `blind`, `eye_spy`, `end_enter`
     - **Example:** `/setup_roles_115 enter_nether 3 5`
       - Sets up pace-roles for 'Sub 3', 'Sub 3:30', 'Sub 4', 'Sub 4:30', 'Sub 5'.

8. **Send Role Selection Message**
   - In your server's `#roles` channel, type `/send_message_115` to send a message with dropdowns for members to choose roles.
     - **NOTE:** If you set up roles again later, re-send this message.
     - Ensure the bot has `Send Messages` permission.

9. **Validate Configuration**
   - Use `/validate_config_115` to check if your setup is correct (basic checks only).
   - It names a pace role the bot cannot read. Such a role is skipped, and the other roles keep pinging.
   - Recommended after any configuration change.

10. **Upgrading an Existing Server**
    - Servers set up with the old channels (`#other-versions`, `#pacemanbot-runner-names-115`, `#pacemanbot-runner-leaderboard-115`) keep working after the update. The bot reads them once, when it first starts with the new version, and stores what it reads.
    - Run `/migrate_115` in any channel to finish the move, or to retry it. It says what it moved:
      - the pace channel, if none is set yet;
      - the whitelist, if the old runner list was not imported yet. Its runners are added to the whitelist, which is turned on. Runners already stored keep their splits;
      - the leaderboard, with the faster time kept for each runner.
    - Lines that cannot be read are skipped and listed in the reply. A runner list the bot cannot read (for example, one an admin wrote, which Discord hides from the bot) cannot be moved this way. Add those runners with `/whitelist_115 add_or_update` instead.
    - Running `/migrate_115` again is safe. It never brings back a runner you removed, and it never changes a channel you chose.
    - Once the reply says you can delete `#pacemanbot-runner-names-115`, delete it. The bot no longer reads it.

11. **Database**
    - The bot keeps the whitelist, the channel choices and the leaderboard in one SQLite file. By default it is `pacemanbot-1.15.db`, in the directory the bot runs from. Set `BOT_DB_PATH` to put it somewhere else.
    - Give every bot instance its own database file. Two bots must not share one, and bots of different versions must never share one.
    - If the bot cannot save, it writes a copy of its data to a file named `pacemanbot-1.15.db.recovery-<time>.db` and logs where it is. To restore it:
      1. Stop the bot.
      2. Copy the recovery file over the database file (the path in the log after `Copy it over`).
      3. Start the bot.
    - If the bot stops at start with `Database unavailable`, it has left the file untouched. Fix the path or the file's permissions and start it again.

12. **Additional Notes**
    - Enjoy pace-pings from paceman.gg on your Discord server!


## Issues

Report issues [here](https://github.com/paceman-mcsr/pacemanbot/issues).

## Contributing
You may look at the contributor docs [here](https://github.com/paceman-mcsr/pacemanbot/blob/main/CONTRIBUTING.md).


## Thanks

- [Boyenn](https://github.com/dev-boyenn) for the initial implementation of the core with the Websockets backend.
- [Specnr](https://github.com/specnr) for the UI/UX stuff.
- [Nish](https://github.com/ohnishant) for time formatting help in the role selection message descriptors.
