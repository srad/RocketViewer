use std::collections::{HashMap, VecDeque};

pub const DEFAULT_TILE_SIZE: u32 = 2048;
pub const DEFAULT_TILE_GUTTER: u32 = 16;
pub const DEFAULT_OVERVIEW_MAX_DIM: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileCoord {
    pub col: u32,
    pub row: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRect {
    pub coord: TileCoord,
    pub valid_x: u32,
    pub valid_y: u32,
    pub valid_w: u32,
    pub valid_h: u32,
    pub padded_x: u32,
    pub padded_y: u32,
    pub padded_w: u32,
    pub padded_h: u32,
}

impl TileRect {
    pub fn byte_size_rgba8(&self) -> usize {
        (self.padded_w as usize) * (self.padded_h as usize) * 4
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TiledImagePlan {
    pub image_width: u32,
    pub image_height: u32,
    pub tile_size: u32,
    pub gutter: u32,
    pub overview_width: u32,
    pub overview_height: u32,
    pub cols: u32,
    pub rows: u32,
    pub requires_tiling: bool,
    pub tiles: Vec<TileRect>,
}

#[derive(Debug, Clone, Copy)]
pub struct TiledTexturePlanner {
    pub tile_size: u32,
    pub gutter: u32,
    pub overview_max_dim: u32,
}

impl Default for TiledTexturePlanner {
    fn default() -> Self {
        Self {
            tile_size: DEFAULT_TILE_SIZE,
            gutter: DEFAULT_TILE_GUTTER,
            overview_max_dim: DEFAULT_OVERVIEW_MAX_DIM,
        }
    }
}

impl TiledTexturePlanner {
    pub fn plan(&self, width: u32, height: u32) -> TiledImagePlan {
        let w = width.max(1);
        let h = height.max(1);
        let tile_size = self.tile_size.max(1);
        let overview_max_dim = self.overview_max_dim.max(1);
        let requires_tiling = w > tile_size || h > tile_size;
        let (overview_width, overview_height) = fit_within(w, h, overview_max_dim);

        let cols = w.div_ceil(tile_size);
        let rows = h.div_ceil(tile_size);

        let mut tiles = Vec::with_capacity((cols * rows) as usize);
        for row in 0..rows {
            for col in 0..cols {
                let valid_x = col * tile_size;
                let valid_y = row * tile_size;
                let valid_w = (w - valid_x).min(tile_size);
                let valid_h = (h - valid_y).min(tile_size);

                let padded_x = valid_x.saturating_sub(self.gutter);
                let padded_y = valid_y.saturating_sub(self.gutter);
                let padded_right = (valid_x + valid_w + self.gutter).min(w);
                let padded_bottom = (valid_y + valid_h + self.gutter).min(h);

                tiles.push(TileRect {
                    coord: TileCoord { col, row },
                    valid_x,
                    valid_y,
                    valid_w,
                    valid_h,
                    padded_x,
                    padded_y,
                    padded_w: padded_right - padded_x,
                    padded_h: padded_bottom - padded_y,
                });
            }
        }

        TiledImagePlan {
            image_width: w,
            image_height: h,
            tile_size,
            gutter: self.gutter,
            overview_width,
            overview_height,
            cols,
            rows,
            requires_tiling,
            tiles,
        }
    }

    pub fn visible_tiles(
        &self,
        plan: &TiledImagePlan,
        norm_x0: f32,
        norm_y0: f32,
        norm_x1: f32,
        norm_y1: f32,
        margin_tiles: u32,
    ) -> Vec<TileRect> {
        if !norm_x0.is_finite()
            || !norm_y0.is_finite()
            || !norm_x1.is_finite()
            || !norm_y1.is_finite()
            || plan.cols == 0
            || plan.rows == 0
            || plan.tiles.is_empty()
        {
            return Vec::new();
        }
        let cx0 = norm_x0.clamp(0.0, 1.0);
        let cy0 = norm_y0.clamp(0.0, 1.0);
        let cx1 = norm_x1.clamp(0.0, 1.0);
        let cy1 = norm_y1.clamp(0.0, 1.0);
        if cx1 <= cx0 || cy1 <= cy0 {
            return Vec::new();
        }

        let tile_size = plan.tile_size.max(1);
        let px0 = (cx0 * plan.image_width as f32).floor() as u32;
        let py0 = (cy0 * plan.image_height as f32).floor() as u32;
        let px1 = (cx1 * plan.image_width as f32).ceil() as u32;
        let py1 = (cy1 * plan.image_height as f32).ceil() as u32;

        let min_col = (px0 / tile_size).saturating_sub(margin_tiles);
        let min_row = (py0 / tile_size).saturating_sub(margin_tiles);
        let max_col = (px1.saturating_sub(1) / tile_size)
            .saturating_add(margin_tiles)
            .min(plan.cols - 1);
        let max_row = (py1.saturating_sub(1) / tile_size)
            .saturating_add(margin_tiles)
            .min(plan.rows - 1);
        let mut tiles = Vec::new();
        for row in min_row..=max_row {
            let start = row as usize * plan.cols as usize;
            tiles.extend_from_slice(
                &plan.tiles[start + min_col as usize..=start + max_col as usize],
            );
        }
        tiles
    }
}

fn fit_within(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    if w <= max_dim && h <= max_dim {
        return (w, h);
    }
    let scale = (max_dim as f64 / w as f64).min(max_dim as f64 / h as f64);
    (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    )
}

#[derive(Debug)]
pub struct VramTileLru {
    budget_bytes: usize,
    used_bytes: usize,
    sizes: HashMap<TileCoord, usize>,
    order: VecDeque<TileCoord>,
}

impl VramTileLru {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes,
            used_bytes: 0,
            sizes: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn resident_count(&self) -> usize {
        self.sizes.len()
    }

    pub fn contains(&self, coord: TileCoord) -> bool {
        self.sizes.contains_key(&coord)
    }

    pub fn touch_or_insert(&mut self, coord: TileCoord, bytes: usize) -> Vec<TileCoord> {
        if let Some(&old) = self.sizes.get(&coord) {
            self.used_bytes = self.used_bytes.saturating_sub(old);
            self.order.retain(|c| *c != coord);
        }
        self.sizes.insert(coord, bytes);
        self.order.push_back(coord);
        self.used_bytes += bytes;

        let mut evicted = Vec::new();
        while self.used_bytes > self.budget_bytes && self.order.len() > 1 {
            if let Some(oldest) = self.order.pop_front() {
                if let Some(sz) = self.sizes.remove(&oldest) {
                    self.used_bytes = self.used_bytes.saturating_sub(sz);
                }
                evicted.push(oldest);
            }
        }
        evicted
    }

    pub fn clear(&mut self) {
        self.sizes.clear();
        self.order.clear();
        self.used_bytes = 0;
    }
}
