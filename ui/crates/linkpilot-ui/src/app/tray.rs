//! Tray menu/signature helpers and backend shutdown on drop.

use super::*;

impl UiApp {
    pub(crate) fn tray_menu(&self) -> TrayMenu {
        let lang = self.lang;
        let ready = self.connected();
        let busy = self.engine_busy.is_some();
        let phase = self.engine_phase();
        TrayMenu::new()
            .item(TrayItem::new(
                "show",
                tr(lang, "显示 LinkPilot", "Show LinkPilot"),
            ))
            .separator()
            .item(
                TrayItem::new("start", tr(lang, "启动引擎", "Start engine"))
                    .disabled(!ready || busy || phase == "running"),
            )
            .item(
                TrayItem::new("stop", tr(lang, "停止引擎", "Stop engine"))
                    .disabled(!ready || busy || phase != "running"),
            )
            .separator()
            .item(TrayItem::new("quit", tr(lang, "退出", "Quit")))
    }

    pub(crate) fn tray_signature(&self) -> u8 {
        let zh = u8::from(self.lang == Lang::Zh);
        let ready = u8::from(self.connected());
        let running = u8::from(self.engine_phase() == "running");
        let busy = u8::from(self.engine_busy.is_some());
        zh | (ready << 1) | (running << 2) | (busy << 3)
    }

    pub(crate) fn engine_phase(&self) -> &str {
        self.engine
            .as_ref()
            .map(|engine| engine.phase.as_str())
            .or_else(|| self.tray_status.as_ref().map(|tray| tray.phase.as_str()))
            .unwrap_or_default()
    }
}

impl Drop for UiApp {
    fn drop(&mut self) {
        self.shutdown_backend_sync();
    }
}
