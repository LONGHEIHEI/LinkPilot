//! Shared traffic page state enums and pure filtering, sorting, trend and
//! chart projection helpers. Kept independent from UI/backend state so they
//! can be unit tested directly.

use linkpilot_ipc::{TrafficClosedConnection, TrafficRatePoint, TrafficTotals};

use super::{parse_rfc3339_seconds, tr, Lang};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrafficTab {
    #[default]
    Live,
    Trend,
    Details,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrafficTrendRange {
    #[default]
    FiveMinutes,
    Hour,
    Day,
    Week,
}

impl TrafficTrendRange {
    pub fn seconds(self) -> i64 {
        match self {
            TrafficTrendRange::FiveMinutes => 300,
            TrafficTrendRange::Hour => 3600,
            TrafficTrendRange::Day => 86_400,
            TrafficTrendRange::Week => 7 * 86_400,
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            TrafficTrendRange::FiveMinutes => tr(lang, "5 分钟", "5m"),
            TrafficTrendRange::Hour => tr(lang, "1 小时", "1h"),
            TrafficTrendRange::Day => tr(lang, "24 小时", "24h"),
            TrafficTrendRange::Week => tr(lang, "7 天", "7d"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrafficDetailSortKey {
    #[default]
    EndedAt,
    Process,
    Domain,
    Outbound,
    Adapter,
    Duration,
    Traffic,
}

impl TrafficDetailSortKey {
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            TrafficDetailSortKey::EndedAt => tr(lang, "结束时间", "Ended"),
            TrafficDetailSortKey::Process => tr(lang, "进程", "Process"),
            TrafficDetailSortKey::Domain => tr(lang, "域名", "Domain"),
            TrafficDetailSortKey::Outbound => tr(lang, "出口", "Egress"),
            TrafficDetailSortKey::Adapter => tr(lang, "网卡", "Adapter"),
            TrafficDetailSortKey::Duration => tr(lang, "时长", "Duration"),
            TrafficDetailSortKey::Traffic => tr(lang, "流量", "Traffic"),
        }
    }
}

/// Distinct values observed in the current closed-connection rows; empty
/// values are skipped so each filter only offers real backend data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrafficClosedFilterValues {
    pub processes: Vec<String>,
    pub domains: Vec<String>,
    pub outbounds: Vec<String>,
    pub adapters: Vec<String>,
}

fn push_distinct(values: &mut Vec<String>, value: &str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() && !values.iter().any(|item| item == trimmed) {
        values.push(trimmed.to_string());
    }
}

fn sorted_distinct(mut values: Vec<String>) -> Vec<String> {
    values.sort_by(|left, right| {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right))
    });
    values
}

pub fn traffic_closed_filter_values(rows: &[TrafficClosedConnection]) -> TrafficClosedFilterValues {
    let mut values = TrafficClosedFilterValues::default();
    for row in rows {
        push_distinct(&mut values.processes, &row.process);
        push_distinct(&mut values.domains, &row.domain);
        push_distinct(&mut values.outbounds, &row.outbound);
        push_distinct(&mut values.adapters, &row.adapter);
    }
    values.processes = sorted_distinct(values.processes);
    values.domains = sorted_distinct(values.domains);
    values.outbounds = sorted_distinct(values.outbounds);
    values.adapters = sorted_distinct(values.adapters);
    values
}

fn row_matches_query(row: &TrafficClosedConnection, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let fields = [
        row.process.as_str(),
        row.protocol.as_str(),
        row.client.as_str(),
        row.target.as_str(),
        row.domain.as_str(),
        row.remote_ip.as_str(),
        row.remote_port.as_str(),
        row.adapter.as_str(),
        row.outbound.as_str(),
        row.outbound_detail.as_str(),
        row.matched_by.as_str(),
        row.matched_rule.as_str(),
    ];
    if fields
        .iter()
        .any(|field| field.to_lowercase().contains(&query))
    {
        return true;
    }
    match row.rule_attribution.as_ref() {
        Some(attr) => [
            attr.matched_by.as_str(),
            attr.rule_key.as_str(),
            attr.match_type.as_str(),
            attr.value.as_str(),
            attr.description.as_str(),
            attr.rule_set_id.as_str(),
            attr.rule_set_name.as_str(),
            attr.rule_set_entry_kind.as_str(),
            attr.rule_set_entry_value.as_str(),
            attr.outbound.as_str(),
        ]
        .iter()
        .any(|field| field.to_lowercase().contains(&query)),
        None => false,
    }
}

/// Filters recent closed rows by free-text query and exact-match select values
/// (empty select values mean "all").
pub fn filter_traffic_closed_rows(
    rows: &[TrafficClosedConnection],
    query: &str,
    process: &str,
    domain: &str,
    outbound: &str,
    adapter: &str,
) -> Vec<TrafficClosedConnection> {
    let process = process.trim();
    let domain = domain.trim();
    let outbound = outbound.trim();
    let adapter = adapter.trim();
    rows.iter()
        .filter(|row| {
            row_matches_query(row, query)
                && (process.is_empty() || row.process.trim() == process)
                && (domain.is_empty() || row.domain.trim() == domain)
                && (outbound.is_empty() || row.outbound.trim() == outbound)
                && (adapter.is_empty() || row.adapter.trim() == adapter)
        })
        .cloned()
        .collect()
}

pub fn traffic_closed_total_bytes(row: &TrafficClosedConnection) -> i64 {
    row.bytes_up.saturating_add(row.bytes_down)
}

pub fn traffic_totals_total_bytes(totals: &TrafficTotals) -> i64 {
    totals
        .total_bytes
        .max(totals.upload_bytes.saturating_add(totals.download_bytes))
}

/// Sorts closed rows by the selected detail column. Ties fall back to the row
/// id so the order stays deterministic across refreshes.
pub fn sort_traffic_closed_rows(
    rows: &mut [TrafficClosedConnection],
    key: TrafficDetailSortKey,
    ascending: bool,
) {
    rows.sort_by(|left, right| {
        let primary = match key {
            TrafficDetailSortKey::EndedAt => {
                let left_ts = parse_rfc3339_seconds(&left.ended_at).unwrap_or(0);
                let right_ts = parse_rfc3339_seconds(&right.ended_at).unwrap_or(0);
                left_ts.cmp(&right_ts)
            }
            TrafficDetailSortKey::Process => left
                .process
                .trim()
                .to_lowercase()
                .cmp(&right.process.trim().to_lowercase()),
            TrafficDetailSortKey::Domain => {
                let left_key = if left.domain.trim().is_empty() {
                    left.target.trim()
                } else {
                    left.domain.trim()
                };
                let right_key = if right.domain.trim().is_empty() {
                    right.target.trim()
                } else {
                    right.domain.trim()
                };
                left_key.to_lowercase().cmp(&right_key.to_lowercase())
            }
            TrafficDetailSortKey::Outbound => left
                .outbound
                .trim()
                .to_lowercase()
                .cmp(&right.outbound.trim().to_lowercase()),
            TrafficDetailSortKey::Adapter => left
                .adapter
                .trim()
                .to_lowercase()
                .cmp(&right.adapter.trim().to_lowercase()),
            TrafficDetailSortKey::Duration => left.duration_ms.cmp(&right.duration_ms),
            TrafficDetailSortKey::Traffic => {
                traffic_closed_total_bytes(left).cmp(&traffic_closed_total_bytes(right))
            }
        };
        let ordered = primary.then_with(|| left.id.cmp(&right.id));
        if ascending {
            ordered
        } else {
            ordered.reverse()
        }
    });
}

fn sanitize_rate(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Peak (download, upload) rates from available history, or `None` when no
/// sample has been recorded yet.
pub fn traffic_history_peak(history: &[TrafficRatePoint]) -> Option<(f64, f64)> {
    if history.is_empty() {
        return None;
    }
    let mut download = 0.0_f64;
    let mut upload = 0.0_f64;
    for point in history {
        download = download.max(sanitize_rate(point.download_bps));
        upload = upload.max(sanitize_rate(point.upload_bps));
    }
    Some((download, upload))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrafficTrendSummary {
    pub points: Vec<TrafficRatePoint>,
    pub requested_seconds: i64,
    pub span_seconds: i64,
    pub limited: bool,
    pub download_peak_bps: f64,
    pub upload_peak_bps: f64,
    pub download_average_bps: f64,
    pub upload_average_bps: f64,
    pub latest_at: String,
}

/// Selects parseable samples inside the requested trailing window relative to
/// the newest recorded sample. `limited` is true when the backend history
/// covers less time than requested so the UI can explain partial history
/// without inventing samples.
pub fn traffic_trend_summary(
    history: &[TrafficRatePoint],
    range: TrafficTrendRange,
) -> TrafficTrendSummary {
    let requested_seconds = range.seconds();
    let mut parsed: Vec<(i64, &TrafficRatePoint)> = history
        .iter()
        .filter_map(|point| parse_rfc3339_seconds(&point.at).map(|seconds| (seconds, point)))
        .collect();
    if parsed.is_empty() {
        return TrafficTrendSummary {
            requested_seconds,
            ..TrafficTrendSummary::default()
        };
    }
    parsed.sort_by_key(|left| left.0);
    let latest_ts = parsed[parsed.len() - 1].0;
    let cutoff = latest_ts - requested_seconds;
    let selected: Vec<(i64, &TrafficRatePoint)> = parsed
        .into_iter()
        .filter(|(seconds, _)| *seconds >= cutoff)
        .collect();
    let first_ts = selected[0].0;
    let span_seconds = (latest_ts - first_ts).max(0);
    let count = selected.len() as f64;
    let mut download_peak = 0.0_f64;
    let mut upload_peak = 0.0_f64;
    let mut download_sum = 0.0_f64;
    let mut upload_sum = 0.0_f64;
    let mut points = Vec::with_capacity(selected.len());
    for (_, point) in selected {
        let download = sanitize_rate(point.download_bps);
        let upload = sanitize_rate(point.upload_bps);
        download_peak = download_peak.max(download);
        upload_peak = upload_peak.max(upload);
        download_sum += download;
        upload_sum += upload;
        points.push(TrafficRatePoint {
            at: point.at.clone(),
            download_bps: download,
            upload_bps: upload,
        });
    }
    let latest_at = points
        .last()
        .map(|point| point.at.clone())
        .unwrap_or_default();
    TrafficTrendSummary {
        points,
        requested_seconds,
        span_seconds,
        limited: span_seconds < requested_seconds,
        download_peak_bps: download_peak,
        upload_peak_bps: upload_peak,
        download_average_bps: if count > 0.0 {
            download_sum / count
        } else {
            0.0
        },
        upload_average_bps: if count > 0.0 { upload_sum / count } else { 0.0 },
        latest_at,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrafficTrendChart {
    pub max_bps: f64,
    pub download: Vec<(f32, f32)>,
    pub upload: Vec<(f32, f32)>,
}

/// Normalizes trend samples into 0..1 chart coordinates with shared scale so
/// upload and download curves remain directly comparable.
pub fn traffic_trend_chart(summary: &TrafficTrendSummary) -> TrafficTrendChart {
    if summary.points.is_empty() {
        return TrafficTrendChart::default();
    }
    let max_bps = summary
        .download_peak_bps
        .max(summary.upload_peak_bps)
        .max(0.0);
    let parsed: Vec<i64> = summary
        .points
        .iter()
        .map(|point| parse_rfc3339_seconds(&point.at).unwrap_or(0))
        .collect();
    let first = parsed.iter().copied().min().unwrap_or(0);
    let last = parsed.iter().copied().max().unwrap_or(first);
    let span = (last - first).max(0) as f32;
    let x_for = |ts: i64| -> f32 {
        if span > 0.0 {
            ((ts - first) as f32 / span).clamp(0.0, 1.0)
        } else {
            0.5
        }
    };
    let mut download = Vec::with_capacity(summary.points.len());
    let mut upload = Vec::with_capacity(summary.points.len());
    for (index, point) in summary.points.iter().enumerate() {
        let x = x_for(parsed.get(index).copied().unwrap_or(first));
        let down = if max_bps > 0.0 {
            (sanitize_rate(point.download_bps) / max_bps).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let up = if max_bps > 0.0 {
            (sanitize_rate(point.upload_bps) / max_bps).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        download.push((x, down));
        upload.push((x, up));
    }
    TrafficTrendChart {
        max_bps,
        download,
        upload,
    }
}
