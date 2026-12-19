# Pace card assets

The renderer embeds existing files at build time. It needs no asset directory at runtime.

- The split icons are from PaceMan's `paceman-ui/public/images`. Finish uses `credits.png`. Tower Start has no dedicated icon yet, so its right side stays clear.
- `blaze_rod.png` and `ender_pearl.png` are native 16×16 item textures from the local Minecraft Java 1.20.1 client. The renderer centers the visible pixels and uses 8× nearest-neighbor scaling.
- Minecraft Regular and Bold by Jacob Debono (JDGraphics Fonts) are the existing OTF files from `paceman-browser-source/public/fonts`.
- Player faces come from the bot's existing Mineatar URL. An empty cache leaves the face off the current card and starts a background fetch for future events. There is no invented fallback art.

## Offline checks

Run `cargo test --locked --release --all-targets` for the loopback HTTP and rendering tests. Run `cargo run --locked --release --example pace_cards` for sample layouts in `target/pace-cards/` and a local rendering benchmark. Pass `-- path/to/feinberg-face.png` to the preview command to display an existing face on Feinberg’s cards.

## Private Discord check

The `discord_card` example is separate from the live bot. It reads `BOT_TOKEN` from the process environment only. Use an isolated test bot with access to the intended test channel, including Send Messages, Attach Files and access to the Twitch emoji. This command posts one test message without mentions and edits it after five seconds.

```text
cargo run --locked --release --example discord_card -- --send-to TEST_CHANNEL_ID
```

Optionally supply an existing Feinberg face PNG after the channel ID. Append `--all` to post all six 1.16 cards in order. Add `--no-estimates` to show split icons in place of inventory counts. Each pace clears temporary metadata after five seconds. Finish has no temporary metadata or edit. The default remains one Stronghold card.

The test uses [Feinberg's 9:55 run](https://paceman.gg/stats/run/338296/) with illustrative inventory counts. Series timestamps replay the split intervals relative to the time of the test. Production uses each event's actual timestamp. Check desktop and mobile for relative time first, then Splits (the world ID), Stats (the player nickname), and the Watch Live button.

The card uses Discord Components V2. Its temporary text and mentions use a Text Display. The gallery and Section survive cleanup without reuploading the file. Serenity 0.11 does not model Section children, so card sends and edits use its HTTP client with a limited response model. Verify notification previews and gateway logs on a test bot before deployment.

This single-channel check bypasses gateway traffic, permission cache checks, role selection and leaderboard updates. The real dispatcher retains the old embed when it cannot confirm Attach Files from cache. A failed upload does not trigger a second send.
