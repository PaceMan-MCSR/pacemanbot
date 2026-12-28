# Pace cards for 1.16

The renderer embeds assets at build time. Minecraft Regular and Bold by Jacob Debono (JDGraphics Fonts) come from `paceman-browser-source/public/fonts`. Split icons come from `paceman-ui/public/images`, including `credits.png` for Finish. The 16×16 rod and pearl textures come from Minecraft Java 1.20.1 and use 8× nearest-neighbor scaling.

The dispatcher renders once per event. ActiveRunsService can send a texture hash with the split. Embed authors use the immutable UserService PNG URL immediately. Cards load that face in the background, using a cached image when available. Older feeds trigger a background profile lookup by UUID. A first notification without cached data may omit the face. Failed refreshes keep the previous face. Missing attachment permissions or rendering failures select the legacy embed before sending. Never retry a failed send as an embed because that risks duplicate notifications.

Serenity 0.11 cannot represent the full Discord Components V2 response. The presentation module uses its HTTP client and reads only the required fields. Cleanup keeps the gallery attachment ID and edits the original message. The loopback HTTP test checks both requests without Discord credentials.
