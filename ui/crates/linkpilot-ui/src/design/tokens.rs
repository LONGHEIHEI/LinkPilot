//! Shell layout constants (logical pixels) and QR token values.

/// Shell layout tokens (logical pixels).
pub(crate) const TITLE_BAR_HEIGHT: f32 = 38.0;
pub(crate) const TITLE_BAR_BUTTON: f32 = 30.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 214.0;
pub(crate) const SIDEBAR_COMPACT_WIDTH: f32 = 58.0;
pub(crate) const SIDEBAR_PADDING: f32 = 8.0;
/// Vertical height of every sidebar navigation item in both expanded and
/// compact modes. Keeps icons, labels and badges comfortably clickable.
pub(crate) const SIDEBAR_ITEM_HEIGHT: f32 = 44.0;
pub(crate) const CONTENT_PADDING: f32 = 22.0;
pub(crate) const CONTENT_GAP: f32 = 14.0;
pub(crate) const PAGE_HEADER_TITLE: f32 = 28.0;
#[allow(dead_code)]
pub(crate) const STAT_VALUE_SIZE: f32 = 24.0;
pub(crate) const KV_LABEL_WIDTH: f32 = 150.0;
pub(crate) const OVERVIEW_TWO_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const OVERVIEW_SLIDER_TWO_COL_WIDTH: f32 = 120.0;
pub(crate) const OVERVIEW_SLIDER_SINGLE_COL_WIDTH: f32 = 180.0;
pub(crate) const OVERVIEW_HERO_PADDING_TOP: f32 = 10.0;
pub(crate) const OVERVIEW_HERO_PADDING_X: f32 = 18.0;
pub(crate) const OVERVIEW_HERO_PADDING_BOTTOM: f32 = 14.0;
pub(crate) const OVERVIEW_HERO_PADDING_TOP_COMPACT: f32 = 10.0;
pub(crate) const OVERVIEW_HERO_PADDING_X_COMPACT: f32 = 14.0;
pub(crate) const OVERVIEW_HERO_PADDING_BOTTOM_COMPACT: f32 = 12.0;
pub(crate) const OVERVIEW_HERO_GAP: f32 = 16.0;
pub(crate) const OVERVIEW_HERO_GAP_COMPACT: f32 = 12.0;
pub(crate) const OVERVIEW_HERO_COLUMN_GAP: f32 = 28.0;
pub(crate) const OVERVIEW_HERO_MIN_H: f32 = 170.0;
pub(crate) const OVERVIEW_HERO_RADIUS: f32 = 18.0;
pub(crate) const OVERVIEW_HERO_SHADOW_BLUR: f32 = 24.0;
pub(crate) const OVERVIEW_HERO_SHADOW_OFFSET: f32 = 8.0;
pub(crate) const OVERVIEW_STATUS_SIZE: f32 = 26.0;
pub(crate) const OVERVIEW_STATUS_SIZE_COMPACT: f32 = 22.0;
pub(crate) const OVERVIEW_STATUS_LINE_HEIGHT: f32 = 32.0;
pub(crate) const OVERVIEW_STATUS_LINE_HEIGHT_COMPACT: f32 = 28.0;
pub(crate) const OVERVIEW_STATUS_MODE_SIZE: f32 = 15.0;
pub(crate) const OVERVIEW_STATUS_SUBINFO_GAP: f32 = 12.0;
pub(crate) const OVERVIEW_ENGINE_BUTTON_MIN_WIDTH: f32 = 88.0;
pub(crate) const OVERVIEW_ENGINE_BUTTON_ICON: f32 = 16.0;
pub(crate) const OVERVIEW_START_MODE_WIDTH: f32 = 196.0;
pub(crate) const OVERVIEW_SPEED_COLUMN_WIDTH: f32 = 300.0;
pub(crate) const OVERVIEW_SPEED_VALUE_SIZE: f32 = 30.0;
pub(crate) const OVERVIEW_SPEED_VALUE_SIZE_COMPACT: f32 = 24.0;
pub(crate) const OVERVIEW_SPEED_VALUE_LINE_HEIGHT: f32 = 36.0;
pub(crate) const OVERVIEW_SPEED_VALUE_LINE_HEIGHT_COMPACT: f32 = 30.0;
pub(crate) const OVERVIEW_SPEED_LABEL_SIZE: f32 = 12.0;
pub(crate) const OVERVIEW_SPEED_UNIT_SIZE: f32 = 13.0;
pub(crate) const OVERVIEW_SPEED_CHART_WIDTH: f32 = 300.0;
pub(crate) const OVERVIEW_SPEED_CHART_WIDTH_COMPACT: f32 = 240.0;
pub(crate) const OVERVIEW_SPEED_CHART_HEIGHT: f32 = 64.0;
pub(crate) const OVERVIEW_SPEED_CHART_HEIGHT_COMPACT: f32 = 52.0;
pub(crate) const OVERVIEW_METRIC_PADDING_X: f32 = 18.0;
pub(crate) const OVERVIEW_METRIC_PADDING_Y: f32 = 16.0;
pub(crate) const OVERVIEW_METRIC_RADIUS: f32 = 14.0;
pub(crate) const OVERVIEW_METRIC_VALUE_SIZE: f32 = 30.0;
pub(crate) const OVERVIEW_METRIC_VALUE_LINE_HEIGHT: f32 = 36.0;
pub(crate) const OVERVIEW_METRIC_LABEL_SIZE: f32 = 12.0;
pub(crate) const OVERVIEW_METRIC_LABEL_LINE_HEIGHT: f32 = 16.0;
pub(crate) const OVERVIEW_METRIC_SUFFIX_SIZE: f32 = 14.0;
pub(crate) const OVERVIEW_METRIC_DIVIDER_H: f32 = 40.0;
pub(crate) const OVERVIEW_CARD_TITLE_SIZE: f32 = 16.0;
pub(crate) const OVERVIEW_CARD_TITLE_LINE_HEIGHT: f32 = 22.0;
pub(crate) const OVERVIEW_SCHEDULING_PADDING: f32 = 18.0;
pub(crate) const OVERVIEW_SCHEDULING_GAP: f32 = 12.0;
pub(crate) const OVERVIEW_SCHEDULING_RADIUS: f32 = 16.0;
pub(crate) const OVERVIEW_SCHEDULING_SHADOW_BLUR: f32 = 12.0;
pub(crate) const OVERVIEW_SCHEDULING_SHADOW_OFFSET: f32 = 3.0;
pub(crate) const OVERVIEW_SCHEDULING_LIST_MIN_H: f32 = 196.0;
pub(crate) const OVERVIEW_ADAPTER_ROW_PADDING_X: f32 = 14.0;
pub(crate) const OVERVIEW_ADAPTER_ROW_PADDING_Y: f32 = 12.0;
pub(crate) const OVERVIEW_ADAPTER_ROW_RADIUS: f32 = 12.0;
pub(crate) const OVERVIEW_ADAPTER_ROW_GAP: f32 = 8.0;
pub(crate) const OVERVIEW_ADAPTER_NAME_SIZE: f32 = 15.0;
pub(crate) const OVERVIEW_ADAPTER_NAME_LINE_HEIGHT: f32 = 22.0;
pub(crate) const OVERVIEW_ADAPTER_META_SIZE: f32 = 12.0;
pub(crate) const OVERVIEW_ADAPTER_META_LINE_HEIGHT: f32 = 18.0;
/// Fixed width reserved for the two-line per-adapter upload/download speed
/// column so changing values never shift the weight controls or sibling text.
pub(crate) const OVERVIEW_ADAPTER_SPEED_WIDTH: f32 = 120.0;
pub(crate) const OVERVIEW_ADAPTER_SPEED_SIZE: f32 = 12.0;
pub(crate) const OVERVIEW_ADAPTER_SPEED_LINE_HEIGHT: f32 = 18.0;
pub(crate) const OVERVIEW_WEIGHT_VALUE_WIDTH: f32 = 30.0;
pub(crate) const OVERVIEW_WEIGHT_VALUE_SIZE: f32 = 13.0;
pub(crate) const OVERVIEW_CHIP_H: f32 = 24.0;
pub(crate) const OVERVIEW_CHIP_RADIUS: f32 = 8.0;
pub(crate) const OVERVIEW_CHIP_PADDING_X: f32 = 10.0;
pub(crate) const OVERVIEW_CHIP_GAP: f32 = 6.0;
pub(crate) const OVERVIEW_CHIP_LABEL_SIZE: f32 = 11.0;
pub(crate) const OVERVIEW_CHIP_VALUE_SIZE: f32 = 12.0;
pub(crate) const OVERVIEW_SURFACE_GAP: f32 = 14.0;
/// Extra top inset above the Overview hero speed chart so the curve sits
/// lower than the speed readout without changing card padding or controls.
pub(crate) const OVERVIEW_SPEED_CHART_TOP_GAP: f32 = 8.0;
pub(crate) const OVERVIEW_EMPTY_ICON_TILE: f32 = 44.0;
pub(crate) const OVERVIEW_EMPTY_ICON_SIZE: f32 = 20.0;
pub(crate) const OVERVIEW_EMPTY_TITLE_SIZE: f32 = 14.0;
pub(crate) const OVERVIEW_EMPTY_PADDING: f32 = 20.0;
pub(crate) const OVERVIEW_EMPTY_GAP: f32 = 10.0;
pub(crate) const OVERVIEW_STRATEGY_SELECT_WIDTH: f32 = 184.0;
pub(crate) const OVERVIEW_RATE_HISTORY_MAX: usize = 120;
pub(crate) const NOTICE_RADIUS: f32 = 6.0;
/// Compact list-row hover surface radius shared by connection and DNS rows.
pub(crate) const ROW_RADIUS: f32 = 8.0;
/// Status ring halo radius matching the 18 px status tile.
pub(crate) const STATUS_RING_RADIUS: f32 = 9.0;
/// Selectable list option radius inside dialogs.
pub(crate) const LIST_ITEM_RADIUS: f32 = 7.0;
pub(crate) const GROUP_PADDING: f32 = 14.0;
pub(crate) const CONTROL_HEIGHT: f32 = 30.0;
/// Unified height for controls sharing a form row (select, input, button).
/// Kept equal to `ACTION_HEIGHT` so form controls line up edge to edge.
pub(crate) const FORM_CONTROL_HEIGHT: f32 = 32.0;
pub(crate) const ACTION_GAP: f32 = 8.0;
pub(crate) const ACTION_HEIGHT: f32 = 32.0;
pub(crate) const FORM_ROW_GAP: f32 = 10.0;
pub(crate) const BUTTON_GROUP_GAP: f32 = 8.0;
pub(crate) const HEALTH_TUN_THREE_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const APPEARANCE_MATERIAL_WIDE_MIN_WIDTH: f32 = 900.0;
pub(crate) const SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH: f32 = 960.0;
pub(crate) const DETAIL_POPOVER_WIDTH: f32 = 440.0;
pub(crate) const SUMMARY_MAX_CHARS: usize = 96;
pub(crate) const CONNECTIONS_STATS_RANK_TWO_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const CONNECTIONS_STATS_RANK_METRIC_WIDTH: f32 = 88.0;
pub(crate) const CONNECTIONS_STATS_GROUP_TITLE_SIZE: f32 = 15.0;
pub(crate) const CONNECTIONS_STATS_TOTAL_VALUE_SIZE: f32 = 18.0;
pub(crate) const CONNECTIONS_STATS_CLOSED_PAGE_SIZE: usize = 15;
pub(crate) const DNS_RECORDS_PAGE_SIZE: usize = 20;
pub(crate) const DNS_OBSERVABILITY_METRIC_WIDE_MIN_WIDTH: f32 = 900.0;
pub(crate) const DNS_OBSERVABILITY_ERROR_WIDTH: f32 = 200.0;
pub(crate) const RECENT_EVENTS_PAGE_SIZE: usize = 20;
pub(crate) const CONNECTIONS_STATS_CLOSED_PROCESS_WIDTH: f32 = 160.0;
pub(crate) const CONNECTIONS_STATS_CLOSED_BYTES_WIDTH: f32 = 140.0;
pub(crate) const CONNECTIONS_STATS_CLOSED_TIME_WIDTH: f32 = 130.0;
pub(crate) const TRAFFIC_KPI_MIN_COLUMN_WIDTH: f32 = 190.0;
pub(crate) const TRAFFIC_TREND_CHART_HEIGHT: f32 = 180.0;
/// Inset that keeps the 2 px trend stroke and round caps inside the canvas.
pub(crate) const TRAFFIC_TREND_PLOT_INSET: f32 = 2.0;
pub(crate) const TRAFFIC_DETAIL_SEARCH_WIDTH: f32 = 240.0;
pub(crate) const TRAFFIC_DETAIL_FILTER_WIDTH: f32 = 150.0;
pub(crate) const TRAFFIC_DETAIL_SORT_WIDTH: f32 = 150.0;
pub(crate) const TRAFFIC_RANK_DEFAULT_LIMIT: usize = 10;
/// Shared centered modal width for data-heavy dialogs, capped to the window
/// minus safe margins on narrow sizes.
pub(crate) const WIDE_DIALOG_WIDTH: f32 = 820.0;
pub(crate) const WIDE_DIALOG_MARGIN: f32 = 24.0;
pub(crate) const WIDE_DIALOG_PADDING: f32 = 20.0;
pub(crate) const WIDE_DIALOG_GAP: f32 = 16.0;
/// DNS cache list viewport: tall enough for several entries without pushing
/// the dialog past the window safe height on the compact layout.
pub(crate) const DNS_CACHE_LIST_MAX_HEIGHT: f32 = 500.0;
pub(crate) const DNS_CACHE_LIST_MIN_HEIGHT: f32 = 180.0;
pub(crate) const DNS_CACHE_DIALOG_CHROME_HEIGHT: f32 = 230.0;
pub(crate) const DNS_CACHE_SOURCE_WIDTH: f32 = 170.0;
pub(crate) const DNS_CACHE_TTL_WIDTH: f32 = 64.0;
