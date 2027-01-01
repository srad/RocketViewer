use crate::error::{AppError, DomainResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedRect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> DomainResult<Self> {
        if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
            return Err(AppError::InvalidEdit(
                "crop coordinates must be finite".into(),
            ));
        }
        if width <= 0.0 || height <= 0.0 {
            return Err(AppError::InvalidEdit(
                "crop width and height must be positive".into(),
            ));
        }
        let x1 = (x + width).min(1.0);
        let y1 = (y + height).min(1.0);
        let cx = x.clamp(0.0, 1.0);
        let cy = y.clamp(0.0, 1.0);
        let cw = x1 - cx;
        let ch = y1 - cy;
        if cw <= 0.0 || ch <= 0.0 {
            return Err(AppError::InvalidEdit("crop rectangle is empty".into()));
        }
        Ok(Self {
            x: cx,
            y: cy,
            width: cw,
            height: ch,
        })
    }

    pub fn full() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        }
    }

    pub fn to_pixel_bounds(self, src_w: u32, src_h: u32) -> (u32, u32, u32, u32) {
        let src_w = src_w.max(1);
        let src_h = src_h.max(1);
        let x = if self.x.is_finite() {
            self.x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = if self.y.is_finite() {
            self.y.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let w = if self.width.is_finite() {
            self.width.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let h = if self.height.is_finite() {
            self.height.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let x0 = ((x * src_w as f32).floor() as u32).min(src_w - 1);
        let y0 = ((y * src_h as f32).floor() as u32).min(src_h - 1);
        let cw = ((w * src_w as f32).round() as u32).max(1).min(src_w - x0);
        let ch = ((h * src_h as f32).round() as u32).max(1).min(src_h - y0);
        (x0, y0, cw, ch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CropAspectPreset {
    #[default]
    Free,
    Square1x1,
    Ratio4x3,
    Ratio16x9,
    Original,
}

impl CropAspectPreset {
    pub fn ratio(self, img_w: u32, img_h: u32) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Square1x1 => Some(1.0),
            Self::Ratio4x3 => Some(4.0 / 3.0),
            Self::Ratio16x9 => Some(16.0 / 9.0),
            Self::Original => Some(img_w.max(1) as f32 / img_h.max(1) as f32),
        }
    }

    pub fn centered_rect(self, img_w: u32, img_h: u32) -> NormalizedRect {
        let Some(target_aspect) = self.ratio(img_w, img_h) else {
            return NormalizedRect {
                x: 0.1,
                y: 0.1,
                width: 0.8,
                height: 0.8,
            };
        };
        let iw = img_w.max(1) as f32;
        let ih = img_h.max(1) as f32;
        let img_aspect = iw / ih;
        let (nw, nh) = if target_aspect > img_aspect {
            let nw = 0.85_f32;
            let nh = (nw * img_aspect / target_aspect).clamp(0.05, 0.85);
            (nw, nh)
        } else {
            let nh = 0.85_f32;
            let nw = (nh * target_aspect / img_aspect).clamp(0.05, 0.85);
            (nw, nh)
        };
        NormalizedRect {
            x: (1.0 - nw) * 0.5,
            y: (1.0 - nh) * 0.5,
            width: nw,
            height: nh,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResizeDraft {
    pub width: u32,
    pub height: u32,
    pub percent: f32,
    pub aspect_locked: bool,
}

impl ResizeDraft {
    pub fn from_dimensions(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            percent: 100.0,
            aspect_locked: true,
        }
    }

    pub fn set_width(&mut self, new_w: u32, orig_w: u32, orig_h: u32) {
        let w = new_w.clamp(1, 65_535);
        self.width = w;
        if self.aspect_locked {
            let ratio = orig_h.max(1) as f64 / orig_w.max(1) as f64;
            self.height = (w as f64 * ratio).round().clamp(1.0, 65_535.0) as u32;
        }
        self.percent = (w as f32 / orig_w.max(1) as f32) * 100.0;
    }

    pub fn set_height(&mut self, new_h: u32, orig_w: u32, orig_h: u32) {
        let h = new_h.clamp(1, 65_535);
        self.height = h;
        if self.aspect_locked {
            let ratio = orig_w.max(1) as f64 / orig_h.max(1) as f64;
            self.width = (h as f64 * ratio).round().clamp(1.0, 65_535.0) as u32;
        }
        self.percent = (h as f32 / orig_h.max(1) as f32) * 100.0;
    }

    pub fn set_percent(&mut self, pct: f32, orig_w: u32, orig_h: u32) {
        if !pct.is_finite() {
            return;
        }
        let clamped = pct.clamp(1.0, 1000.0);
        self.percent = clamped;
        let factor = clamped as f64 / 100.0;
        self.width = (orig_w.max(1) as f64 * factor).round().clamp(1.0, 65_535.0) as u32;
        self.height = (orig_h.max(1) as f64 * factor).round().clamp(1.0, 65_535.0) as u32;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EditOp {
    RotateCw,
    RotateCcw,
    FlipHorizontal,
    FlipVertical,
    Crop(NormalizedRect),
    Resize {
        width: u32,
        height: u32,
        preserve_aspect: bool,
    },
}

impl EditOp {
    pub fn validate(&self) -> DomainResult<()> {
        match self {
            Self::Crop(rect) => {
                let _ = NormalizedRect::new(rect.x, rect.y, rect.width, rect.height)?;
                Ok(())
            }
            Self::Resize { width, height, .. } => {
                if *width == 0 || *height == 0 {
                    return Err(AppError::InvalidEdit(
                        "resize dimensions must be greater than zero".into(),
                    ));
                }
                if u64::from(*width) * u64::from(*height) > 134_217_728 {
                    return Err(AppError::InvalidEdit(
                        "Resize exceeds RGBA memory limit".into(),
                    ));
                }
                if *width > 65_535 || *height > 65_535 {
                    return Err(AppError::InvalidEdit(
                        "resize dimensions exceed 65535 px limit".into(),
                    ));
                }
                Ok(())
            }
            Self::RotateCw | Self::RotateCcw | Self::FlipHorizontal | Self::FlipVertical => Ok(()),
        }
    }

    pub fn output_dimensions(&self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Self::RotateCw | Self::RotateCcw => (h, w),
            Self::FlipHorizontal | Self::FlipVertical => (w, h),
            Self::Crop(rect) => {
                let (_, _, cw, ch) = rect.to_pixel_bounds(w, h);
                (cw, ch)
            }
            Self::Resize { width, height, .. } => (*width, *height),
        }
    }

    pub fn is_lossless_jpeg_eligible(&self) -> bool {
        matches!(
            self,
            Self::RotateCw | Self::RotateCcw | Self::FlipHorizontal | Self::FlipVertical
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EditStack {
    ops: Vec<EditOp>,
    redo_stack: Vec<EditOp>,
}

impl EditStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, op: EditOp) -> DomainResult<()> {
        op.validate()?;
        self.ops.push(op);
        self.redo_stack.clear();
        Ok(())
    }

    pub fn undo(&mut self) -> Option<EditOp> {
        let op = self.ops.pop()?;
        self.redo_stack.push(op.clone());
        Some(op)
    }

    pub fn redo(&mut self) -> Option<EditOp> {
        let op = self.redo_stack.pop()?;
        self.ops.push(op.clone());
        Some(op)
    }

    pub fn clear(&mut self) {
        self.ops.clear();
        self.redo_stack.clear();
    }

    pub fn is_dirty(&self) -> bool {
        !self.ops.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        !self.ops.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn ops(&self) -> &[EditOp] {
        &self.ops
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    pub fn effective_dimensions(&self, src_w: u32, src_h: u32) -> (u32, u32) {
        self.ops
            .iter()
            .fold((src_w, src_h), |(w, h), op| op.output_dimensions(w, h))
    }

    pub fn is_lossless_jpeg_eligible(&self) -> bool {
        !self.ops.is_empty() && self.ops.iter().all(EditOp::is_lossless_jpeg_eligible)
    }

    pub fn net_dihedral_transform(&self) -> Option<(u8, bool)> {
        if !self.ops.iter().all(EditOp::is_lossless_jpeg_eligible) {
            return None;
        }
        let mut rot: u8 = 0;
        let mut flip_h = false;

        for op in &self.ops {
            match op {
                EditOp::RotateCw => rot = (rot + 1) % 4,
                EditOp::RotateCcw => rot = (rot + 3) % 4,
                EditOp::FlipHorizontal => {
                    flip_h = !flip_h;
                    rot = (4 - rot) % 4;
                }
                EditOp::FlipVertical => {
                    flip_h = !flip_h;
                    rot = (6 - rot) % 4;
                }
                EditOp::Crop(_) | EditOp::Resize { .. } => return None,
            }
        }
        Some((rot, flip_h))
    }

    /// Composes all edits in this stack into `(crop_rect, rot_cw, flip_h)` such that
    /// `inverse_dihedral_uv(crop_rect.xy + uv * crop_rect.zw, rot_cw, flip_h)` evaluates the
    /// exact inverse coordinate chain from output UV to source UV for any arbitrary order of
    /// rotations, flips, multiple crops, and resizes.
    pub fn compose_uv_transform(&self, src_w: u32, src_h: u32) -> ([f32; 4], u8, bool) {
        if self.ops.is_empty() {
            return ([0.0, 0.0, 1.0, 1.0], 0, false);
        }

        #[derive(Clone, Copy)]
        enum Step {
            RotateCw,
            RotateCcw,
            FlipH,
            FlipV,
            Crop([f64; 4]),
        }

        let mut cur_w = src_w.max(1);
        let mut cur_h = src_h.max(1);
        let mut steps = Vec::with_capacity(self.ops.len());
        let mut net_rot: u8 = 0;
        let mut net_flip_h = false;

        for op in &self.ops {
            match *op {
                EditOp::RotateCw => {
                    steps.push(Step::RotateCw);
                    net_rot = (net_rot + 1) % 4;
                    std::mem::swap(&mut cur_w, &mut cur_h);
                }
                EditOp::RotateCcw => {
                    steps.push(Step::RotateCcw);
                    net_rot = (net_rot + 3) % 4;
                    std::mem::swap(&mut cur_w, &mut cur_h);
                }
                EditOp::FlipHorizontal => {
                    steps.push(Step::FlipH);
                    net_flip_h = !net_flip_h;
                    net_rot = (4 - net_rot) % 4;
                }
                EditOp::FlipVertical => {
                    steps.push(Step::FlipV);
                    net_flip_h = !net_flip_h;
                    net_rot = (6 - net_rot) % 4;
                }
                EditOp::Crop(rect) => {
                    let (x0, y0, cw, ch) = rect.to_pixel_bounds(cur_w, cur_h);
                    steps.push(Step::Crop([
                        x0 as f64 / cur_w as f64,
                        y0 as f64 / cur_h as f64,
                        cw as f64 / cur_w as f64,
                        ch as f64 / cur_h as f64,
                    ]));
                    cur_w = cw;
                    cur_h = ch;
                }
                EditOp::Resize { width, height, .. } => {
                    cur_w = width.max(1);
                    cur_h = height.max(1);
                }
            }
        }

        let eval_inverse = |mut u: f64, mut v: f64| -> (f64, f64) {
            for step in steps.iter().rev() {
                match *step {
                    Step::RotateCw => {
                        let nu = v;
                        let nv = 1.0 - u;
                        u = nu;
                        v = nv;
                    }
                    Step::RotateCcw => {
                        let nu = 1.0 - v;
                        let nv = u;
                        u = nu;
                        v = nv;
                    }
                    Step::FlipH => {
                        u = 1.0 - u;
                    }
                    Step::FlipV => {
                        v = 1.0 - v;
                    }
                    Step::Crop([cx, cy, cw, ch]) => {
                        u = cx + u * cw;
                        v = cy + v * ch;
                    }
                }
            }
            (u, v)
        };

        let forward_dihedral = |mut u: f64, v: f64| -> (f64, f64) {
            if net_flip_h {
                u = 1.0 - u;
            }
            match net_rot & 3 {
                1 => (1.0 - v, u),
                2 => (1.0 - u, 1.0 - v),
                3 => (v, 1.0 - u),
                _ => (u, v),
            }
        };

        let (t0x, t0y) = eval_inverse(0.0, 0.0);
        let (t1x, t1y) = eval_inverse(1.0, 1.0);
        let (q0x, q0y) = forward_dihedral(t0x, t0y);
        let (q1x, q1y) = forward_dihedral(t1x, t1y);

        (
            [
                q0x as f32,
                q0y as f32,
                (q1x - q0x) as f32,
                (q1y - q0y) as f32,
            ],
            net_rot,
            net_flip_h,
        )
    }

    pub fn map_pixel_dihedral(
        &self,
        sx: u32,
        sy: u32,
        src_w: u32,
        src_h: u32,
    ) -> Option<(u32, u32)> {
        if src_w == 0 || src_h == 0 || sx >= src_w || sy >= src_h {
            return None;
        }
        let mut x = sx;
        let mut y = sy;
        let mut w = src_w;
        let mut h = src_h;

        for op in &self.ops {
            match op {
                EditOp::RotateCw => {
                    let nx = h - 1 - y;
                    let ny = x;
                    x = nx;
                    y = ny;
                    std::mem::swap(&mut w, &mut h);
                }
                EditOp::RotateCcw => {
                    let nx = y;
                    let ny = w - 1 - x;
                    x = nx;
                    y = ny;
                    std::mem::swap(&mut w, &mut h);
                }
                EditOp::FlipHorizontal => {
                    x = w - 1 - x;
                }
                EditOp::FlipVertical => {
                    y = h - 1 - y;
                }
                EditOp::Crop(_) | EditOp::Resize { .. } => return None,
            }
        }
        Some((x, y))
    }
}
