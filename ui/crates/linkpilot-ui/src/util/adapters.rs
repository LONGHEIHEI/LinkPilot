//! Adapter visibility helpers shared by pages that list or select adapters.

use linkpilot_ipc::AdapterView;

/// Whether an adapter is shown under the "hide virtual adapters" preference.
/// Physical adapters always stay visible; virtual adapters are hidden only
/// while the preference is enabled.
pub fn adapter_visible(adapter: &AdapterView, hide_virtual: bool) -> bool {
    !hide_virtual || !adapter.is_virtual
}

/// Adapters to display in selection lists. The full adapter list is still
/// submitted when saving so hidden virtual adapters keep their selection and
/// weights.
pub fn visible_adapters(adapters: &[AdapterView], hide_virtual: bool) -> Vec<AdapterView> {
    adapters
        .iter()
        .filter(|adapter| adapter_visible(adapter, hide_virtual))
        .cloned()
        .collect()
}

/// Indices into the original list for adapters that remain visible. Pages that
/// mutate the shared adapter list use this to map display rows back safely.
pub fn visible_adapter_indices(adapters: &[AdapterView], hide_virtual: bool) -> Vec<usize> {
    adapters
        .iter()
        .enumerate()
        .filter(|(_, adapter)| adapter_visible(adapter, hide_virtual))
        .map(|(index, _)| index)
        .collect()
}

/// Number of adapters hidden by the preference (always zero when disabled).
pub fn hidden_adapter_count(adapters: &[AdapterView], hide_virtual: bool) -> usize {
    if hide_virtual {
        adapters.iter().filter(|adapter| adapter.is_virtual).count()
    } else {
        0
    }
}

/// Number of selected adapters hidden by the preference (always zero when
/// disabled). Hidden selections stay persisted and are reported to the user.
pub fn hidden_selected_adapter_count(adapters: &[AdapterView], hide_virtual: bool) -> usize {
    if hide_virtual {
        adapters
            .iter()
            .filter(|adapter| adapter.is_virtual && adapter.selected)
            .count()
    } else {
        0
    }
}
