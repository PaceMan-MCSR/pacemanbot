use std::time::Duration;

pub const SPECIAL_UNDERSCORE: &'static str = "ˍ";
pub const MC_HEAD_URL_PREFIX: &'static str = "https://api.mineatar.io/face/";
pub const TWITCH_LINK_PREFIX: &'static str = "https://twitch.tv/";
pub const LIVE_INDICATOR: &'static str = "🔴";
pub const OFFLINE_INDICATOR: &'static str = "⚪";
pub const CREDITS_EMOJI: &'static str = "<:credits:1322180477582446604>";
pub const OFFLINE_EMOJI: &'static str = "<:offline:1322180578681946184>";

pub(super) const MAX_DOWNLOADS: usize = 4;
pub(super) const HEAD_TIMEOUT: Duration = Duration::from_secs(4);
pub(super) const RETRY_DELAY: Duration = Duration::from_secs(60);
pub(super) const HEAD_LIFETIME: Duration = Duration::from_secs(3600);
pub(super) const CACHE_CAPACITY: usize = 2048;
pub(super) const MAX_HEAD_BYTES: usize = 256 * 1024;
pub(super) const MAX_HEAD_SIDE: u32 = 512;
// A 512x512 RGBA16 buffer uses 2 MiB. Allow room for PNG decoding.
pub(super) const DECODE_BUDGET: u64 = 8 * 1024 * 1024;
