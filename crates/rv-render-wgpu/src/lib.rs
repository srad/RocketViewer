pub mod reference;
pub mod tiling;
pub mod uniforms;

pub const IMAGE_VIEWPORT_WGSL: &str = include_str!("../shaders/image_viewport.wgsl");
pub const HISTOGRAM_COMPUTE_WGSL: &str = include_str!("../shaders/histogram_compute.wgsl");
pub const VIDEO_YUV_WGSL: &str = include_str!("../shaders/video_yuv.wgsl");

pub use reference::SoftwareReferenceRenderer;
pub use tiling::{
    TileCoord, TileRect, TiledImagePlan, TiledTexturePlanner, VramTileLru,
    DEFAULT_OVERVIEW_MAX_DIM, DEFAULT_TILE_GUTTER, DEFAULT_TILE_SIZE,
};
pub use uniforms::ViewportUniforms;

#[cfg(test)]
mod tests {
    use super::*;
    use rv_codecs::bake_edits;
    use rv_domain::{
        BackdropMode, ColorSpaceKind, DecodedImage, EditOp, EditStack, ExifInfo, ImageFormatKind,
        MediaMetadata, ThemeMode, ViewportRenderParams, ViewportRenderer,
    };
    use std::path::PathBuf;

    fn test_image(w: u32, h: u32) -> DecodedImage {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let c = match (x < w / 2, y < h / 2) {
                    (true, true) => [255, 0, 0, 255],
                    (false, true) => [0, 255, 0, 255],
                    (true, false) => [0, 0, 255, 255],
                    (false, false) => [255, 255, 255, 255],
                };
                let i = ((y * w + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&c);
            }
        }
        DecodedImage {
            width: w,
            height: h,
            rgba: rgba.into(),
            metadata: MediaMetadata {
                path: PathBuf::from("quad.png"),
                file_size_bytes: (w * h * 4) as u64,
                width: w,
                height: h,
                format: ImageFormatKind::Png,
                bit_depth: 8,
                color_space: ColorSpaceKind::Srgb,
                exif: ExifInfo::default(),
                modified_timestamp_iso: None,
                is_animated: false,
                frame_count: 1,
                is_read_only: false,
            },
        }
    }

    #[test]
    fn all_three_wgsl_shaders_tiling_lru_and_parity_pass() {
        assert!(IMAGE_VIEWPORT_WGSL.contains("fn vs_main"));
        assert!(IMAGE_VIEWPORT_WGSL.contains("fn fs_main"));
        assert!(HISTOGRAM_COMPUTE_WGSL.contains("fn cs_histogram"));
        assert!(VIDEO_YUV_WGSL.contains("fn vs_video"));
        assert!(VIDEO_YUV_WGSL.contains("fn fs_video"));
        assert_eq!(std::mem::size_of::<ViewportUniforms>(), 80);

        let planner = TiledTexturePlanner::default();
        let huge = planner.plan(8688, 5792);
        assert!(huge.requires_tiling && huge.tiles.len() == 15);
        assert_eq!(planner.visible_tiles(&huge, 0.0, 0.0, 0.2, 0.2, 0).len(), 1);

        let mut lru = VramTileLru::new(100);
        lru.touch_or_insert(TileCoord { col: 0, row: 0 }, 60);
        assert_eq!(
            lru.touch_or_insert(TileCoord { col: 1, row: 0 }, 60),
            vec![TileCoord { col: 0, row: 0 }]
        );

        let img = test_image(4, 4);
        let mut renderer = SoftwareReferenceRenderer::new();
        renderer.upload_image(&img).unwrap();

        let mut stack = EditStack::new();
        stack.push(EditOp::RotateCw).unwrap();
        stack.push(EditOp::FlipHorizontal).unwrap();
        let cpu = bake_edits(&img, &stack).unwrap();
        let gpu_ref = renderer
            .render_preview(&ViewportRenderParams {
                viewport_width: 4,
                viewport_height: 4,
                pan_x: 0.0,
                pan_y: 0.0,
                zoom_scale: 1.0,
                nearest_neighbor: true,
                backdrop: BackdropMode::Dark,
                theme: ThemeMode::Dark,
                edit_stack: stack,
            })
            .unwrap();
        assert_eq!(gpu_ref, cpu.rgba.as_ref());
    }

    #[test]
    fn composed_dihedral_crop_parity_zoom_at_invariance_tiling_guards_and_wgsl_uniformity() {
        use rv_domain::{NormalizedRect, ZoomState};

        // Distinct per-pixel RGBA image so any coordinate swap or off-by-one fails immediately
        let (w, h) = (8u32, 6u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[
                    (x * 29 + 10) as u8,
                    (y * 37 + 20) as u8,
                    ((x + y) * 17) as u8,
                    255,
                ]);
            }
        }
        let img = DecodedImage {
            width: w,
            height: h,
            rgba: rgba.into(),
            metadata: MediaMetadata {
                path: PathBuf::from("unique.png"),
                file_size_bytes: (w * h * 4) as u64,
                width: w,
                height: h,
                format: ImageFormatKind::Png,
                bit_depth: 8,
                color_space: ColorSpaceKind::Srgb,
                exif: ExifInfo::default(),
                modified_timestamp_iso: None,
                is_animated: false,
                frame_count: 1,
                is_read_only: false,
            },
        };
        let mut renderer = SoftwareReferenceRenderer::new();
        renderer.upload_image(&img).unwrap();

        let sequences: Vec<Vec<EditOp>> = vec![
            vec![
                EditOp::RotateCw,
                EditOp::Crop(NormalizedRect::new(0.25, 0.25, 0.5, 0.5).unwrap()),
            ],
            vec![
                EditOp::Crop(NormalizedRect::new(0.125, 0.0, 0.75, 0.5).unwrap()),
                EditOp::RotateCw,
            ],
            vec![
                EditOp::Crop(NormalizedRect::new(0.125, 0.0, 0.75, 1.0).unwrap()),
                EditOp::Crop(NormalizedRect::new(0.0, 0.25, 0.5, 0.5).unwrap()),
            ],
            vec![
                EditOp::FlipVertical,
                EditOp::Crop(NormalizedRect::new(0.25, 0.0, 0.5, 0.75).unwrap()),
                EditOp::RotateCcw,
            ],
        ];

        for ops in sequences {
            let mut stack = EditStack::new();
            for op in ops {
                stack.push(op).unwrap();
            }
            let cpu = bake_edits(&img, &stack).unwrap();
            let gpu_ref = renderer
                .render_preview(&ViewportRenderParams {
                    viewport_width: cpu.width,
                    viewport_height: cpu.height,
                    pan_x: 0.0,
                    pan_y: 0.0,
                    zoom_scale: 1.0,
                    nearest_neighbor: true,
                    backdrop: BackdropMode::Dark,
                    theme: ThemeMode::Dark,
                    edit_stack: stack,
                })
                .unwrap();
            assert_eq!(gpu_ref, cpu.rgba.as_ref());
        }

        // Non-1:1 viewport renders image at exact 1:1 physical pixel size centered in viewport
        let centered = renderer
            .render_preview(&ViewportRenderParams {
                viewport_width: 12,
                viewport_height: 10,
                pan_x: 0.0,
                pan_y: 0.0,
                zoom_scale: 1.0,
                nearest_neighbor: true,
                backdrop: BackdropMode::Dark,
                theme: ThemeMode::Dark,
                edit_stack: EditStack::new(),
            })
            .unwrap();
        // Top-left pixel of 8x6 image centered in 12x10 sits at (2, 2)
        let off = ((2 * 12 + 2) * 4) as usize;
        assert_eq!(&centered[off..off + 4], &img.rgba[0..4]);

        // Cursor-centered ZoomState::zoom_at keeps the pixel under the cursor invariant
        let (vp_w, vp_h) = (24u32, 18u32);
        let (cx, cy) = (15u32, 7u32);
        let cursor_nx = (cx as f32 + 0.5) / vp_w as f32;
        let cursor_ny = (cy as f32 + 0.5) / vp_h as f32;
        let mut z = ZoomState {
            mode: rv_domain::ZoomMode::ActualPixels,
            ..ZoomState::default()
        };
        let before = renderer
            .render_preview(&ViewportRenderParams {
                viewport_width: vp_w,
                viewport_height: vp_h,
                pan_x: z.pan_x,
                pan_y: z.pan_y,
                zoom_scale: z.effective_scale(w, h, vp_w as f32, vp_h as f32, 1.0),
                nearest_neighbor: true,
                backdrop: BackdropMode::Dark,
                theme: ThemeMode::Dark,
                edit_stack: EditStack::new(),
            })
            .unwrap();
        z.zoom_at(
            3.0,
            cursor_nx,
            cursor_ny,
            w,
            h,
            vp_w as f32,
            vp_h as f32,
            1.0,
        );
        let after = renderer
            .render_preview(&ViewportRenderParams {
                viewport_width: vp_w,
                viewport_height: vp_h,
                pan_x: z.pan_x,
                pan_y: z.pan_y,
                zoom_scale: z.effective_scale(w, h, vp_w as f32, vp_h as f32, 1.0),
                nearest_neighbor: true,
                backdrop: BackdropMode::Dark,
                theme: ThemeMode::Dark,
                edit_stack: EditStack::new(),
            })
            .unwrap();
        let idx = ((cy * vp_w + cx) * 4) as usize;
        assert_eq!(&before[idx..idx + 4], &after[idx..idx + 4]);

        // Tiling guards: zero tile_size, inverted, off-screen, and NaN bounds
        let zero_planner = TiledTexturePlanner {
            tile_size: 0,
            gutter: 0,
            overview_max_dim: 0,
        };
        let safe_plan = zero_planner.plan(64, 64);
        assert_eq!(safe_plan.tile_size, 1);
        assert!(zero_planner
            .visible_tiles(&safe_plan, 0.8, 0.0, 0.2, 1.0, 0)
            .is_empty());
        assert!(zero_planner
            .visible_tiles(&safe_plan, 1.5, 0.0, 2.0, 1.0, 0)
            .is_empty());
        assert!(zero_planner
            .visible_tiles(&safe_plan, f32::NAN, 0.0, 0.5, 0.5, 0)
            .is_empty());

        // WGSL uniformity: textureSample must execute before the non-uniform bounds branch
        let sample_pos = IMAGE_VIEWPORT_WGSL.find("textureSample(").unwrap();
        let bounds_pos = IMAGE_VIEWPORT_WGSL.find("if (uv.x < 0.0").unwrap();
        assert!(sample_pos < bounds_pos);
        assert!(VIDEO_YUV_WGSL.contains("128.0 / 255.0"));
    }
}
