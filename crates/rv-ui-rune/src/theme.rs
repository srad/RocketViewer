//! OS-accent-harmonized Studio theme, control sizing metrics, tooltip look,
//! and strictly neutral photo viewport matte helpers for RocketViewer's Rune UI.

use rune::{col, text, Color, El, HelpLook, TextStyle};
use rune_kit::{
    ButtonMetrics, ButtonSkin, ButtonVariant, BySize, ControlSize, DialogMetrics, FocusRingMetrics,
    IconButtonLook, IconButtonMetrics, Kit, PaletteFocus, PaletteSeed, Radius, ScrollBarStyle,
    SegmentedLook, SegmentedMetrics, SwitchLook,
};
use std::cell::RefCell;
use std::rc::Rc;

const MIN_CONTRAST_AA: f32 = 4.5;
const MIN_CONTRAST_AAA: f32 = 7.0;

/// Restrained, OKLab-resolved semantic icon colours verified for WCAG contrast across surfaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioIconColors {
    pub favorite: Color,
    pub folder: Color,
    pub danger_rest: Color,
    pub caution: Color,
    pub save: Color,
    pub scenic: Color,
    pub moon: Color,
}

/// Strictly neutral dark matte backdrop for color-accurate photo viewing (`#161616`).
pub fn viewport_dark() -> Color {
    Color::srgb_u8(22, 22, 22)
}

/// Strictly neutral light matte backdrop for color-accurate photo viewing (`#eeeeee`).
pub fn viewport_light() -> Color {
    Color::srgb_u8(238, 238, 238)
}

/// sRGB-decoded histogram channel colours (linear-accurate under Rune's renderer).
pub fn hist_red() -> Color {
    Color::srgba_u8(235, 92, 92, 196)
}

pub fn hist_green() -> Color {
    Color::srgba_u8(78, 201, 118, 196)
}

pub fn hist_blue() -> Color {
    Color::srgba_u8(94, 152, 245, 196)
}

/// Inputs that uniquely determine a resolved [`StudioTheme`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeRequest {
    pub is_dark: bool,
    pub raw_accent: Color,
    pub increased_contrast: bool,
    pub text_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThemeCacheKey {
    is_dark: bool,
    accent_bits: [u32; 4],
    increased_contrast: bool,
    text_scale_bits: u32,
}

impl ThemeCacheKey {
    fn from_request(req: ThemeRequest) -> Self {
        let scale = sanitize_scale(req.text_scale);
        Self {
            is_dark: req.is_dark,
            accent_bits: [
                req.raw_accent.r.to_bits(),
                req.raw_accent.g.to_bits(),
                req.raw_accent.b.to_bits(),
                req.raw_accent.a.to_bits(),
            ],
            increased_contrast: req.increased_contrast,
            text_scale_bits: scale.to_bits(),
        }
    }
}

/// Complete studio theme tokens and `rune-kit` configuration derived from the OS accent colour.
#[derive(Debug)]
pub struct StudioTheme {
    pub kit: Kit,
    pub canvas: Color,
    pub panel: Color,
    pub raised: Color,
    pub elevated: Color,
    pub border: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub icons: StudioIconColors,
    pub is_dark: bool,
}

impl StudioTheme {
    pub fn build(req: ThemeRequest) -> Self {
        let is_dark = req.is_dark;
        let text_scale = sanitize_scale(req.text_scale);
        let raw_opaque = Color {
            a: 1.0,
            ..req.raw_accent
        };

        let [_, raw_a, raw_b, _] = raw_opaque.to_oklab();
        let raw_chroma = raw_a.hypot(raw_b);
        let (hue_a, hue_b, tint_c) = if raw_chroma > 0.015 {
            let max_tint = if is_dark { 0.014 } else { 0.008 };
            let factor = if is_dark { 0.12 } else { 0.07 };
            (
                raw_a / raw_chroma,
                raw_b / raw_chroma,
                (raw_chroma * factor).min(max_tint),
            )
        } else {
            (0.0, 0.0, 0.0)
        };

        let tone = |lightness: f32, chroma_scale: f32| -> Color {
            let c = tint_c * chroma_scale;
            Color::from_oklab_mapped([lightness, hue_a * c, hue_b * c, 1.0])
        };

        let (canvas, panel, raised, elevated, fg) = if is_dark {
            (
                tone(0.175, 0.85),
                tone(0.205, 1.00),
                tone(0.242, 1.10),
                tone(0.278, 1.05),
                tone(0.935, 0.65),
            )
        } else {
            (
                tone(0.940, 0.90),
                tone(0.968, 1.00),
                tone(0.992, 0.45),
                tone(0.922, 1.05),
                tone(0.220, 1.15),
            )
        };

        let surfaces = [canvas, panel, raised, elevated];
        let (accent, on_accent) = resolve_accent_pair(raw_opaque, &surfaces, canvas, is_dark);

        let mut k = Kit::from_palette_focus(
            PaletteSeed {
                bg: panel,
                fg,
                accent,
            },
            PaletteFocus::Accent,
        );

        // Pin layered studio surfaces and solid OS-accent primary CTA tokens.
        k.c.bg_deep = canvas;
        k.c.page = panel;
        k.c.bg_base = panel;
        k.c.layer_01 = raised;
        k.c.layer_02 = elevated;
        k.c.bg_button_neutral = elevated;
        k.c.bg_contrast = accent;
        k.c.text_contrast = on_accent;
        k.c.icon_contrast = on_accent;
        k.c.bg_icon_button_contrast = accent;
        k.c.submit_fg = on_accent;
        k.c.submit_icon = on_accent;
        k.c.submit_hover = on_accent.alpha(0.12);
        k.radius = Radius {
            xs: 4.0,
            sm: 6.0,
            md: 9.0,
            lg: 12.0,
            xl: 14.0,
        };

        // Bump base typography ~12–14% for comfortable desktop legibility prior to OS text scaling.
        k.ty.ui = TextStyle {
            size: 14.5,
            line_height: 21.0,
            ..k.ty.ui
        };
        k.ty.ui_medium = TextStyle {
            size: 14.5,
            line_height: 21.0,
            ..k.ty.ui_medium
        };
        k.ty.ui_compact = TextStyle {
            size: 14.5,
            line_height: 18.5,
            ..k.ty.ui_compact
        };
        k.ty.small = TextStyle {
            size: 12.5,
            line_height: 17.5,
            ..k.ty.small
        };
        k.ty.small_medium = TextStyle {
            size: 12.5,
            line_height: 17.5,
            ..k.ty.small_medium
        };
        k.ty.body = TextStyle {
            size: 15.0,
            line_height: 22.0,
            ..k.ty.body
        };
        k.ty.body_medium = TextStyle {
            size: 15.0,
            line_height: 22.0,
            ..k.ty.body_medium
        };
        k.ty.text_small = TextStyle {
            size: 13.5,
            line_height: 19.0,
            ..k.ty.text_small
        };
        k.ty.text_small_medium = TextStyle {
            size: 13.5,
            line_height: 19.0,
            ..k.ty.text_small_medium
        };
        k.ty.text_xsmall = TextStyle {
            size: 12.5,
            line_height: 17.5,
            ..k.ty.text_xsmall
        };
        k.ty.text_xsmall_medium = TextStyle {
            size: 12.5,
            line_height: 17.5,
            ..k.ty.text_xsmall_medium
        };
        k.ty.mono = TextStyle {
            size: 13.5,
            line_height: 19.0,
            ..k.ty.mono
        };

        // Generous desktop studio sizing metrics configured prior to text scaling.
        k.metrics.focus_ring = Some(FocusRingMetrics::inset(2.0));

        let btn = |height, padding_x, radius, icon| ButtonMetrics {
            height,
            padding_x,
            radius,
            icon,
        };
        k.metrics.button = Some(BySize {
            mini: btn(26.0, 9.0, 6.0, 15.0),
            small: btn(34.0, 12.0, 8.0, 18.0),
            regular: btn(38.0, 13.0, 9.0, 20.0),
            large: btn(44.0, 20.0, 10.0, 22.0),
            extra_large: btn(48.0, 22.0, 12.0, 24.0),
        });

        let ib = |size, radius, icon| IconButtonMetrics { size, radius, icon };
        k.metrics.icon_button = Some(BySize {
            mini: ib(28.0, 6.0, 16.0),
            small: ib(34.0, 8.0, 19.0),
            regular: ib(40.0, 10.0, 22.0),
            large: ib(42.0, 10.0, 24.0),
            extra_large: ib(48.0, 12.0, 26.0),
        });

        k.metrics.dialog = Some(DialogMetrics {
            radius: 14.0,
            padding: 20.0,
            title: Some(TextStyle::new(17.0, 600.0)),
            fill: Some(raised),
            border_width: 1.0,
            border_color: Some(k.c.border_base),
            close_button_size: Some(ControlSize::Small),
        });

        k.metrics.segmented = Some(SegmentedMetrics {
            height: 36.0,
            padding_x: 14.0,
            radius: 9.0,
            inset: 2.0,
            gap: 2.0,
        });
        k.metrics.segmented_look = Some(SegmentedLook {
            track_fill: canvas,
            track_border_width: 1.0,
            track_border_color: k.c.border_muted,
            indicator_fill: elevated,
            indicator_border_width: 1.0,
            indicator_border_color: accent.alpha(if is_dark { 0.45 } else { 0.38 }),
            indicator_elevated: false,
            hover_fill: k.c.hover,
            active_ink: k.c.text_base,
            inactive_ink: k.c.text_muted,
            flat: true,
        });

        k.metrics.switch_look = Some(SwitchLook {
            track_border: 1.0,
            ..SwitchLook::flat(&k)
        });

        if (text_scale - 1.0).abs() > 1e-3 {
            k = k.with_text_scale(text_scale);
        }
        if req.increased_contrast {
            k = k.increased_contrast();
        }
        k = k.legible_text_on(&surfaces);

        let accent_text = k.c.text_accent;
        let border = k.c.border_base;
        let icons = resolve_icon_colors(
            &surfaces,
            IconPaletteRequest {
                is_dark,
                increased_contrast: req.increased_contrast,
            },
        );
        k.c.icon_accent = accent_text;
        k.metrics.icon_button_look = Some(IconButtonLook {
            active_fill: Some(accent.alpha(if is_dark { 0.20 } else { 0.14 })),
            active_hover: Some(accent.alpha(if is_dark { 0.28 } else { 0.20 })),
            active_ink: Some(accent_text),
        });
        if let Some(dialog) = k.metrics.dialog.as_mut() {
            dialog.border_color = Some(border);
        }

        Self {
            kit: k,
            canvas,
            panel,
            raised,
            elevated,
            border,
            accent,
            accent_text,
            icons,
            is_dark,
        }
    }

    /// Studio-themed hover/focus tooltip with OS-accent shortcut keycaps and toolbar glide skip-delay.
    pub fn help_look(&self) -> HelpLook {
        HelpLook::system(self.is_dark)
            .fill(self.elevated)
            .ink(self.kit.c.text_base)
            .ring(1.0, self.border)
            .radius(8.0)
            .padding(11.0, 7.0)
            .font(self.kit.ty.small_medium)
            .keycaps(
                self.accent.alpha(if self.is_dark { 0.20 } else { 0.14 }),
                self.accent_text,
                self.kit.ty.small_medium,
                false,
            )
            .skip_delay(0.3)
            .on_focus(true)
            .fade(0.12, 0.08, 0.96)
            .shadows(self.kit.elevation.floating.iter().copied())
    }

    /// OS-accent-tinted scrollbar styling matching ASCII Painter's refined scrollbars.
    pub fn scrollbar_style(&self) -> ScrollBarStyle {
        ScrollBarStyle::from_kit(&self.kit)
            .thumb(self.accent.alpha(if self.is_dark { 0.45 } else { 0.40 }))
            .thumb_hover(self.accent.alpha(if self.is_dark { 0.72 } else { 0.65 }))
    }

    /// Soft OS-accent active pill skin for mode switchers, sort pills, and crop/resize presets.
    /// Apply via `Button::skin_with(move |_| skin)` so `Button::pressed(true)` keeps ARIA pressed
    /// semantics without `ghost_active` overwriting `fill` with `pressed`.
    pub fn active_pill_skin(&self) -> ButtonSkin {
        self.tinted_active_pill_skin(ActivePillAlphas {
            tint: self.accent,
            ink: self.accent_text,
            fill_alpha: if self.is_dark { 0.18 } else { 0.14 },
            hover_alpha: if self.is_dark { 0.26 } else { 0.20 },
            press_alpha: if self.is_dark { 0.32 } else { 0.26 },
            ring_alpha: if self.is_dark { 0.46 } else { 0.38 },
        })
    }

    /// Warm gold active pill skin for favorite toggles (`btn-fav`, `lib-fav-only`).
    pub fn favorite_active_pill_skin(&self) -> ButtonSkin {
        self.tinted_active_pill_skin(ActivePillAlphas {
            tint: self.icons.favorite,
            ink: self.icons.favorite,
            fill_alpha: favorite_pill_alpha(self.is_dark),
            hover_alpha: if self.is_dark { 0.28 } else { 0.19 },
            press_alpha: if self.is_dark { 0.34 } else { 0.24 },
            ring_alpha: 0.42,
        })
    }

    /// Soft coral active pill skin for muted audio toggles (`vid-mute`).
    pub fn muted_active_icon_skin(&self) -> ButtonSkin {
        self.tinted_active_pill_skin(ActivePillAlphas {
            tint: self.icons.danger_rest,
            ink: self.icons.danger_rest,
            fill_alpha: muted_pill_alpha(self.is_dark),
            hover_alpha: if self.is_dark { 0.26 } else { 0.19 },
            press_alpha: if self.is_dark { 0.32 } else { 0.24 },
            ring_alpha: 0.42,
        })
    }

    /// Ghost icon skin with a restrained semantic tint at rest and subtle lightness lift on hover.
    pub fn tinted_icon_skin(&self, tint: Color) -> ButtonSkin {
        let base = ButtonSkin::for_variant(&self.kit, ButtonVariant::Ghost);
        let hover_ink = shift_oklab_lightness(tint, if self.is_dark { 0.05 } else { -0.05 });
        ButtonSkin {
            icon: tint,
            icon_hover: Some(hover_ink),
            icon_pressed: Some(hover_ink),
            ..base
        }
    }

    /// Neutral ghost icon skin at rest that warms to gold on hover/press (unfavorited star).
    pub fn favorite_hover_icon_skin(&self) -> ButtonSkin {
        let base = ButtonSkin::for_variant(&self.kit, ButtonVariant::Ghost);
        ButtonSkin {
            icon_hover: Some(self.icons.favorite),
            icon_pressed: Some(self.icons.favorite),
            ..base
        }
    }

    /// Preserves `GhostDanger` hover/press red fills while lifting rest ink to soft studio coral.
    pub fn danger_rest_skin(&self) -> impl FnOnce(ButtonSkin) -> ButtonSkin + 'static {
        let rest = self.icons.danger_rest;
        let hover = self.kit.c.danger.fg;
        move |base| ButtonSkin {
            icon: rest,
            icon_hover: Some(hover),
            icon_pressed: Some(hover),
            ..base
        }
    }

    fn tinted_active_pill_skin(&self, spec: ActivePillAlphas) -> ButtonSkin {
        let base = ButtonSkin::for_variant(&self.kit, ButtonVariant::Ghost);
        ButtonSkin {
            fill: spec.tint.alpha(spec.fill_alpha),
            hover: spec.tint.alpha(spec.hover_alpha),
            pressed: spec.tint.alpha(spec.press_alpha),
            ring: Some((1.0, spec.tint.alpha(spec.ring_alpha))),
            ink: spec.ink,
            icon: spec.ink,
            icon_hover: Some(spec.ink),
            icon_pressed: Some(spec.ink),
            ..base
        }
    }

    /// Uppercase tracked section heading style inspired by ASCII Painter's studio cards.
    pub fn section_heading_style(&self) -> TextStyle {
        TextStyle::new(12.0 * self.kit.text_scale(), 600.0).tracking(1.1)
    }

    /// Rounded elevated card with an uppercase tracked header (`ASCII Painter` style).
    pub fn section_card(&self, title: &str, body: El) -> El {
        col()
            .w_full()
            .gap(12.0)
            .padding(14.0)
            .radius(self.kit.radius.lg)
            .fill(self.raised)
            .border(1.0, self.border)
            .child(
                text(title.to_uppercase())
                    .font(self.section_heading_style())
                    .color(self.kit.c.text_muted),
            )
            .child(body)
    }
}

#[derive(Debug)]
struct CachedTheme {
    key: ThemeCacheKey,
    theme: Rc<StudioTheme>,
}

/// Single-entry frame cache preventing OKLab contrast recomputation on zoom/pan/video frames.
#[derive(Debug, Default)]
pub struct StudioThemeCache {
    inner: RefCell<Option<CachedTheme>>,
}

impl StudioThemeCache {
    pub fn get(&self, req: ThemeRequest) -> Rc<StudioTheme> {
        let key = ThemeCacheKey::from_request(req);
        if let Some(cached) = self.inner.borrow().as_ref() {
            if cached.key == key {
                return Rc::clone(&cached.theme);
            }
        }
        let theme = Rc::new(StudioTheme::build(req));
        *self.inner.borrow_mut() = Some(CachedTheme {
            key,
            theme: Rc::clone(&theme),
        });
        theme
    }
}

#[derive(Clone, Copy)]
struct ActivePillAlphas {
    tint: Color,
    ink: Color,
    fill_alpha: f32,
    hover_alpha: f32,
    press_alpha: f32,
    ring_alpha: f32,
}

#[derive(Clone, Copy)]
struct IconPaletteRequest {
    is_dark: bool,
    increased_contrast: bool,
}

#[derive(Clone, Copy)]
struct OklchIconSpec {
    lightness: f32,
    chroma: f32,
    hue_deg: f32,
    self_pill_alpha: f32,
}

fn favorite_pill_alpha(is_dark: bool) -> f32 {
    if is_dark {
        0.20
    } else {
        0.13
    }
}

fn muted_pill_alpha(is_dark: bool) -> f32 {
    if is_dark {
        0.18
    } else {
        0.13
    }
}

fn oklch_color(lightness: f32, chroma: f32, hue_deg: f32) -> Color {
    let rad = hue_deg.to_radians();
    Color::from_oklab_mapped([lightness, chroma * rad.cos(), chroma * rad.sin(), 1.0])
}

fn shift_oklab_lightness(color: Color, delta_l: f32) -> Color {
    let [l, a, b, alpha] = color.to_oklab();
    Color::from_oklab_mapped([(l + delta_l).clamp(0.14, 0.96), a, b, alpha])
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear_channel(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn blend_srgb_over(fg: Color, alpha: f32, bg: Color) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    let mix = |f: f32, b: f32| {
        let fs = linear_to_srgb_channel(f);
        let bs = linear_to_srgb_channel(b);
        srgb_to_linear_channel(fs * a + bs * (1.0 - a))
    };
    Color {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
        a: 1.0,
    }
}

fn resolve_icon_tone(spec: OklchIconSpec, surfaces: &[Color], req: IconPaletteRequest) -> Color {
    let floor = if req.increased_contrast {
        MIN_CONTRAST_AAA
    } else {
        MIN_CONTRAST_AA
    };
    let passes = |cand: Color| -> bool {
        if worst_contrast(cand, surfaces) < floor {
            return false;
        }
        if spec.self_pill_alpha > 0.0 {
            for &surface in surfaces {
                let pill_bg = blend_srgb_over(cand, spec.self_pill_alpha, surface);
                if cand.contrast(pill_bg) < floor {
                    return false;
                }
            }
        }
        true
    };

    let initial = oklch_color(spec.lightness, spec.chroma, spec.hue_deg);
    if passes(initial) {
        return initial;
    }

    if req.is_dark {
        let mut lo = spec.lightness.clamp(0.0, 0.99);
        let mut hi = 0.99_f32;
        if !passes(oklch_color(hi, spec.chroma, spec.hue_deg)) {
            return oklch_color(hi, spec.chroma, spec.hue_deg);
        }
        for _ in 0..20 {
            let mid = 0.5 * (lo + hi);
            if passes(oklch_color(mid, spec.chroma, spec.hue_deg)) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        oklch_color(hi, spec.chroma, spec.hue_deg)
    } else {
        let mut lo = 0.08_f32;
        let mut hi = spec.lightness.clamp(0.08, 1.0);
        if !passes(oklch_color(lo, spec.chroma, spec.hue_deg)) {
            return oklch_color(lo, spec.chroma, spec.hue_deg);
        }
        for _ in 0..20 {
            let mid = 0.5 * (lo + hi);
            if passes(oklch_color(mid, spec.chroma, spec.hue_deg)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        oklch_color(lo, spec.chroma, spec.hue_deg)
    }
}

fn resolve_icon_colors(surfaces: &[Color], req: IconPaletteRequest) -> StudioIconColors {
    let fav_pill = favorite_pill_alpha(req.is_dark);
    let mute_pill = muted_pill_alpha(req.is_dark);
    let pick = |dark_spec: OklchIconSpec, light_spec: OklchIconSpec| {
        let spec = if req.is_dark { dark_spec } else { light_spec };
        resolve_icon_tone(spec, surfaces, req)
    };
    StudioIconColors {
        favorite: pick(
            OklchIconSpec {
                lightness: 0.83,
                chroma: 0.145,
                hue_deg: 82.0,
                self_pill_alpha: fav_pill,
            },
            OklchIconSpec {
                lightness: 0.48,
                chroma: 0.130,
                hue_deg: 72.0,
                self_pill_alpha: fav_pill,
            },
        ),
        folder: pick(
            OklchIconSpec {
                lightness: 0.80,
                chroma: 0.115,
                hue_deg: 76.0,
                self_pill_alpha: 0.0,
            },
            OklchIconSpec {
                lightness: 0.50,
                chroma: 0.110,
                hue_deg: 68.0,
                self_pill_alpha: 0.0,
            },
        ),
        danger_rest: pick(
            OklchIconSpec {
                lightness: 0.74,
                chroma: 0.125,
                hue_deg: 22.0,
                self_pill_alpha: mute_pill,
            },
            OklchIconSpec {
                lightness: 0.48,
                chroma: 0.145,
                hue_deg: 22.0,
                self_pill_alpha: mute_pill,
            },
        ),
        caution: pick(
            OklchIconSpec {
                lightness: 0.80,
                chroma: 0.125,
                hue_deg: 62.0,
                self_pill_alpha: 0.0,
            },
            OklchIconSpec {
                lightness: 0.50,
                chroma: 0.125,
                hue_deg: 55.0,
                self_pill_alpha: 0.0,
            },
        ),
        save: pick(
            OklchIconSpec {
                lightness: 0.77,
                chroma: 0.095,
                hue_deg: 238.0,
                self_pill_alpha: 0.0,
            },
            OklchIconSpec {
                lightness: 0.49,
                chroma: 0.115,
                hue_deg: 242.0,
                self_pill_alpha: 0.0,
            },
        ),
        scenic: pick(
            OklchIconSpec {
                lightness: 0.77,
                chroma: 0.095,
                hue_deg: 168.0,
                self_pill_alpha: 0.0,
            },
            OklchIconSpec {
                lightness: 0.48,
                chroma: 0.105,
                hue_deg: 168.0,
                self_pill_alpha: 0.0,
            },
        ),
        moon: pick(
            OklchIconSpec {
                lightness: 0.76,
                chroma: 0.105,
                hue_deg: 272.0,
                self_pill_alpha: 0.0,
            },
            OklchIconSpec {
                lightness: 0.48,
                chroma: 0.125,
                hue_deg: 272.0,
                self_pill_alpha: 0.0,
            },
        ),
    }
}

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 3.0)
    } else {
        1.0
    }
}

fn worst_contrast(color: Color, surfaces: &[Color]) -> f32 {
    surfaces
        .iter()
        .map(|s| color.contrast(*s))
        .fold(f32::INFINITY, f32::min)
}

fn best_on_accent(accent: Color, dark_ink: Color) -> Color {
    if dark_ink.contrast(accent) >= Color::WHITE.contrast(accent) {
        dark_ink
    } else {
        Color::WHITE
    }
}

fn passes_accent_pair(candidate: Color, surfaces: &[Color], dark_ink: Color) -> bool {
    let on = best_on_accent(candidate, dark_ink);
    worst_contrast(candidate, surfaces) >= MIN_CONTRAST_AA
        && on.contrast(candidate) >= MIN_CONTRAST_AA
}

/// Preserves already-legible OS accents verbatim; minimally adjusts OKLab lightness along the
/// exact same hue only when contrast against chrome surfaces or on-accent ink falls below 4.5:1.
fn resolve_accent_pair(
    raw: Color,
    surfaces: &[Color],
    dark_ink: Color,
    is_dark: bool,
) -> (Color, Color) {
    if passes_accent_pair(raw, surfaces, dark_ink) {
        return (raw, best_on_accent(raw, dark_ink));
    }

    let [orig_l, a, b, _] = raw.to_oklab();
    let sample = |l: f32| Color::from_oklab_mapped([l, a, b, 1.0]);

    let candidate = if is_dark {
        let mut lo = orig_l.clamp(0.0, 0.96);
        let mut hi = 0.96_f32;
        if !passes_accent_pair(sample(hi), surfaces, dark_ink) {
            sample(hi)
        } else {
            for _ in 0..20 {
                let mid = 0.5 * (lo + hi);
                if passes_accent_pair(sample(mid), surfaces, dark_ink) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            sample(hi)
        }
    } else {
        let mut lo = 0.14_f32;
        let mut hi = orig_l.clamp(0.14, 1.0);
        if !passes_accent_pair(sample(lo), surfaces, dark_ink) {
            sample(lo)
        } else {
            for _ in 0..20 {
                let mid = 0.5 * (lo + hi);
                if passes_accent_pair(sample(mid), surfaces, dark_ink) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            sample(lo)
        }
    };

    let on = best_on_accent(candidate, dark_ink);
    (candidate, on)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_OS_ACCENTS: [(&str, u32); 8] = [
        ("windows-blue", 0x0078D4),
        ("ascii-painter-violet", 0xAC8CFF),
        ("crimson-rose", 0xE11D48),
        ("emerald", 0x10B981),
        ("windows-amber-yellow", 0xFFB900),
        ("electric-cyan", 0x00E5FF),
        ("deep-navy", 0x002B7F),
        ("neutral-graphite", 0x64748B),
    ];

    #[test]
    fn all_os_accents_pass_wcag_contrast_across_all_four_surfaces() {
        for (name, hex) in SAMPLE_OS_ACCENTS {
            let raw = Color::srgb(hex);
            for is_dark in [true, false] {
                for increased_contrast in [false, true] {
                    let t = StudioTheme::build(ThemeRequest {
                        is_dark,
                        raw_accent: raw,
                        increased_contrast,
                        text_scale: 1.0,
                    });
                    let surfaces = [t.canvas, t.panel, t.raised, t.elevated];
                    let shortfalls = t.kit.text_short_of_floor_on(&surfaces);
                    assert!(
                        shortfalls.is_empty(),
                        "contrast shortfall for {name} (dark={is_dark}, high_contrast={increased_contrast}): {shortfalls:?}"
                    );
                    assert!(
                        t.kit.c.submit_fg.contrast(t.accent) >= MIN_CONTRAST_AA,
                        "on_accent contrast too low for {name} (dark={is_dark}): {}",
                        t.kit.c.submit_fg.contrast(t.accent)
                    );
                    assert!(
                        worst_contrast(t.accent, &surfaces) >= MIN_CONTRAST_AA,
                        "accent surface contrast too low for {name} (dark={is_dark}): {}",
                        worst_contrast(t.accent, &surfaces)
                    );

                    let icon_floor = if increased_contrast {
                        MIN_CONTRAST_AAA
                    } else {
                        MIN_CONTRAST_AA
                    };
                    let roles = [
                        ("favorite", t.icons.favorite, favorite_pill_alpha(is_dark)),
                        ("folder", t.icons.folder, 0.0),
                        (
                            "danger_rest",
                            t.icons.danger_rest,
                            muted_pill_alpha(is_dark),
                        ),
                        ("caution", t.icons.caution, 0.0),
                        ("save", t.icons.save, 0.0),
                        ("scenic", t.icons.scenic, 0.0),
                        ("moon", t.icons.moon, 0.0),
                    ];
                    for (role, color, pill_alpha) in roles {
                        assert!(
                            worst_contrast(color, &surfaces) >= icon_floor - 0.01,
                            "icon role {role} surface contrast too low for {name} (dark={is_dark}, hc={increased_contrast}): {}",
                            worst_contrast(color, &surfaces)
                        );
                        if pill_alpha > 0.0 {
                            for surface in surfaces {
                                let pill_bg = blend_srgb_over(color, pill_alpha, surface);
                                assert!(
                                    color.contrast(pill_bg) >= icon_floor - 0.01,
                                    "icon role {role} active-pill contrast too low for {name} (dark={is_dark}, hc={increased_contrast}): {}",
                                    color.contrast(pill_bg)
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn legible_os_accents_are_preserved_verbatim() {
        let violet = Color::srgb(0xAC8CFF);
        let dark = StudioTheme::build(ThemeRequest {
            is_dark: true,
            raw_accent: violet,
            increased_contrast: false,
            text_scale: 1.0,
        });
        assert_eq!(dark.accent, violet);

        let win_blue = Color::srgb(0x0067C0);
        let light = StudioTheme::build(ThemeRequest {
            is_dark: false,
            raw_accent: win_blue,
            increased_contrast: false,
            text_scale: 1.0,
        });
        assert_eq!(light.accent, win_blue);
    }

    #[test]
    fn neutral_viewport_mattes_stay_achromatic_and_linear_accurate() {
        for matte in [viewport_dark(), viewport_light()] {
            let [_, a, b, _] = matte.to_oklab();
            assert!(
                a.hypot(b) < 0.005,
                "matte should be neutral, got chroma {}",
                a.hypot(b)
            );
        }
        // Linear sRGB decoding of #161619 is far darker than the buggy raw 26/255 float (~0.102).
        assert!(viewport_dark().r < 0.015);
    }

    #[test]
    fn theme_cache_hits_and_invalidates_on_any_input_change() {
        let cache = StudioThemeCache::default();
        let base = ThemeRequest {
            is_dark: true,
            raw_accent: Color::srgb(0x0078D4),
            increased_contrast: false,
            text_scale: 1.0,
        };
        let first = cache.get(base);
        let second = cache.get(base);
        assert!(Rc::ptr_eq(&first, &second));

        let different_accent = cache.get(ThemeRequest {
            raw_accent: Color::srgb(0xAC8CFF),
            ..base
        });
        assert!(!Rc::ptr_eq(&first, &different_accent));

        let scaled = cache.get(ThemeRequest {
            text_scale: 1.25,
            ..base
        });
        assert!(!Rc::ptr_eq(&different_accent, &scaled));
        assert!((scaled.kit.text_scale() - 1.25).abs() < 1e-3);
    }
}
