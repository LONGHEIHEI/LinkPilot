//! Automatic saving state machine for the Overview scheduling card.
//!
//! The card persists every change to strategy, adapter selection and weights
//! through the single atomic `engine.saveScheduling` operation. This module
//! owns snapshot normalization, baseline tracking, in-flight coalescing,
//! rollback on failure and explicit retry.

use super::*;
use crate::pages::STRATEGIES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SchedulingAdapterSnapshot {
    pub(crate) id: String,
    pub(crate) selected: bool,
    pub(crate) weight: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SchedulingSnapshot {
    pub(crate) mode: String,
    pub(crate) strategy: String,
    pub(crate) adapters: Vec<SchedulingAdapterSnapshot>,
}

impl SchedulingSnapshot {
    /// Canonical form sent to the backend and compared against baselines:
    /// known mode, known strategy, weights clamped to 1–100 and adapters
    /// ordered by stable id.
    pub(crate) fn normalized(mut self) -> Self {
        self.mode = normalize_scheduling_mode(&self.mode);
        self.strategy = known_scheduling_strategy(&self.strategy)
            .unwrap_or("round-robin")
            .to_string();
        for adapter in &mut self.adapters {
            adapter.weight = adapter.weight.clamp(1, 100);
        }
        self.adapters.sort_by(|left, right| left.id.cmp(&right.id));
        self
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SchedulingState {
    /// Last state confirmed by the backend (or the initial loaded state).
    pub(crate) baseline: Option<SchedulingSnapshot>,
    pub(crate) inflight: Option<SchedulingSnapshot>,
    pub(crate) pending: Option<SchedulingSnapshot>,
    pub(crate) error: Option<String>,
    pub(crate) failed: Option<SchedulingSnapshot>,
    pub(crate) applied: bool,
    /// Local strategy override while a draft differs from the baseline.
    pub(crate) strategy: Option<String>,
}

pub(crate) fn normalize_scheduling_mode(mode: &str) -> String {
    match mode.trim() {
        "proxy" => "proxy".to_string(),
        "tun" => "tun".to_string(),
        _ => "tun".to_string(),
    }
}

pub(crate) fn known_scheduling_strategy(strategy: &str) -> Option<&'static str> {
    STRATEGIES
        .iter()
        .find(|(id, _, _)| *id == strategy)
        .map(|(id, _, _)| *id)
}

fn scheduling_adapters_snapshot(adapters: &[AdapterView]) -> Vec<SchedulingAdapterSnapshot> {
    adapters
        .iter()
        .map(|adapter| SchedulingAdapterSnapshot {
            id: adapter.id.clone(),
            selected: adapter.selected,
            weight: adapter.weight.clamp(1, 100),
        })
        .collect()
}

impl UiApp {
    /// Strategy source priority: engine, then persisted settings, then the
    /// established baseline; empty/unknown values fall back to the weighted
    /// flag. The mode only accepts proxy/tun.
    pub(crate) fn persisted_scheduling_weighted(&self) -> bool {
        self.engine
            .as_ref()
            .map(|engine| engine.weighted)
            .or_else(|| {
                self.settings
                    .as_ref()
                    .map(|snapshot| snapshot.settings.weighted)
            })
            .unwrap_or_else(|| {
                self.scheduling
                    .baseline
                    .as_ref()
                    .is_some_and(|baseline| baseline.strategy == "weighted")
            })
    }

    pub(crate) fn persisted_scheduling_mode_strategy(&self) -> (String, String) {
        let mode = self
            .engine
            .as_ref()
            .map(|engine| engine.mode.as_str())
            .filter(|mode| *mode == "proxy" || *mode == "tun")
            .or_else(|| {
                self.settings
                    .as_ref()
                    .map(|snapshot| snapshot.settings.mode.as_str())
                    .filter(|mode| *mode == "proxy" || *mode == "tun")
            })
            .or_else(|| {
                self.scheduling
                    .baseline
                    .as_ref()
                    .map(|baseline| baseline.mode.as_str())
            })
            .unwrap_or("tun")
            .to_string();
        let weighted = self.persisted_scheduling_weighted();
        let raw_strategy = self
            .engine
            .as_ref()
            .and_then(|engine| engine.strategy.as_deref())
            .or_else(|| {
                self.settings
                    .as_ref()
                    .and_then(|snapshot| snapshot.settings.strategy.as_deref())
            })
            .or_else(|| {
                self.scheduling
                    .baseline
                    .as_ref()
                    .map(|baseline| baseline.strategy.as_str())
            });
        let strategy = raw_strategy
            .and_then(known_scheduling_strategy)
            .unwrap_or(if weighted { "weighted" } else { "round-robin" })
            .to_string();
        (normalize_scheduling_mode(&mode), strategy)
    }

    pub(crate) fn current_scheduling_snapshot(&self) -> SchedulingSnapshot {
        let (mode, persisted_strategy) = self.persisted_scheduling_mode_strategy();
        let strategy = self
            .scheduling
            .strategy
            .as_deref()
            .filter(|strategy| known_scheduling_strategy(strategy).is_some())
            .unwrap_or(&persisted_strategy)
            .to_string();
        SchedulingSnapshot {
            mode,
            strategy,
            adapters: scheduling_adapters_snapshot(&self.adapters),
        }
        .normalized()
    }

    /// Whether editable fields (adapter selection/weights or an explicit
    /// strategy override) differ from the last confirmed baseline.
    pub(crate) fn scheduling_has_dirty_draft(&self) -> bool {
        let Some(baseline) = self.scheduling.baseline.as_ref() else {
            return false;
        };
        let current = self.current_scheduling_snapshot();
        let strategy_dirty = self.scheduling.strategy.as_deref().is_some_and(|strategy| {
            known_scheduling_strategy(strategy).is_some() && strategy != baseline.strategy
        });
        strategy_dirty || current.adapters != baseline.adapters
    }

    /// Refreshes the baseline from persisted settings/engine snapshots without
    /// clobbering an in-flight save, queued follow-up or dirty local draft.
    pub(crate) fn sync_scheduling_from_persisted(&mut self) {
        if self.scheduling.inflight.is_some() || self.scheduling.pending.is_some() {
            return;
        }
        if self.scheduling_has_dirty_draft() {
            return;
        }
        if self.adapters.is_empty() {
            return;
        }
        let had_baseline = self.scheduling.baseline.is_some();
        let (mode, strategy) = self.persisted_scheduling_mode_strategy();
        let snapshot = SchedulingSnapshot {
            mode,
            strategy,
            adapters: scheduling_adapters_snapshot(&self.adapters),
        }
        .normalized();
        if had_baseline
            || self
                .scheduling
                .strategy
                .as_deref()
                .is_some_and(|strategy| known_scheduling_strategy(strategy).is_none())
        {
            self.scheduling.strategy = None;
        }
        self.scheduling.baseline = Some(snapshot);
    }

    /// Adopts a refreshed adapter list unless a save or local draft owns the
    /// current adapter state.
    pub(crate) fn adopt_adapters_snapshot(&mut self, adapters: Vec<AdapterView>) -> bool {
        if self.scheduling.inflight.is_some()
            || self.scheduling.pending.is_some()
            || self.scheduling_has_dirty_draft()
        {
            return false;
        }
        self.adapters = adapters;
        self.adapters_err = None;
        let had_baseline = self.scheduling.baseline.is_some();
        let invalid_strategy = self
            .scheduling
            .strategy
            .as_deref()
            .is_some_and(|strategy| known_scheduling_strategy(strategy).is_none());
        if had_baseline || invalid_strategy {
            self.scheduling.strategy = None;
        }
        if self.adapters.is_empty() {
            self.scheduling.baseline = None;
            return true;
        }
        let (mode, strategy) = self.persisted_scheduling_mode_strategy();
        let snapshot = SchedulingSnapshot {
            mode,
            strategy,
            adapters: scheduling_adapters_snapshot(&self.adapters),
        }
        .normalized();
        self.scheduling.baseline = Some(snapshot);
        true
    }

    pub(crate) fn handle_adapters_load_error(&mut self, error: String) {
        if self.scheduling.inflight.is_some()
            || self.scheduling.pending.is_some()
            || self.scheduling_has_dirty_draft()
        {
            return;
        }
        self.adapters.clear();
        self.adapters_err = Some(error);
        self.scheduling.baseline = None;
        self.scheduling.strategy = None;
    }

    /// Requests a save for the current local draft. Changes arriving while a
    /// save is in flight coalesce into a single pending snapshot; no duplicate
    /// request is started for the same draft.
    pub(crate) fn request_scheduling_save(&mut self) {
        if self.adapters.is_empty() {
            return;
        }
        let snapshot = self.current_scheduling_snapshot();
        if self.scheduling.inflight.is_some() {
            self.scheduling.pending = if self.scheduling.inflight.as_ref() == Some(&snapshot) {
                None
            } else {
                Some(snapshot)
            };
            return;
        }
        if self.scheduling.baseline.as_ref() == Some(&snapshot) {
            self.scheduling.strategy = None;
            return;
        }
        self.start_scheduling_save(snapshot);
    }

    pub(crate) fn clear_scheduling_feedback_for_edit(&mut self) {
        self.scheduling.error = None;
        self.scheduling.failed = None;
        self.scheduling.applied = false;
    }

    pub(crate) fn start_scheduling_save(&mut self, snapshot: SchedulingSnapshot) {
        let snapshot = snapshot.normalized();
        if self.scheduling.inflight.is_some() {
            self.scheduling.pending = if self.scheduling.inflight.as_ref() == Some(&snapshot) {
                None
            } else {
                Some(snapshot)
            };
            return;
        }
        self.apply_scheduling_snapshot_to_adapters(&snapshot);
        self.scheduling.strategy = Some(snapshot.strategy.clone());
        self.scheduling.inflight = Some(snapshot.clone());
        self.scheduling.pending = None;
        self.scheduling.error = None;
        self.scheduling.failed = None;
        self.scheduling.applied = false;
        if !self.connected() || self.client.is_none() || self.waker.is_none() {
            let error = tr(
                self.lang,
                "后端未连接，无法保存调度设置。",
                "Backend is not connected; scheduling settings were not saved.",
            )
            .to_string();
            self.fail_scheduling_save(error);
            return;
        }
        let adapters = self.adapters_for_scheduling_snapshot(&snapshot);
        self.start_op(OpTag::EngineSaveScheduling {
            mode: snapshot.mode.clone(),
            strategy: Some(snapshot.strategy.clone()),
            adapters,
        });
    }

    pub(crate) fn retry_scheduling_save(&mut self) {
        if self.scheduling.inflight.is_some() {
            return;
        }
        let Some(target) = self.scheduling.failed.clone() else {
            return;
        };
        self.scheduling.error = None;
        self.scheduling.applied = false;
        self.scheduling.strategy = Some(target.strategy.clone());
        self.start_scheduling_save(target);
    }

    pub(crate) fn finish_scheduling_save(&mut self, result: Result<Vec<AdapterView>, String>) {
        let Some(inflight) = self.scheduling.inflight.clone() else {
            return;
        };
        match result {
            Ok(adapters) => {
                self.scheduling.inflight = None;
                self.complete_scheduling_success(inflight, adapters);
            }
            Err(error) => self.fail_scheduling_save(error),
        }
    }

    fn complete_scheduling_success(
        &mut self,
        submitted: SchedulingSnapshot,
        reply: Vec<AdapterView>,
    ) {
        let reply_empty = reply.is_empty();
        let accepted = if reply_empty {
            submitted.clone()
        } else {
            SchedulingSnapshot {
                mode: submitted.mode.clone(),
                strategy: submitted.strategy.clone(),
                adapters: reply
                    .iter()
                    .map(|adapter| SchedulingAdapterSnapshot {
                        id: adapter.id.clone(),
                        selected: adapter.selected,
                        weight: adapter.weight,
                    })
                    .collect(),
            }
            .normalized()
        };
        let accepted_weighted = accepted.strategy == "weighted";
        self.scheduling.baseline = Some(accepted.clone());
        self.scheduling.error = None;
        self.scheduling.failed = None;
        if let Some(engine) = self.engine.as_mut() {
            engine.mode = accepted.mode.clone();
            engine.strategy = Some(accepted.strategy.clone());
            engine.weighted = accepted_weighted;
        }
        if let Some(snapshot) = self.settings.as_mut() {
            apply_scheduling_to_settings(&mut snapshot.settings, &accepted);
        }
        if let Some(draft) = self.settings_draft.as_mut() {
            apply_scheduling_to_settings(draft, &accepted);
        }
        let pending = self
            .scheduling
            .pending
            .take()
            .filter(|pending| pending.clone().normalized() != accepted);
        if let Some(pending) = pending {
            self.scheduling.strategy = Some(pending.strategy.clone());
            self.start_scheduling_save(pending);
            return;
        }
        if reply_empty {
            self.apply_scheduling_snapshot_to_adapters(&accepted);
        } else {
            self.adapters = reply;
            self.adapters_err = None;
        }
        self.scheduling.strategy = None;
        self.scheduling.applied = true;
        self.start_load(LoadKind::Engine);
        self.start_load(LoadKind::Settings);
        self.start_load(LoadKind::Tray);
    }

    fn fail_scheduling_save(&mut self, error: String) {
        let target = self
            .scheduling
            .pending
            .take()
            .or_else(|| self.scheduling.inflight.take());
        self.scheduling.inflight = None;
        self.scheduling.pending = None;
        if let Some(baseline) = self.scheduling.baseline.clone() {
            self.apply_scheduling_snapshot_to_adapters(&baseline);
            self.scheduling.strategy = Some(baseline.strategy);
        } else {
            self.scheduling.strategy = None;
        }
        self.scheduling.error = Some(error);
        self.scheduling.failed = target;
        self.scheduling.applied = false;
    }

    fn apply_scheduling_snapshot_to_adapters(&mut self, snapshot: &SchedulingSnapshot) {
        let overrides: HashMap<&str, &SchedulingAdapterSnapshot> = snapshot
            .adapters
            .iter()
            .map(|adapter| (adapter.id.as_str(), adapter))
            .collect();
        for adapter in &mut self.adapters {
            if let Some(entry) = overrides.get(adapter.id.as_str()) {
                adapter.selected = entry.selected;
                adapter.weight = entry.weight;
            }
        }
    }

    fn adapters_for_scheduling_snapshot(&self, snapshot: &SchedulingSnapshot) -> Vec<AdapterView> {
        let overrides: HashMap<&str, &SchedulingAdapterSnapshot> = snapshot
            .adapters
            .iter()
            .map(|adapter| (adapter.id.as_str(), adapter))
            .collect();
        self.adapters
            .iter()
            .map(|adapter| {
                let mut copy = adapter.clone();
                if let Some(entry) = overrides.get(adapter.id.as_str()) {
                    copy.selected = entry.selected;
                    copy.weight = entry.weight;
                }
                copy
            })
            .collect()
    }
}

fn apply_scheduling_to_settings(settings: &mut AppSettings, accepted: &SchedulingSnapshot) {
    settings.mode = accepted.mode.clone();
    settings.strategy = Some(accepted.strategy.clone());
    settings.weighted = accepted.strategy == "weighted";
    settings.selected_adapter_ids = accepted
        .adapters
        .iter()
        .filter(|adapter| adapter.selected)
        .map(|adapter| adapter.id.clone())
        .collect();
    settings.adapter_weights = accepted
        .adapters
        .iter()
        .map(|adapter| (adapter.id.clone(), adapter.weight))
        .collect();
}
