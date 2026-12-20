//! Windows DWM material integration for the CPUI desktop shell.
//!
//! Only this process's own main-window `HWND` is ever touched, obtained from
//! CPUI's `Ui::window_handle()`. The module never enumerates windows, changes
//! global DWM settings or touches other applications. When the host Windows
//! build does not support system backdrops (Windows 10 or early Windows 11),
//! the requested material degrades to an opaque window instead of failing.
//!
//! Visual acceptance of DWM materials must be performed on a local desktop
//! (RDP sessions may not composite Mica/Acrylic); the returned report is
//! surfaced in the Appearance page for diagnostics.

use cpui::Ui;

/// Requested window material from the appearance settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMaterial {
    Opaque,
    Mica,
    MicaAlt,
    Acrylic,
    Transparent,
}

impl WindowMaterial {
    /// Parses the persisted `material` key. Unknown values degrade to opaque.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "mica" | "mica-main" | "mainwindow" => Self::Mica,
            "mica-alt" | "mica_alt" | "mica-tabbed" | "tabbed" | "tabbedwindow" => Self::MicaAlt,
            "acrylic" | "transient" | "transientwindow" => Self::Acrylic,
            "transparent" => Self::Transparent,
            "solid" | "opaque" | "none" | "" => Self::Opaque,
            _ => Self::Opaque,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opaque => "solid",
            Self::Mica => "mica",
            Self::MicaAlt => "mica-alt",
            Self::Acrylic => "acrylic",
            Self::Transparent => "transparent",
        }
    }

    /// Whether the material needs a DWM system backdrop (`DWMWA_SYSTEMBACKDROP_TYPE`).
    pub fn needs_backdrop(self) -> bool {
        matches!(self, Self::Mica | Self::MicaAlt | Self::Acrylic)
    }

    pub fn is_translucent(self) -> bool {
        !matches!(self, Self::Opaque)
    }

    /// `DWM_SYSTEMBACKDROP_TYPE` value. Windows 11 22H2+ understands these;
    /// older builds return a failing HRESULT and we fall back to opaque.
    pub fn backdrop_type(self) -> i32 {
        match self {
            // DWMSBT_NONE
            Self::Opaque | Self::Transparent => 1,
            // DWMSBT_MAINWINDOW (Mica)
            Self::Mica => 2,
            // DWMSBT_TRANSIENTWINDOW (Acrylic)
            Self::Acrylic => 3,
            // DWMSBT_TABBEDWINDOW (Mica Alt)
            Self::MicaAlt => 4,
        }
    }
}

/// Everything needed to apply one DWM update to our own window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DwmPlan {
    pub material: WindowMaterial,
    pub dark: bool,
    pub accent_rgb: u32,
    /// `DWMWCP_ROUND` (2). Rounded corners are a Windows 11 feature; older
    /// builds reject the attribute and keep square corners.
    pub corner_preference: i32,
}

impl DwmPlan {
    pub fn new(material: WindowMaterial, dark: bool, accent_rgb: u32) -> Self {
        Self {
            material,
            dark,
            accent_rgb: accent_rgb & 0x00ff_ffff,
            corner_preference: 2,
        }
    }

    /// COLORREF (0x00BBGGRR) derived from an RGB accent color.
    pub fn border_colorref(&self) -> u32 {
        let r = (self.accent_rgb >> 16) & 0xff;
        let g = (self.accent_rgb >> 8) & 0xff;
        let b = self.accent_rgb & 0xff;
        (b << 16) | (g << 8) | r
    }

    /// Stable cache key used by the shell to avoid redundant attribute calls.
    pub fn key(&self) -> String {
        format!(
            "{}|{}|{:06X}|{}",
            self.material.as_str(),
            self.dark,
            self.accent_rgb,
            self.corner_preference
        )
    }
}

/// One `DwmSetWindowAttribute` / frame call result for diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwmEntry {
    pub name: &'static str,
    pub value: String,
    pub hr: i64,
    pub ok: bool,
}

impl DwmEntry {
    pub fn line(&self) -> String {
        format!("{}={} -> {}", self.name, self.value, hr_text(self.hr))
    }
}

/// Outcome of applying a material. `effective` is what the UI theme should
/// assume: when `fallback_opaque` is true the caller must paint an opaque
/// background instead of relying on the DWM backdrop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwmApplyReport {
    pub requested: WindowMaterial,
    pub effective: WindowMaterial,
    pub fallback_opaque: bool,
    pub backend: &'static str,
    pub entries: Vec<DwmEntry>,
    pub messages: Vec<String>,
}

impl DwmApplyReport {
    pub fn noop(
        requested: WindowMaterial,
        backend: &'static str,
        reason: impl Into<String>,
    ) -> Self {
        let (effective, fallback_opaque) = effective_material(requested, false);
        let mut messages = vec![reason.into()];
        if fallback_opaque {
            messages.push(format!(
                "requested material '{}' is unavailable; using opaque fallback",
                requested.as_str()
            ));
        }
        Self {
            requested,
            effective,
            fallback_opaque,
            backend,
            entries: Vec::new(),
            messages,
        }
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(format!(
            "backend={} requested={} effective={}{}",
            self.backend,
            self.requested.as_str(),
            self.effective.as_str(),
            if self.fallback_opaque {
                " (opaque fallback)"
            } else {
                ""
            }
        ));
        for entry in &self.entries {
            lines.push(entry.line());
        }
        lines.extend(self.messages.iter().cloned());
        lines
    }

    pub fn summary(&self) -> String {
        if self.fallback_opaque {
            format!(
                "{} -> 纯色回退 ({})",
                self.requested.as_str(),
                self.effective.as_str()
            )
        } else {
            format!("{} -> {}", self.requested.as_str(), self.effective.as_str())
        }
    }
}

/// Resolves the effective material given whether the backdrop call succeeded.
/// DWM backdrop materials degrade to opaque; `Transparent` and `Opaque` do not
/// require a system backdrop.
pub fn effective_material(requested: WindowMaterial, backdrop_ok: bool) -> (WindowMaterial, bool) {
    if requested.needs_backdrop() && !backdrop_ok {
        (WindowMaterial::Opaque, true)
    } else {
        (requested, false)
    }
}

/// Formats an HRESULT/Win32 error code for the diagnostics log.
pub fn hr_text(hr: i64) -> String {
    let code = hr as u32;
    let message = match code {
        0x0000_0000 => "S_OK",
        0x8000_4005 => "E_FAIL",
        0x8000_4006 => "E_HANDLE",
        0x8000_400E => "E_OUTOFMEMORY",
        0x8007_0005 => "E_ACCESSDENIED",
        0x8007_0006 => "ERROR_INVALID_HANDLE",
        0x8007_000E => "ERROR_NOT_ENOUGH_MEMORY",
        0x8007_0032 => "ERROR_NOT_SUPPORTED",
        0x8007_0057 => "E_INVALIDARG",
        0x8004_0111 => "CLASS_E_CLASSNOTAVAILABLE",
        0x8004_0154 => "REGDB_E_CLASSNOTREG",
        0x8004_0183 => "RPC_E_CHANGED_MODE",
        _ => {
            if code & 0x8000_0000 != 0 {
                return format!("0x{code:08X}");
            }
            return format!("0x{code:08X} ({})", hr);
        }
    };
    format!("0x{code:08X} ({message})")
}

/// Applies the plan to this process's own CPUI window HWND.
pub fn apply(ui: &Ui<'_>, plan: &DwmPlan) -> DwmApplyReport {
    #[cfg(windows)]
    {
        windows_impl::apply(ui, plan)
    }
    #[cfg(not(windows))]
    {
        let _ = (ui, plan);
        DwmApplyReport::noop(
            plan.material,
            "noop",
            "DWM materials are Windows-only; CPUI renders an opaque fallback on this platform",
        )
    }
}

/// Re-clears `WS_CAPTION` if winit restored it after a show/flag change. It
/// would let DWM paint a native caption over our CPUI title bar.
pub fn enforce_borderless(ui: &Ui<'_>) {
    #[cfg(windows)]
    {
        windows_impl::enforce_borderless(ui);
    }
    #[cfg(not(windows))]
    {
        let _ = ui;
    }
}

#[cfg(windows)]
mod windows_impl {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use cpui::Ui;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows_sys::Win32::UI::Controls::MARGINS;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
    };

    use super::{effective_material, DwmApplyReport, DwmEntry, DwmPlan};

    fn own_hwnd(ui: &Ui<'_>) -> Result<HWND, String> {
        let raw = ui
            .window_handle()
            .map(|handle| handle.as_raw())
            .map_err(|error| {
                format!("window_handle: could not obtain native handle ({error:?})")
            })?;
        match raw {
            RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get() as HWND),
            _ => Err("window_handle: not a Win32 HWND".into()),
        }
    }

    fn clear_caption(hwnd: HWND) -> (u32, u32) {
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 };
        let next = style & !WS_CAPTION;
        if next != style {
            unsafe {
                SetWindowLongPtrW(hwnd, GWL_STYLE, next as isize);
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        (style, next)
    }

    fn set_i32(hwnd: HWND, attribute: i32, value: i32) -> i64 {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&value as *const i32).cast(),
                std::mem::size_of_val(&value) as u32,
            ) as i64
        }
    }

    pub(super) fn apply(ui: &Ui<'_>, plan: &DwmPlan) -> DwmApplyReport {
        let hwnd = match own_hwnd(ui) {
            Ok(hwnd) => hwnd,
            Err(reason) => {
                return DwmApplyReport::noop(plan.material, "dwm", reason);
            }
        };
        let mut report = DwmApplyReport {
            requested: plan.material,
            effective: plan.material,
            fallback_opaque: false,
            backend: "dwm",
            entries: Vec::new(),
            messages: Vec::new(),
        };

        let (style, borderless) = clear_caption(hwnd);
        report.entries.push(DwmEntry {
            name: "GWL_STYLE",
            value: format!("0x{style:08X}->0x{borderless:08X} (WS_CAPTION cleared)"),
            hr: 0,
            ok: true,
        });

        let dark = i32::from(plan.dark);
        let hr_dark = set_i32(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark);
        report.entries.push(DwmEntry {
            name: "DWMWA_USE_IMMERSIVE_DARK_MODE(20)",
            value: dark.to_string(),
            hr: hr_dark,
            ok: hr_dark >= 0,
        });
        if hr_dark < 0 {
            report
                .messages
                .push("沉浸式深色标题栏不受支持（不影响 CPUI 自绘主题）".into());
        }

        let mut backdrop_ok = !plan.material.needs_backdrop();
        if plan.material.needs_backdrop() {
            let hr = set_i32(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                plan.material.backdrop_type(),
            );
            backdrop_ok = hr >= 0;
            report.entries.push(DwmEntry {
                name: "DWMWA_SYSTEMBACKDROP_TYPE(38)",
                value: format!(
                    "{} ({})",
                    plan.material.backdrop_type(),
                    plan.material.as_str()
                ),
                hr,
                ok: backdrop_ok,
            });
            if backdrop_ok {
                let margins = MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                };
                let hr_extend = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) } as i64;
                report.entries.push(DwmEntry {
                    name: "DwmExtendFrameIntoClientArea(-1,-1,-1,-1)",
                    value: "sheet-of-glass".into(),
                    hr: hr_extend,
                    ok: hr_extend >= 0,
                });
                if hr_extend < 0 {
                    backdrop_ok = false;
                    // Reset so DWM does not keep a partial backdrop.
                    let _ = set_i32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, 1);
                }
            }
        } else {
            // Opaque and transparent both explicitly disable a previously set
            // backdrop (for example after saving a new material at runtime).
            let hr = set_i32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, 1);
            report.entries.push(DwmEntry {
                name: "DWMWA_SYSTEMBACKDROP_TYPE(38)",
                value: format!("1 ({})", plan.material.as_str()),
                hr,
                ok: hr >= 0,
            });
            // Windows 10 rejects this attribute; that only means no backdrop
            // existed to clear, so do not degrade transparent/solid windows.
        }

        let (effective, fallback) = effective_material(plan.material, backdrop_ok);
        report.effective = effective;
        report.fallback_opaque = fallback;
        if fallback {
            report.messages.push(format!(
                "系统不支持请求的材质，已回退为纯色窗口（{}）",
                effective.as_str()
            ));
        }

        let hr_corner = set_i32(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, plan.corner_preference);
        report.entries.push(DwmEntry {
            name: "DWMWA_WINDOW_CORNER_PREFERENCE(33)",
            value: plan.corner_preference.to_string(),
            hr: hr_corner,
            ok: hr_corner >= 0,
        });
        if hr_corner < 0 {
            report
                .messages
                .push("圆角偏好不受支持（Windows 11 之前版本）".into());
        }

        let hr_border = set_i32(hwnd, DWMWA_BORDER_COLOR, plan.border_colorref() as i32);
        report.entries.push(DwmEntry {
            name: "DWMWA_BORDER_COLOR(34)",
            value: format!("0x{:06X}", plan.border_colorref()),
            hr: hr_border,
            ok: hr_border >= 0,
        });

        report
    }

    pub(super) fn enforce_borderless(ui: &Ui<'_>) {
        let Ok(hwnd) = own_hwnd(ui) else {
            return;
        };
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 };
        if style & WS_CAPTION != 0 {
            let _ = clear_caption(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_materials_and_falls_back_to_opaque() {
        assert_eq!(WindowMaterial::parse("mica"), WindowMaterial::Mica);
        assert_eq!(WindowMaterial::parse(" MICA-ALT "), WindowMaterial::MicaAlt);
        assert_eq!(WindowMaterial::parse("acrylic"), WindowMaterial::Acrylic);
        assert_eq!(
            WindowMaterial::parse("transparent"),
            WindowMaterial::Transparent
        );
        assert_eq!(WindowMaterial::parse("solid"), WindowMaterial::Opaque);
        assert_eq!(WindowMaterial::parse("opaque"), WindowMaterial::Opaque);
        assert_eq!(
            WindowMaterial::parse("unknown-material"),
            WindowMaterial::Opaque
        );
    }

    #[test]
    fn maps_materials_to_dwm_backdrop_values() {
        assert_eq!(WindowMaterial::Opaque.backdrop_type(), 1);
        assert_eq!(WindowMaterial::Mica.backdrop_type(), 2);
        assert_eq!(WindowMaterial::Acrylic.backdrop_type(), 3);
        assert_eq!(WindowMaterial::MicaAlt.backdrop_type(), 4);
        assert_eq!(WindowMaterial::Transparent.backdrop_type(), 1);
        assert!(WindowMaterial::Mica.needs_backdrop());
        assert!(WindowMaterial::MicaAlt.needs_backdrop());
        assert!(WindowMaterial::Acrylic.needs_backdrop());
        assert!(!WindowMaterial::Opaque.needs_backdrop());
        assert!(!WindowMaterial::Transparent.needs_backdrop());
    }

    #[test]
    fn unsupported_backdrop_degrades_translucent_materials_to_opaque() {
        assert_eq!(
            effective_material(WindowMaterial::Mica, false),
            (WindowMaterial::Opaque, true)
        );
        assert_eq!(
            effective_material(WindowMaterial::Acrylic, false),
            (WindowMaterial::Opaque, true)
        );
        assert_eq!(
            effective_material(WindowMaterial::MicaAlt, false),
            (WindowMaterial::Opaque, true)
        );
        assert_eq!(
            effective_material(WindowMaterial::Mica, true),
            (WindowMaterial::Mica, false)
        );
        // Transparent/solid do not require a DWM backdrop.
        assert_eq!(
            effective_material(WindowMaterial::Transparent, false),
            (WindowMaterial::Transparent, false)
        );
        assert_eq!(
            effective_material(WindowMaterial::Opaque, false),
            (WindowMaterial::Opaque, false)
        );
    }

    #[test]
    fn plan_border_color_and_cache_key_are_stable() {
        let plan = DwmPlan::new(WindowMaterial::Mica, true, 0x1677D2);
        assert_eq!(plan.border_colorref(), 0x00D27716);
        assert_eq!(plan.key(), "mica|true|1677D2|2");
        let opaque = DwmApplyReport::noop(WindowMaterial::Mica, "noop", "unsupported");
        assert!(opaque.fallback_opaque);
        assert_eq!(opaque.effective, WindowMaterial::Opaque);
        assert!(opaque
            .lines()
            .iter()
            .any(|line| line.contains("opaque fallback")));
    }

    #[test]
    fn formats_known_and_unknown_hresults() {
        assert_eq!(hr_text(0), "0x00000000 (S_OK)");
        assert_eq!(hr_text(0x8007_0057u32 as i64), "0x80070057 (E_INVALIDARG)");
        assert!(hr_text(0x8123_4567u32 as i64).contains("0x81234567"));
    }
}
