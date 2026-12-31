# Pace cards for 1.16

The renderer embeds assets at build time. Minecraft Regular and Bold by Jacob Debono (JDGraphics Fonts) come from `paceman-browser-source/public/fonts`. Split icons come from `paceman-ui/public/images`, including `credits.png` for Finish. The 16×16 rod and pearl textures come from Minecraft Java 1.20.1 and use 8× nearest-neighbor scaling.

## Split backgrounds

![Six example cards with illustrative times and inventory counts](preview.png)

The embedded block textures come from Minecraft Java 1.20.1. Each stage caches its background on first use. A card copies those pixels before drawing the accent, player, bold split label and inventory or framed badge. The 5px frame and dark fill match the inventory slots, with 8px of padding around the badge.

| Split | Background | Black overlay |
| --- | --- | --- |
| Bastion | Gilded Blackstone and Blackstone | None |
| Fortress | Nether Bricks and Cracked Nether Bricks | None |
| First Portal | First frame of the Nether Portal texture | 20% |
| Stronghold | Mossy Stone Bricks and Stone Bricks | 12% |
| End | End Stone | 50% |
| Finish | Static End Portal effect | None |

Bastion uses ten 120px blocks across. The other tiled backgrounds use 128px blocks at 8× scale, cropped symmetrically. Paired textures alternate in both directions. Finish uses a pre-rendered 1200×240 still based on the game's End sky and End Portal textures and 15-layer shader. No game installation is needed at runtime.

## Delivery

The dispatcher renders once per event. ActiveRunsService can send a texture hash with the split. Embed authors use the immutable UserService PNG URL immediately. Cards load that face in the background, using a cached image when available. Older feeds trigger a background profile lookup by UUID. A first notification without cached data may omit the face. Failed refreshes keep the previous face. Missing attachment permissions or rendering failures select the legacy embed before sending. Never retry a failed send as an embed because that risks duplicate notifications.

Serenity 0.11 cannot represent the full Discord Components V2 response. The presentation module uses its HTTP client and reads only the required fields. Cleanup keeps the gallery attachment ID and edits the original message. The loopback HTTP test checks both requests without Discord credentials.

## Player head cache

Before connecting to Discord, the bot restores up to 2,048 saved faces.
Each record contains a UUID, texture hash and 8×8 RGB pixels. Restored faces
are ready to render immediately and eligible for a fresh profile check.
The bot batches disk updates for one second and atomically replaces
`faces-v1.json`. A sudden stop may lose the last batch. The snapshot stays
below 2 MiB. Leave room for a second copy during writes.

By default the bot writes to `.head-cache` in the working directory. Set
`BOT_HEAD_CACHE_DIR` to a writable, persistent path outside disposable release
directories when deploying. Use a separate directory for each bot instance.
A missing or corrupt file starts a cold cache. Unavailable storage does
not block notifications.

Startup also fetches the active 1.16.1 roster from ARS in the background.
Override `BOT_ACTIVE_RUNS_URL` to point to an alternative live runs endpoint.
UserService receives up to 50 UUIDs per request. Pending profiles get two
rechecks five seconds apart. The bot reuses matching faces and downloads
at most two new ones concurrently during warm-up, leaving capacity for
live events. A first card can still lack a head if the player is new or
their image hasn't finished loading. No ARS restart is required.
