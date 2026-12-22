//! Rule set loading, entry paging and subscription mutation handlers.

use super::*;

impl UiApp {
    // ---- Rule sets -------------------------------------------------------

    pub(crate) fn load_rulesets(&mut self) {
        if !self.connected() {
            return;
        }
        let ui = &mut self.rulesets_ui;
        ui.loading = true;
        ui.load_failed = false;
        ui.load_error.clear();
        self.start_load(LoadKind::RuleSets);
    }

    pub(crate) fn rulesets_apply_list(&mut self, result: Result<Value, IpcError>, from_load: bool) {
        match decode_reply::<Vec<RuleSet>>(result) {
            Ok(sets) => self.rulesets_apply_sets(sets),
            Err(error) => {
                if from_load {
                    let ui = &mut self.rulesets_ui;
                    ui.loading = false;
                    ui.loaded_once = true;
                    ui.load_failed = true;
                    ui.load_error = error;
                }
            }
        }
    }

    pub(crate) fn rulesets_apply_sets(&mut self, sets: Vec<RuleSet>) {
        let selected_present = {
            let ui = &mut self.rulesets_ui;
            ui.sets = sets;
            ui.loading = false;
            ui.load_failed = false;
            ui.load_error.clear();
            ui.loaded_once = true;
            if !ui.selected_id.is_empty() && !ui.sets.iter().any(|set| set.id == ui.selected_id) {
                ui.selected_id.clear();
                ui.content = None;
                ui.content_error.clear();
                ui.content_loading = false;
                ui.entries_seq += 1;
                false
            } else {
                !ui.selected_id.is_empty()
            }
        };
        if selected_present {
            self.rulesets_entries_changed();
        }
    }

    pub(crate) fn rulesets_entries_changed(&mut self) {
        let seq = {
            let ui = &mut self.rulesets_ui;
            ui.entries_seq += 1;
            ui.content = None;
            ui.content_error.clear();
            let exists = ui.sets.iter().any(|set| set.id == ui.selected_id);
            if ui.selected_id.is_empty() || !exists {
                ui.content_loading = false;
                return;
            }
            ui.content_loading = true;
            ui.entries_seq
        };
        self.start_timer(
            format!("rulesets-entries|{seq}"),
            Duration::from_millis(180),
        );
    }

    pub(crate) fn rulesets_choose(&mut self, id: &str) {
        let ui = &mut self.rulesets_ui;
        if ui.selected_id == id {
            ui.selected_id.clear();
        } else {
            ui.selected_id = id.to_string();
        }
        ui.query.clear();
        ui.page = 0;
        self.rulesets_entries_changed();
    }

    pub(crate) fn rulesets_set_query(&mut self, query: String) {
        if self.rulesets_ui.query == query {
            return;
        }
        self.rulesets_ui.query = query;
        self.rulesets_ui.page = 0;
        self.rulesets_entries_changed();
    }

    pub(crate) fn rulesets_set_page(&mut self, page: usize) {
        if self.rulesets_ui.page == page {
            return;
        }
        self.rulesets_ui.page = page;
        self.rulesets_entries_changed();
    }

    pub(crate) fn rulesets_refresh_meta(&mut self) {
        self.start_op(OpTag::RoutingMeta {
            request: None,
            quiet: false,
        });
    }

    pub(crate) fn rulesets_add_subscription(&mut self) {
        let ui = &self.rulesets_ui;
        if ui.loading
            || ui.load_failed
            || !ui.busy_id.is_empty()
            || !pages::ruleset_priority_valid(&ui.draft_priority)
            || ui.draft_name.trim().is_empty()
            || ui.draft_url.trim().is_empty()
        {
            return;
        }
        let priority = ui.draft_priority.parse::<i32>().unwrap_or(0);
        let mut sets = ui.sets.clone();
        sets.push(RuleSet {
            id: String::new(),
            name: ui.draft_name.trim().to_string(),
            url: ui.draft_url.trim().to_string(),
            outbound: ui.draft_outbound.clone(),
            priority,
            ..RuleSet::default()
        });
        let payload: Vec<Value> = sets.iter().map(pages::ruleset_to_value).collect();
        let ui = &mut self.rulesets_ui;
        ui.busy_id = "draft".into();
        ui.notice = None;
        self.start_op(OpTag::RuleSetsSave {
            sets: payload,
            kind: RulesetSaveKind::Add,
        });
    }

    pub(crate) fn rulesets_toggle(&mut self, id: &str) {
        if !self.rulesets_ui.busy_id.is_empty() {
            return;
        }
        if !self.rulesets_ui.sets.iter().any(|set| set.id == id) {
            return;
        }
        let mut sets = self.rulesets_ui.sets.clone();
        for set in &mut sets {
            if set.id == id {
                set.disabled = !set.disabled;
            }
        }
        let payload: Vec<Value> = sets.iter().map(pages::ruleset_to_value).collect();
        self.rulesets_ui.busy_id = id.to_string();
        self.rulesets_ui.notice = None;
        self.start_op(OpTag::RuleSetsSave {
            sets: payload,
            kind: RulesetSaveKind::Toggle,
        });
    }

    pub(crate) fn rulesets_update(&mut self, id: &str) {
        if !self.rulesets_ui.busy_id.is_empty() || id.is_empty() {
            return;
        }
        self.rulesets_ui.busy_id = id.to_string();
        self.rulesets_ui.notice = None;
        self.start_op(OpTag::RuleSetsUpdate { id: id.to_string() });
    }

    pub(crate) fn rulesets_open_delete(&mut self, set: &RuleSet) {
        self.rulesets_ui.delete_error.clear();
        self.rulesets_ui.delete_target = Some(set.clone());
    }

    pub(crate) fn rulesets_remove_target(&mut self) {
        if !self.rulesets_ui.busy_id.is_empty() {
            return;
        }
        let Some(target) = self.rulesets_ui.delete_target.clone() else {
            return;
        };
        let sets: Vec<RuleSet> = self
            .rulesets_ui
            .sets
            .iter()
            .filter(|set| set.id != target.id)
            .cloned()
            .collect();
        let payload: Vec<Value> = sets.iter().map(pages::ruleset_to_value).collect();
        let ui = &mut self.rulesets_ui;
        ui.delete_error.clear();
        ui.busy_id = target.id.clone();
        ui.notice = None;
        self.start_op(OpTag::RuleSetsSave {
            sets: payload,
            kind: RulesetSaveKind::Delete,
        });
    }

    pub(crate) fn rulesets_save_done(
        &mut self,
        kind: RulesetSaveKind,
        result: Result<Value, IpcError>,
    ) {
        let lang = self.lang;
        match decode_reply::<Vec<RuleSet>>(result) {
            Ok(saved) => {
                let mut notice = None;
                match &kind {
                    RulesetSaveKind::Add => {
                        let ui = &mut self.rulesets_ui;
                        ui.draft_name.clear();
                        ui.draft_url.clear();
                        ui.draft_outbound = "direct".into();
                        ui.draft_priority = "0".into();
                        notice = Some((
                            true,
                            tr(lang, "规则集已保存。", "Rule sets saved.").to_string(),
                        ));
                    }
                    RulesetSaveKind::Toggle => {}
                    RulesetSaveKind::Delete => {
                        let ui = &mut self.rulesets_ui;
                        ui.delete_target = None;
                        ui.delete_error.clear();
                        ui.query.clear();
                        ui.page = 0;
                    }
                }
                {
                    let ui = &mut self.rulesets_ui;
                    ui.busy_id.clear();
                    ui.notice = notice;
                }
                self.rulesets_apply_sets(saved);
                self.rulesets_refresh_meta();
            }
            Err(error) => {
                self.rulesets_ui.busy_id.clear();
                match kind {
                    RulesetSaveKind::Delete => {
                        self.rulesets_ui.delete_error = error;
                    }
                    _ => {
                        let message = tr(
                            lang,
                            "保存规则集失败：{error}",
                            "Failed to save rule sets: {error}",
                        )
                        .replace("{error}", &error);
                        self.rulesets_ui.notice = Some((false, message));
                    }
                }
            }
        }
    }

    pub(crate) fn rulesets_update_done(&mut self, id: String, result: Result<Value, IpcError>) {
        let lang = self.lang;
        match decode_reply::<Vec<RuleSet>>(result) {
            Ok(saved) => {
                {
                    let ui = &mut self.rulesets_ui;
                    ui.busy_id.clear();
                    ui.selected_id = id;
                    ui.page = 0;
                    ui.notice = Some((
                        true,
                        tr(
                            lang,
                            "规则集已更新并热加载。",
                            "Rule set updated and hot-reloaded.",
                        )
                        .to_string(),
                    ));
                }
                self.rulesets_apply_sets(saved);
                self.rulesets_refresh_meta();
            }
            Err(error) => {
                {
                    let ui = &mut self.rulesets_ui;
                    ui.busy_id.clear();
                    ui.notice = Some((
                        false,
                        tr(
                            lang,
                            "更新规则集失败：{error}",
                            "Failed to update the rule set: {error}",
                        )
                        .replace("{error}", &error),
                    ));
                }
                self.load_rulesets();
            }
        }
    }

    pub(crate) fn rulesets_entries_done(
        &mut self,
        id: String,
        seq: u64,
        result: Result<Value, IpcError>,
    ) {
        if seq != self.rulesets_ui.entries_seq || self.rulesets_ui.selected_id != id {
            return;
        }
        match decode_reply::<RuleSetEntries>(result) {
            Ok(entries) => {
                let ui = &mut self.rulesets_ui;
                ui.content = Some(entries);
                ui.content_error.clear();
                ui.content_loading = false;
            }
            Err(error) => {
                let ui = &mut self.rulesets_ui;
                ui.content = None;
                ui.content_error = error;
                ui.content_loading = false;
            }
        }
    }
}
