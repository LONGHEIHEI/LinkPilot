//! First-level Traffic page lifecycle, detail filtering/sorting and stats
//! export actions. Traffic samples still live in `connections_ui.stats` so the
//! Connections statistics view and the Traffic page share one backend read.

use super::*;

impl UiApp {
    pub(crate) fn traffic_on_page_enter(&mut self) {
        self.connections_ui.poll_generation += 1;
        let stats = &mut self.connections_ui.stats;
        stats.loading = !stats.has_snapshot;
        self.load_traffic_stats(false);
    }

    pub(crate) fn traffic_on_page_leave(&mut self) {
        self.connections_ui.poll_generation += 1;
    }

    fn sorted_traffic_rows(
        &self,
        mut rows: Vec<TrafficClosedConnection>,
    ) -> Vec<TrafficClosedConnection> {
        sort_traffic_closed_rows(
            &mut rows,
            self.traffic_ui.detail_sort_key,
            self.traffic_ui.detail_sort_ascending,
        );
        rows
    }

    /// Filtered and sorted closed-connection rows backing the Details tab.
    pub(crate) fn traffic_detail_filtered_rows(&self) -> Vec<TrafficClosedConnection> {
        if !self.connections_ui.stats.has_snapshot {
            return Vec::new();
        }
        let rows = filter_traffic_closed_rows(
            &self.connections_ui.stats.snapshot.recent_closed,
            &self.traffic_ui.detail_query,
            &self.traffic_ui.detail_process,
            &self.traffic_ui.detail_domain,
            &self.traffic_ui.detail_outbound,
            &self.traffic_ui.detail_adapter,
        );
        self.sorted_traffic_rows(rows)
    }

    /// Rows that the export dialog will write for the selected scope, capped
    /// to the IPC contract's per-export maximum.
    pub(crate) fn traffic_detail_rows_for_scope(&self) -> Vec<TrafficClosedConnection> {
        let mut rows = if self.traffic_export_ui.scope == "all" {
            if self.connections_ui.stats.has_snapshot {
                self.sorted_traffic_rows(self.connections_ui.stats.snapshot.recent_closed.clone())
            } else {
                Vec::new()
            }
        } else {
            self.traffic_detail_filtered_rows()
        };
        rows.truncate(linkpilot_ipc::MAX_TRAFFIC_EXPORT_RECORDS);
        rows
    }

    pub(crate) fn open_traffic_export(&mut self) {
        if self.traffic_export_ui.pending {
            return;
        }
        let config_dir = self
            .settings
            .as_ref()
            .map(|snapshot| dns_export_config_dir(&snapshot.config_path))
            .unwrap_or_default();
        let format = if self.traffic_export_ui.format == "csv" {
            "csv"
        } else {
            "json"
        };
        let now_seconds = now_ms() / 1000;
        self.traffic_export_ui = TrafficExportUi {
            open: true,
            format: format.to_string(),
            scope: "filtered".to_string(),
            path: traffic_export_default_path(&config_dir, format, now_seconds),
            pending: false,
            error: None,
        };
    }

    pub(crate) fn close_traffic_export(&mut self) {
        if self.traffic_export_ui.pending {
            return;
        }
        self.traffic_export_ui.open = false;
        self.traffic_export_ui.error = None;
    }

    pub(crate) fn start_traffic_export(&mut self) {
        if self.traffic_export_ui.pending {
            return;
        }
        let path = self.traffic_export_ui.path.trim().to_string();
        let format = self.traffic_export_ui.format.trim().to_ascii_lowercase();
        let rows = self.traffic_detail_rows_for_scope();
        let validation = linkpilot_ipc::validate_path(&path)
            .and_then(|_| linkpilot_ipc::validate_traffic_export(&format, rows.len()));
        if let Err(error) = validation {
            self.traffic_export_ui.error = Some(error.clone());
            let lang = self.lang;
            self.push_toast(
                tr(lang, "导出失败", "Export failed").to_string() + " · " + &error,
                ToastKind::Error,
            );
            return;
        }
        self.traffic_export_ui.path = path.clone();
        self.traffic_export_ui.format = format.clone();
        self.traffic_export_ui.pending = true;
        self.traffic_export_ui.error = None;
        self.start_op(OpTag::EngineExportTrafficStats { path, format, rows });
    }
}
