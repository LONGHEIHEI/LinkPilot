//! Shell layout constants (logical pixels) and QR token values.

/// Shell layout tokens (logical pixels).
pub(crate) const TITLE_BAR_HEIGHT: f32 = 38.0;
pub(crate) const TITLE_BAR_BUTTON: f32 = 30.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 214.0;
pub(crate) const SIDEBAR_COMPACT_WIDTH: f32 = 58.0;
pub(crate) const SIDEBAR_PADDING: f32 = 8.0;
pub(crate) const CONTENT_PADDING: f32 = 22.0;
pub(crate) const CONTENT_GAP: f32 = 14.0;
pub(crate) const PAGE_HEADER_TITLE: f32 = 28.0;
pub(crate) const STAT_VALUE_SIZE: f32 = 24.0;
pub(crate) const KV_LABEL_WIDTH: f32 = 190.0;
pub(crate) const OVERVIEW_TWO_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const OVERVIEW_SLIDER_TWO_COL_WIDTH: f32 = 112.0;
pub(crate) const OVERVIEW_SLIDER_SINGLE_COL_WIDTH: f32 = 180.0;
pub(crate) const OVERVIEW_HERO_PADDING: f32 = 16.0;
pub(crate) const OVERVIEW_HERO_GAP: f32 = 12.0;
pub(crate) const OVERVIEW_ENGINE_BUTTON_WIDTH: f32 = 44.0;
pub(crate) const OVERVIEW_SPEED_VALUE_SIZE: f32 = 30.0;
pub(crate) const NOTICE_RADIUS: f32 = 6.0;
pub(crate) const GROUP_PADDING: f32 = 14.0;
pub(crate) const CONTROL_HEIGHT: f32 = 30.0;
pub(crate) const ACTION_GAP: f32 = 8.0;
pub(crate) const ACTION_HEIGHT: f32 = 32.0;
pub(crate) const FORM_ROW_GAP: f32 = 10.0;
pub(crate) const BUTTON_GROUP_GAP: f32 = 8.0;
pub(crate) const ABOUT_QR_SIZE: f32 = 104.0;
pub(crate) const ABOUT_QR_GAP: f32 = 12.0;
pub(crate) const HEALTH_TUN_THREE_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const APPEARANCE_MATERIAL_WIDE_MIN_WIDTH: f32 = 900.0;
pub(crate) const SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH: f32 = 960.0;
pub(crate) const DETAIL_POPOVER_WIDTH: f32 = 440.0;
pub(crate) const SUMMARY_MAX_CHARS: usize = 96;

/// High-contrast QR modules stay fixed so codes scan reliably on every theme.
pub(crate) const QR_LIGHT: u32 = 0xffffff;
pub(crate) const QR_DARK: u32 = 0x09090b;
pub(crate) const QR_RADIUS: f32 = 12.0;
