//! Read-only routing analysis, simulation and diff state actions.

use super::*;

impl UiApp {
    pub(crate) fn routing_tools_reset(&mut self) {
        let previous = &self.routing_tools_ui;
        let drafts_generation = previous.drafts_generation.wrapping_add(1);
        let drafts_request = previous.drafts_request.wrapping_add(1);
        let sim_generation = previous.sim_generation.wrapping_add(1);
        let sim_request = previous.sim_request.wrapping_add(1);
        self.routing_tools_ui = RoutingToolsUi {
            drafts_generation,
            drafts_request,
            sim_generation,
            sim_request,
            ..RoutingToolsUi::default()
        };
    }

    pub(crate) fn routing_tools_baseline_from_drafts(
        rules: &[DraftRoutingRule],
        match_order: &str,
    ) -> RoutingDiffConfigInput {
        let order: Vec<String> = match_order.split(',').map(str::to_string).collect();
        RoutingDiffConfigInput {
            rules: Some(
                rules
                    .iter()
                    .map(|draft| RoutingDiffRule {
                        id: draft.id.clone(),
                        disabled: draft.rule.disabled,
                        priority: draft.rule.priority,
                        match_type: draft.rule.match_type.clone(),
                        value: draft.rule.value.clone(),
                        outbound: draft.rule.outbound.clone(),
                    })
                    .collect(),
            ),
            match_order: Some(order),
            default_outbound: None,
            rule_sets: None,
        }
    }

    pub(crate) fn routing_tools_set_baseline_from_saved(
        &mut self,
        rules: &[DraftRoutingRule],
        match_order: &[String],
    ) {
        let normalized = pages::normalize_match_order(match_order);
        self.routing_tools_ui.baseline =
            Some(Self::routing_tools_baseline_from_drafts(rules, &normalized));
    }

    pub(crate) fn routing_tools_draft_config(&self) -> RoutingConfigInput {
        let rules = pages::serialize_routing_rules(&self.routing_ui.rules);
        let order = pages::normalize_match_order_str(&self.routing_ui.match_order);
        RoutingConfigInput {
            rules: Some(rules),
            match_order: Some(order.split(',').map(str::to_string).collect()),
            default_outbound: None,
            rule_sets: None,
        }
    }

    pub(crate) fn routing_tools_draft_diff_config(&self) -> RoutingDiffConfigInput {
        let order = pages::normalize_match_order_str(&self.routing_ui.match_order);
        RoutingDiffConfigInput {
            rules: Some(
                self.routing_ui
                    .rules
                    .iter()
                    .map(|draft| RoutingDiffRule {
                        id: draft.id.clone(),
                        disabled: draft.rule.disabled,
                        priority: draft.rule.priority,
                        match_type: draft.rule.match_type.clone(),
                        value: draft.rule.value.clone(),
                        outbound: draft.rule.outbound.clone(),
                    })
                    .collect(),
            ),
            match_order: Some(order.split(',').map(str::to_string).collect()),
            default_outbound: None,
            rule_sets: None,
        }
    }

    pub(crate) fn routing_tools_drafts_blocked(&self) -> bool {
        self.routing_ui.rules.iter().any(|draft| {
            draft.validating || draft.error.is_some() || draft.rule.value.trim().is_empty()
        })
    }

    fn routing_tools_blocked_message(&self) -> String {
        tr(
            self.lang,
            "请先完成当前列表中的规则校验",
            "Finish validating the current rules first",
        )
        .to_string()
    }

    pub(crate) fn routing_tools_sim_input_present(&self) -> bool {
        let ui = &self.routing_tools_ui;
        !ui.sim_domain.trim().is_empty()
            || !ui.sim_ip.trim().is_empty()
            || !ui.sim_process.trim().is_empty()
    }

    pub(crate) fn routing_tools_schedule_drafts_refresh(&mut self) {
        let generation = {
            let ui = &mut self.routing_tools_ui;
            ui.drafts_generation = ui.drafts_generation.wrapping_add(1);
            ui.drafts_generation
        };
        self.start_timer(
            format!("routing-tools-drafts|{generation}"),
            Duration::from_millis(380),
        );
    }

    pub(crate) fn routing_tools_schedule_simulation(&mut self) {
        let generation = {
            let ui = &mut self.routing_tools_ui;
            ui.sim_generation = ui.sim_generation.wrapping_add(1);
            ui.sim_generation
        };
        self.start_timer(
            format!("routing-tools-simulate|{generation}"),
            Duration::from_millis(300),
        );
    }

    pub(crate) fn routing_tools_drafts_changed(&mut self) {
        self.routing_tools_schedule_drafts_refresh();
        if self.routing_tools_sim_input_present() {
            self.routing_tools_schedule_simulation();
        }
    }

    pub(crate) fn routing_tools_sim_input_changed(&mut self) {
        {
            let ui = &mut self.routing_tools_ui;
            ui.sim_request = ui.sim_request.wrapping_add(1);
            ui.sim_loading = false;
            ui.sim = None;
            ui.sim_error.clear();
        }
        if self.routing_tools_sim_input_present() {
            self.routing_tools_schedule_simulation();
        } else {
            let ui = &mut self.routing_tools_ui;
            ui.sim_generation = ui.sim_generation.wrapping_add(1);
        }
    }

    fn routing_tools_block_all(&mut self) {
        let message = self.routing_tools_blocked_message();
        let has_sim_input = self.routing_tools_sim_input_present();
        let ui = &mut self.routing_tools_ui;
        ui.drafts_request = ui.drafts_request.wrapping_add(1);
        ui.analyze_loading = false;
        ui.analyze = None;
        ui.analyze_error = message.clone();
        ui.diff_loading = false;
        ui.diff = None;
        ui.diff_error = message.clone();
        ui.sim_request = ui.sim_request.wrapping_add(1);
        ui.sim_loading = false;
        ui.sim = None;
        ui.sim_error = if has_sim_input {
            message
        } else {
            String::new()
        };
    }

    pub(crate) fn routing_tools_refresh_drafts(&mut self) {
        if self.routing_tools_drafts_blocked() {
            self.routing_tools_block_all();
            return;
        }
        if !self.connected() {
            return;
        }
        let request = {
            let ui = &mut self.routing_tools_ui;
            ui.drafts_request = ui.drafts_request.wrapping_add(1);
            ui.analyze_loading = true;
            ui.analyze_error.clear();
            ui.diff_loading = ui.baseline.is_some();
            ui.diff_error.clear();
            if ui.baseline.is_none() {
                ui.diff = None;
            }
            ui.drafts_request
        };
        let config = self.routing_tools_draft_config();
        self.start_op(OpTag::RoutingAnalyze { config, request });
        if let Some(before) = self.routing_tools_ui.baseline.clone() {
            let after = self.routing_tools_draft_diff_config();
            self.start_op(OpTag::RoutingDiff {
                before,
                after,
                request,
            });
        }
        if self.routing_tools_sim_input_present() {
            self.routing_tools_schedule_simulation();
        }
    }

    pub(crate) fn routing_tools_run_simulation(&mut self) {
        if self.routing_tools_drafts_blocked() {
            self.routing_tools_block_all();
            return;
        }
        if !self.routing_tools_sim_input_present() {
            let ui = &mut self.routing_tools_ui;
            ui.sim_request = ui.sim_request.wrapping_add(1);
            ui.sim_loading = false;
            ui.sim = None;
            ui.sim_error.clear();
            return;
        }
        let parsed = parse_routing_tools_sim_fields(
            self.lang,
            &self.routing_tools_ui.sim_domain,
            &self.routing_tools_ui.sim_ip,
            &self.routing_tools_ui.sim_process,
            &self.routing_tools_ui.sim_port,
        );
        let (domain, ip, process_name, port) = match parsed {
            Ok(values) => values,
            Err(message) => {
                let ui = &mut self.routing_tools_ui;
                ui.sim_request = ui.sim_request.wrapping_add(1);
                ui.sim_loading = false;
                ui.sim = None;
                ui.sim_error = message;
                return;
            }
        };
        if !self.connected() {
            return;
        }
        let request = {
            let ui = &mut self.routing_tools_ui;
            ui.sim_request = ui.sim_request.wrapping_add(1);
            ui.sim_loading = true;
            ui.sim = None;
            ui.sim_error.clear();
            ui.sim_request
        };
        let config = self.routing_tools_draft_config();
        self.start_op(OpTag::RoutingSimulate {
            config,
            domain,
            ip,
            process_name,
            port,
            request,
        });
    }

    pub(crate) fn routing_tools_analyze_done(
        &mut self,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.routing_tools_ui.drafts_request {
            return;
        }
        let ui = &mut self.routing_tools_ui;
        ui.analyze_loading = false;
        match decode_reply::<RoutingAnalyzeResult>(result) {
            Ok(analyze) => {
                ui.analyze = Some(analyze);
                ui.analyze_error.clear();
            }
            Err(error) => {
                ui.analyze = None;
                ui.analyze_error = error;
            }
        }
    }

    pub(crate) fn routing_tools_diff_done(
        &mut self,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.routing_tools_ui.drafts_request {
            return;
        }
        let ui = &mut self.routing_tools_ui;
        ui.diff_loading = false;
        match decode_reply::<RoutingDiffResult>(result) {
            Ok(diff) => {
                ui.diff = Some(diff);
                ui.diff_error.clear();
            }
            Err(error) => {
                ui.diff = None;
                ui.diff_error = error;
            }
        }
    }

    pub(crate) fn routing_tools_simulate_done(
        &mut self,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.routing_tools_ui.sim_request {
            return;
        }
        let ui = &mut self.routing_tools_ui;
        ui.sim_loading = false;
        match decode_reply::<RoutingSimulateResult>(result) {
            Ok(sim) => {
                ui.sim = Some(sim);
                ui.sim_error.clear();
            }
            Err(error) => {
                ui.sim = None;
                ui.sim_error = error;
            }
        }
    }
}
