use std::time::Duration;

pub const SPECIAL_UNDERSCORE: &'static str = "ˍ";
pub const STATS_URL_PREFIX: &'static str = "https://paceman.gg/stats/run/";
pub const MC_HEAD_URL_PREFIX: &'static str = "https://api.mineatar.io/face/";
pub const TWITCH_LINK_PREFIX: &'static str = "https://twitch.tv/";
pub const LIVE_INDICATOR: &'static str = "🔴";
pub const OFFLINE_INDICATOR: &'static str = "⚪";
pub const PEARL_EMOJI: &'static str = "<:pearl:1306295843766403133>";
pub const ROD_EMOJI: &'static str = "<:blazerod:1306297336070406196>";
pub const CREDITS_EMOJI: &'static str = "<:credits:1306295962578321471>";
pub const OFFLINE_EMOJI: &'static str = "<:offline:1306296099312631858>";

pub(super) const MAX_DOWNLOADS: usize = 4;
pub(super) const HEAD_TIMEOUT: Duration = Duration::from_secs(4);
pub(super) const RETRY_DELAY: Duration = Duration::from_secs(60);
pub(super) const HEAD_LIFETIME: Duration = Duration::from_secs(3600);
pub(super) const CACHE_CAPACITY: usize = 2048;
pub(super) const MAX_HEAD_BYTES: usize = 256 * 1024;
pub(super) const MAX_HEAD_SIDE: u32 = 512;
// A 512x512 RGBA16 buffer uses 2 MiB. Allow room for PNG decoding.
pub(super) const DECODE_BUDGET: u64 = 8 * 1024 * 1024;
