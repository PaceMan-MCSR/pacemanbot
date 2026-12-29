# pacemanbot

A Discord bot to query [paceman.gg](https://paceman.gg), ping pace-roles, and assign pace-roles to users.

## Usage (in your own Discord Server)

1. **Add the Bot**
   - Use [this link](https://discord.com/oauth2/authorize?client_id=1136700221603192873) to add the bot to your Discord server.

2. **Restrict Bot Commands to Admins**
   - Go to your server settings and open the `Integrations` tab.
   - Select `PaceManBot` and disable the `@everyone` option under `Role & Members`.
   - Add an `admin` role and enable it for PaceManBot in this tab.

3. **Create Channels**
   - Create a channel named `#pacemanbot` (pace pings will go here).
     - Give the `PaceManBot` role permissions to send, read, and mention roles in this channel.
     - **Already using PaceManBot?** If you added the bot before the pace card update, allow **Attach Files** for `PaceManBot` in this channel. Without it, the bot keeps using embeds and needs **Embed Links**. You don’t need to reinvite the bot or recreate roles.
   - For whitelist mode, create `#pacemanbot-runner-names` and give the bot **View Channel** and **Read Message History**. Keep the bot's runner list as the latest message.
   - For public mode, leave out that channel. Public servers receive pace alerts for live runners only, and finishes must be strictly under 10 minutes.

4. **Whitelist Runners**
   - Use the following command:
     ```
     /whitelist <action> <ign> [<first_structure> <second_structure> <blind> <eye_spy> <end_enter> <finish>]
     ```
     - `<action>`: `add_or_update` or `remove`
       - `add_or_update`: Adds or updates a runner's splits.
       - `remove`: Removes a runner.
     - All structure/split times are optional (except when removing).
     - Unspecified splits default to `0` (never pings for that split).
     - If `finish` is skipped, it won't be written in the splits.
     - **Examples:**
       - `/whitelist add_or_update Its_Saanvi 10 20 30 40 50`
       - `/whitelist add_or_update Its_Saanvi 10 20 30 40 50 60`
     - Omitting `finish` allows all finishes for that whitelisted runner. An empty whitelist allows no runners.
   - Deleting or renaming the whitelist channel away from `#pacemanbot-runner-names` switches the server to public mode. A failed lookup alone won't clear an active whitelist.

5. **Setup PB Roles**
   - Run `/setup_pb_roles` in any channel to set up valid PB roles to ping for these runners.
   - Pinging works rounded to the minute (e.g., sub 3:30 not possible).
   - Useful for servers with many runners and varied PBs.

6. **Setup Leaderboard (Optional)**
   - Create `#pacemanbot-runner-leaderboard` for a personal leaderboard.
   - Give `PaceManBot` permissions: `Read Messages` and `Manage Messages`.
   - Leaderboard updates automatically as completions come in.

7. **Configure Pace Roles**
   - In any channel, use:
     ```
     /setup_roles <split_name> <split_start> <split_end>
     ```
     - `split_name`: `first_structure`, `second_structure`, `blind`, `eye_spy`, `end_enter`
     - **Example:** `/setup_roles first_structure 3 5`
       - Sets up pace-roles for 'Sub 3', 'Sub 3:30', 'Sub 4', 'Sub 4:30', 'Sub 5'.
   - Use `/setup_default_roles` to set up all pace-roles for a typical sub 10 pace.

8. **Send Role Selection Message**
   - In your server's `#roles` channel, type `/send_message` to send a message with dropdowns for members to choose roles.
     - **NOTE:** If you set up roles again later, re-send this message.
     - Ensure the bot has `Send Messages` permission.

9. **Validate Configuration**
   - Run `/validate_config` after a configuration change to reload the settings from Discord.
   - Check the reported alert channel and mode. In whitelist mode, verify the runner count and list channel.

10. **Additional Notes**
    - Pace-roles for first structure are optional.
    - If not set up, no dropdown for first structure in `/send_message`.
    - Enjoy pace-pings from paceman.gg on your Discord server!

## Contributing
You may look at the contributor docs [here](https://github.com/paceman-mcsr/pacemanbot/blob/main/CONTRIBUTING.md).

## Thanks

- [Boyenn](https://github.com/dev-boyenn) for the initial implementation of the core with the Websockets backend.
- [Specnr](https://github.com/specnr) for the UI/UX stuff.
- [Nish](https://github.com/ohnishant) for time formatting help in the role selection message descriptors.
