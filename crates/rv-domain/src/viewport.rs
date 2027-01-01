use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum ZoomMode {
    #[default]
    FitToWindow,
    ActualPixels,
    Custom(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BackdropMode {
    #[default]
    Checkerboard,
    Dark,
    Light,
}

impl BackdropMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Checkerboard => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::Checkerboard,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn resolve_is_dark(self, os_is_dark: bool) -> bool {
        match self {
            Self::System => os_is_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppMode {
    #[default]
    Viewer,
    Library,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibrarySortBy {
    #[default]
    NameNatural,
    FileSizeDesc,
    ModifiedDesc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlaybackSpeed {
    Half,
    #[default]
    Normal,
    Fast15,
    Double,
}

impl PlaybackSpeed {
    pub fn multiplier(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::Normal => 1.0,
            Self::Fast15 => 1.5,
            Self::Double => 2.0,
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::Half => Self::Normal,
            Self::Normal => Self::Fast15,
            Self::Fast15 => Self::Double,
            Self::Double => Self::Half,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomState {
    pub mode: ZoomMode,
    pub pan_x: f32,
    pub pan_y: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
}

impl Default for ZoomState {
    fn default() -> Self {
        Self {
            mode: ZoomMode::FitToWindow,
            pan_x: 0.0,
            pan_y: 0.0,
            min_zoom: 0.05,
            max_zoom: 32.0,
        }
    }
}

impl ZoomState {
    pub fn reset_fit(&mut self) {
        self.mode = ZoomMode::FitToWindow;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn toggle_fit_or_actual(&mut self) {
        match self.mode {
            ZoomMode::FitToWindow => {
                self.mode = ZoomMode::ActualPixels;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
            ZoomMode::ActualPixels | ZoomMode::Custom(_) => self.reset_fit(),
        }
    }

    pub fn effective_scale(
        &self,
        img_w: u32,
        img_h: u32,
        viewport_w: f32,
        viewport_h: f32,
        dpi_scale: f32,
    ) -> f32 {
        let iw = img_w.max(1) as f32;
        let ih = img_h.max(1) as f32;
        let safe_dpi = if dpi_scale.is_finite() {
            dpi_scale.max(0.25)
        } else {
            1.0
        };
        let safe_vw = if viewport_w.is_finite() {
            viewport_w.max(1.0)
        } else {
            1.0
        };
        let safe_vh = if viewport_h.is_finite() {
            viewport_h.max(1.0)
        } else {
            1.0
        };
        let phys_vw = (safe_vw * safe_dpi).max(1.0);
        let phys_vh = (safe_vh * safe_dpi).max(1.0);

        match self.mode {
            ZoomMode::FitToWindow => (phys_vw / iw).min(phys_vh / ih).min(1.0),
            ZoomMode::ActualPixels => 1.0,
            ZoomMode::Custom(s) => {
                if s.is_finite() {
                    s.clamp(
                        self.min_zoom.min(phys_vw / iw).min(phys_vh / ih),
                        self.max_zoom,
                    )
                } else {
                    1.0
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn zoom_at(
        &mut self,
        factor: f32,
        cursor_nx: f32,
        cursor_ny: f32,
        img_w: u32,
        img_h: u32,
        viewport_w: f32,
        viewport_h: f32,
        dpi_scale: f32,
    ) {
        if !factor.is_finite()
            || factor <= 0.0
            || !cursor_nx.is_finite()
            || !cursor_ny.is_finite()
            || !viewport_w.is_finite()
            || !viewport_h.is_finite()
            || !dpi_scale.is_finite()
        {
            return;
        }
        let old_scale = self.effective_scale(img_w, img_h, viewport_w, viewport_h, dpi_scale);
        let mut fit = *self;
        fit.reset_fit();
        let min = self
            .min_zoom
            .min(fit.effective_scale(img_w, img_h, viewport_w, viewport_h, dpi_scale));
        let new_scale = (old_scale * factor).clamp(min, self.max_zoom);
        let ratio = new_scale / old_scale.max(1e-6);

        let dx = cursor_nx - 0.5;
        let dy = cursor_ny - 0.5;
        self.pan_x = ((self.pan_x - dx) * ratio + dx).clamp(-64.0, 64.0);
        self.pan_y = ((self.pan_y - dy) * ratio + dy).clamp(-64.0, 64.0);
        self.mode = ZoomMode::Custom(new_scale);
    }

    pub fn pan_by(&mut self, delta_nx: f32, delta_ny: f32) {
        if !delta_nx.is_finite() || !delta_ny.is_finite() {
            return;
        }
        self.pan_x = (self.pan_x + delta_nx).clamp(-64.0, 64.0);
        self.pan_y = (self.pan_y + delta_ny).clamp(-64.0, 64.0);
    }

    pub fn use_nearest_neighbor(
        &self,
        img_w: u32,
        img_h: u32,
        viewport_w: f32,
        viewport_h: f32,
        dpi_scale: f32,
    ) -> bool {
        self.effective_scale(img_w, img_h, viewport_w, viewport_h, dpi_scale) > 2.0
    }
}
