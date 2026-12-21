# Pace cards for 1.7

The renderer embeds assets at build time. Minecraft Regular and Bold by Jacob Debono (JDGraphics Fonts) come from `paceman-browser-source/public/fonts`. Split icons come from `paceman-ui/public/images`, including `credits.png` for Finish. Tower Start uses the original 1.7 bot portal emoji (1322180371298779200).

The dispatcher renders once per event. A Mineatar cache miss starts a background refresh and leaves the current card without a face. Failed refreshes keep the previous face. Missing attachment permissions or rendering failures select the legacy embed before sending. Never retry a failed send as an embed because that risks duplicate notifications.

Serenity 0.11 cannot represent the full Discord Components V2 response. The presentation module uses its HTTP client and reads only the required fields. Cleanup keeps the gallery attachment ID and edits the original message. The loopback HTTP test checks both requests without Discord credentials.
