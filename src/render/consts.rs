pub const SIZE: (u32, u32) = (1200, 240);
pub const HEAD_SIZE: u32 = 168;
pub(super) const ACCENT_WIDTH: u32 = 14;
pub(super) const LEFT_PADDING: u32 = 48;
pub(super) const HEAD_GAP: u32 = 34;
pub(super) const TIME_GAP: u32 = 32;
pub(super) const TIME_MAX_WIDTH: u32 = 222;
pub(super) const TIME_FONT: f32 = 80.;
pub(super) const BODY_FONT: f32 = 60.;
pub(super) const TEXT_COLOR: u32 = 0xffffff;
pub(super) const SHADOW_DIVISOR: f32 = 10.0;
pub(super) const TITLE_BASELINE: u32 = 106;
pub(super) const SPLIT_BASELINE: u32 = 183;
pub(super) const BADGE_SIZE: u32 = 160;
pub(super) const BADGE_X: u32 = SIZE.0 - 50 - BADGE_SIZE;
pub(super) const BADGE_TEXT_END: u32 = BADGE_X - 60;

// Each pair is (background, accent).
pub(super) const NETHER: (u32, u32) = (0x401D29, 0xFF6178);
pub(super) const FORTRESS: (u32, u32) = (0x3D211D, 0xFF784A);
pub(super) const PORTAL: (u32, u32) = (0x14294B, 0x599FFF);
pub(super) const STRONGHOLD: (u32, u32) = (0x123528, 0x52DF97);
pub(super) const END: (u32, u32) = (0x2D1E49, 0xB788FF);
pub(super) const FINISH: (u32, u32) = (0x393313, 0xFFE365);
