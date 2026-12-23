//! Responsive layout breakpoint helpers.

use super::tokens::*;

/// Equal column count for the Overview panel grid at an available page content
/// width: two 50/50 columns when wide, one ordered stack when narrow.
pub(crate) fn overview_columns(available_width: f32) -> u32 {
    if available_width >= OVERVIEW_TWO_COLUMN_MIN_WIDTH {
        2
    } else {
        1
    }
}

/// Page content width inside the shell for a logical window width, mirroring
/// the sidebar, divider and scroll padding used by the root layout.
#[cfg(test)]
pub(crate) fn overview_page_content_width(window_width: f32, compact_nav: bool) -> f32 {
    let sidebar = if compact_nav {
        SIDEBAR_COMPACT_WIDTH
    } else {
        SIDEBAR_WIDTH
    };
    (window_width - sidebar - 1.0 - CONTENT_PADDING * 2.0).max(0.0)
}

/// Adapter weight slider width chosen from the active Overview column count so
/// half-width panels keep room for adapter names and metadata.
pub(crate) fn overview_adapter_slider_width(columns: u32) -> f32 {
    if columns >= 2 {
        OVERVIEW_SLIDER_TWO_COL_WIDTH
    } else {
        OVERVIEW_SLIDER_SINGLE_COL_WIDTH
    }
}

/// TUN preflight status grid column count: three columns at the wide content
/// width, two compact columns at the narrow window width.
pub(crate) fn health_tun_columns(available_width: f32) -> u32 {
    if available_width >= HEALTH_TUN_THREE_COLUMN_MIN_WIDTH {
        3
    } else {
        2
    }
}

/// Settings switch grid column count: three columns at the wide content width
/// so long English switch labels fit, two compact columns at narrow widths.
pub(crate) fn settings_switch_columns(available_width: f32) -> u32 {
    if available_width >= SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH {
        3
    } else {
        2
    }
}

/// Appearance material controls column count: six columns on a wide window so
/// the material selects and sliders share two balanced rows; three columns on a
/// narrow window so sliders keep a full column each.
pub(crate) fn appearance_material_columns(available_width: f32) -> u32 {
    if available_width >= APPEARANCE_MATERIAL_WIDE_MIN_WIDTH {
        6
    } else {
        3
    }
}

/// Connections statistics ranking grid column count: two columns when the
/// page is wide enough for paired labels and three numeric columns, one stack
/// when narrow so values stay readable.
pub(crate) fn connections_stats_columns(available_width: f32) -> u32 {
    if available_width >= CONNECTIONS_STATS_RANK_TWO_COLUMN_MIN_WIDTH {
        2
    } else {
        1
    }
}

/// DNS observability metric grid column count: five equal tiles on a wide
/// window, three balanced columns at the compact window width.
pub(crate) fn dns_observability_metric_columns(available_width: f32) -> u32 {
    if available_width >= DNS_OBSERVABILITY_METRIC_WIDE_MIN_WIDTH {
        5
    } else {
        3
    }
}

/// Width of a shared wide modal at a logical window width, leaving safe
/// margins on both sides so narrow windows never overflow.
pub(crate) fn wide_dialog_width(window_width: f32) -> f32 {
    WIDE_DIALOG_WIDTH.min((window_width - 2.0 * WIDE_DIALOG_MARGIN).max(0.0))
}

/// Safe panel height of a shared wide modal for a logical window height.
pub(crate) fn wide_dialog_max_height(window_height: f32) -> f32 {
    (window_height - 2.0 * WIDE_DIALOG_MARGIN).max(0.0)
}

/// DNS cache list viewport height at a logical window height: grows toward the
/// shared cap on roomy windows and stays scrollable without overflowing the
/// dialog on the compact 940×620 layout.
pub(crate) fn dns_cache_list_max_height(window_height: f32) -> f32 {
    DNS_CACHE_LIST_MAX_HEIGHT.min(
        (window_height - 2.0 * WIDE_DIALOG_MARGIN - DNS_CACHE_DIALOG_CHROME_HEIGHT)
            .max(DNS_CACHE_LIST_MIN_HEIGHT),
    )
}
