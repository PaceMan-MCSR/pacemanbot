# Pace cards for 1.7

The renderer embeds assets at build time. Minecraft Regular and Bold by Jacob Debono (JDGraphics Fonts) come from `paceman-browser-source/public/fonts`. Split icons come from `paceman-ui/public/images`, including `credits.png` for Finish. Tower Start uses the original 1.7 bot portal emoji (1322180371298779200).

## Split backgrounds

![Example alerts with illustrative times](preview.png)

Tower Start keeps its original portal badge and uses a green stripe (#8BD450). The 16×16 oak leaf tile includes the classic Java 1.8.9 leaf texture, a foliage tint sampled at (76, 112) in its foliage map, and 20% darkening. Transparent gaps show dark green (#0F1F16).

End uses End Stone with 50% black. Finish uses a static frame of the End Portal effect. The block textures and portal effect come from Minecraft Java 1.20.1 except where noted above.

Each background is built once on first use. Cards copy the cached pixels before drawing their contents. The renderer crops the outer edges of 128px tiles to keep texture pixels square at 8× scale. Each split icon has 8px of padding and a 5px border.

## Delivery

The dispatcher renders once per event. ActiveRunsService can send a texture hash with the split. Embed authors use the immutable UserService PNG URL immediately. Cards load that face in the background, using a cached image when available. Older feeds trigger a background profile lookup by UUID. A first notification without cached data may omit the face. Failed refreshes keep the previous face. Missing attachment permissions or rendering failures select the legacy embed before sending. Never retry a failed send as an embed because that risks duplicate notifications.

Serenity 0.11 cannot represent the full Discord Components V2 response. The presentation module uses its HTTP client and reads only the required fields. Cleanup keeps the gallery attachment ID and edits the original message. The loopback HTTP test checks both requests without Discord credentials.

## Player head cache

This bot accepts only 1.7.10 runs for both WebSocket dispatch and warm-up.
Before connecting to Discord, the bot restores up to 2,048 saved faces.
Each record contains a UUID, texture hash and 8×8 RGB pixels. Restored faces
are ready to render immediately and eligible for a fresh profile check.
The bot batches disk updates for one second and atomically replaces
`faces-v1.json`. A sudden stop may lose the last batch. The snapshot stays
below 2 MiB. Leave room for a second copy during writes.

By default the bot writes to `.head-cache` in the working directory, under the 1.7.10 subdirectory. Set
`BOT_HEAD_CACHE_DIR` to a writable, persistent path outside disposable release
directories when deploying. Use a separate directory for each bot instance.
A missing or corrupt file starts a cold cache. Unavailable storage does
not block notifications.

Startup also fetches the active 1.7.10 roster from ARS in the background.
Override `BOT_ACTIVE_RUNS_URL` to point to an alternative live runs endpoint.
UserService receives up to 50 UUIDs per request. Pending profiles get two
rechecks five seconds apart. The bot reuses matching faces and downloads
at most two new ones concurrently during warm-up, leaving capacity for
live events. A first card can still lack a head if the player is new or
their image hasn't finished loading. No ARS restart is required.
