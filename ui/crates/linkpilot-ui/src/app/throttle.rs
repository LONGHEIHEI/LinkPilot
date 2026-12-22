//! Background throttling policy for hidden, minimized and unfocused windows.
//!
//! Polling cadence, animation/repaint decisions and deferred background
//! refreshes all derive from one small state machine so every page agrees on
//! the current window activity. Engine, backend and tray work stay untouched;
//! only UI refresh and decoration slow down or pause in the background.

use super::*;

/// Connections live-list refresh cadence while the window is active.
pub(crate) const CONNECTIONS_POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// DNS resolution history refresh cadence while the window is active.
pub(crate) const DNS_RECORDS_POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// Nonessential poll intervals are stretched by this factor while unfocused.
pub(crate) const UNFOCUSED_POLL_MULTIPLIER: u32 = 4;

/// How much background work the window currently allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WindowActivity {
    /// Visible, not minimized and focused: normal cadence and animations.
    #[default]
    Active,
    /// Visible but unfocused: slow nonessential polling, no animations.
    Unfocused,
    /// Hidden in the tray or minimized: pause nonessential polling/animations.
    Paused,
}

impl WindowActivity {
    /// Delay for a nonessential poll at this activity, or `None` when paused.
    pub(crate) fn poll_delay(self, base: Duration) -> Option<Duration> {
        match self {
            Self::Active => Some(base),
            Self::Unfocused => Some(base * UNFOCUSED_POLL_MULTIPLIER),
            Self::Paused => None,
        }
    }

    /// Animated controls (spinners, theme transitions) only run when active.
    pub(crate) fn animations_enabled(self) -> bool {
        matches!(self, Self::Active)
    }

    /// Event-driven background refreshes wait until the window is active.
    pub(crate) fn defers_background_refresh(self) -> bool {
        !matches!(self, Self::Active)
    }

    pub(crate) fn is_paused(self) -> bool {
        matches!(self, Self::Paused)
    }
}

/// Latest window facts observed from CPUI's `update` and frame callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowObservation {
    pub visible: bool,
    pub minimized: bool,
    pub focused: bool,
}

impl Default for WindowObservation {
    fn default() -> Self {
        Self {
            visible: true,
            minimized: false,
            focused: true,
        }
    }
}

impl WindowObservation {
    pub(crate) fn activity(self) -> WindowActivity {
        if !self.visible || self.minimized {
            WindowActivity::Paused
        } else if !self.focused {
            WindowActivity::Unfocused
        } else {
            WindowActivity::Active
        }
    }
}

/// Result of an observation, used to refresh or reschedule only on changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ThrottleTransition {
    pub previous: WindowActivity,
    pub current: WindowActivity,
}

impl ThrottleTransition {
    pub(crate) fn changed(self) -> bool {
        self.previous != self.current
    }

    /// Becoming active, or resuming from hidden/minimized, forces one fresh
    /// page refresh. Losing focus only slows the cadence and does not.
    pub(crate) fn needs_refresh(self) -> bool {
        if !self.changed() {
            return false;
        }
        match self.current {
            WindowActivity::Active => true,
            WindowActivity::Unfocused => self.previous == WindowActivity::Paused,
            WindowActivity::Paused => false,
        }
    }
}

/// Single source of truth for the window's throttling state.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackgroundThrottle {
    observation: WindowObservation,
}

impl BackgroundThrottle {
    pub(crate) fn activity(&self) -> WindowActivity {
        self.observation.activity()
    }

    pub(crate) fn observe_focus(&mut self, focused: bool) -> ThrottleTransition {
        self.update(WindowObservation {
            focused,
            ..self.observation
        })
    }

    /// A rendered frame proves the window is visible and not minimized; focus
    /// comes from CPUI's window state.
    pub(crate) fn observe_frame(&mut self, focused: bool) -> ThrottleTransition {
        if self.observation.visible && !self.observation.minimized {
            return self.observe_focus(focused);
        }
        self.update(WindowObservation {
            visible: true,
            minimized: false,
            focused,
        })
    }

    pub(crate) fn observe_window_state(
        &mut self,
        visible: bool,
        minimized: bool,
    ) -> ThrottleTransition {
        self.update(WindowObservation {
            visible,
            minimized,
            ..self.observation
        })
    }

    fn update(&mut self, next: WindowObservation) -> ThrottleTransition {
        let previous = self.activity();
        self.observation = next;
        ThrottleTransition {
            previous,
            current: self.activity(),
        }
    }
}

impl UiApp {
    pub(crate) fn window_activity(&self) -> WindowActivity {
        self.throttle.activity()
    }

    pub(crate) fn animations_enabled(&self) -> bool {
        self.window_activity().animations_enabled()
    }

    pub(crate) fn poll_delay(&self, base: Duration) -> Option<Duration> {
        self.window_activity().poll_delay(base)
    }

    pub(crate) fn observe_window_frame(&mut self, focused: bool) {
        let transition = self.throttle.observe_frame(focused);
        self.apply_throttle_transition(transition);
    }

    pub(crate) fn observe_window_state(&mut self, visible: bool, minimized: bool) {
        let transition = self.throttle.observe_window_state(visible, minimized);
        self.apply_throttle_transition(transition);
    }

    fn apply_throttle_transition(&mut self, transition: ThrottleTransition) {
        if !transition.changed() {
            return;
        }
        if transition.needs_refresh() {
            // Reload the current page on the next frame; page enter hooks
            // restart their own loads and polls at the restored cadence.
            self.last_loaded_page = None;
            self.overview_poll.cancel();
            self.connections_ui.poll_generation =
                self.connections_ui.poll_generation.wrapping_add(1);
            self.dns_records_ui.poll_generation =
                self.dns_records_ui.poll_generation.wrapping_add(1);
            self.flush_deferred_refreshes();
        } else {
            // Cadence changed without a restore (focus loss, pause, or resume
            // without focus): replace outstanding timers with the new delay.
            self.overview_poll.cancel();
            self.overview_schedule_poll();
            self.connections_schedule_poll();
            self.dns_records_schedule_poll();
        }
    }

    pub(crate) fn request_logs_refresh(&mut self) {
        if self.window_activity().defers_background_refresh() {
            self.logs_refresh_pending = true;
            return;
        }
        self.logs_refresh_pending = false;
        self.start_load(LoadKind::Logs);
    }

    fn flush_deferred_refreshes(&mut self) {
        if !self.window_activity().defers_background_refresh() && self.logs_refresh_pending {
            self.logs_refresh_pending = false;
            self.start_load(LoadKind::Logs);
        }
    }
}
