//! Uniform 24×24 bold duotone SVG icon catalog and brand mark for RocketViewer's Rune UI shell.
//! Every action icon uses `currentColor` (with soft `fill-opacity` strictly on closed shapes) so
//! `rune-kit` and `StudioTheme` tint both layers cleanly across dark, light, hover, active,
//! semantic, danger, and disabled states. `BRAND_MARK` mixes `currentColor` with fixed brand
//! accents (cyan porthole and warm flame) rendered via Rune's `ColorAndCurrent` SVG path.

use rune::Icon;

// --- Brand ---

pub static BRAND_MARK: Icon = Icon {
    name: "rv-brand-mark",
    view: 24.0,
    body: r##"<path d="M7.85 11.85L4.5 15.25V17.75L8.9 16.1Z" fill="currentColor" fill-opacity="0.22"/><path d="M7.85 11.85L4.5 15.25V17.75L8.9 16.1" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M16.15 11.85L19.5 15.25V17.75L15.1 16.1Z" fill="currentColor" fill-opacity="0.22"/><path d="M16.15 11.85L19.5 15.25V17.75L15.1 16.1" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 2.4C15.15 4.35 16.65 7.85 16.35 12.3L15.1 16.1H8.9L7.65 12.3C7.35 7.85 8.85 4.35 12 2.4Z" fill="currentColor" fill-opacity="0.20" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/><circle cx="12" cy="9.5" r="2.15" fill="#38BDF8" stroke="currentColor" stroke-width="1.45"/><path d="M10.1 17.35C10.1 19.25 12 21.75 12 21.75C12 21.75 13.9 19.25 13.9 17.35Z" fill="#EA580C"/><path d="M11.1 17.55C11.1 18.65 12 19.95 12 19.95C12 19.95 12.9 18.65 12.9 17.55Z" fill="#FACC15"/>"##,
};

// --- Navigation & Mode ---

pub static IMAGE: Icon = Icon {
    name: "rv-image",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="16" rx="3" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><circle cx="8.75" cy="9.25" r="1.5" fill="currentColor"/><path d="M3.75 17L9 11.75L13.25 16L16.25 13L20.25 17" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static GRID: Icon = Icon {
    name: "rv-grid",
    view: 24.0,
    body: r#"<rect x="3.25" y="3.25" width="7.25" height="7.25" rx="2" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><rect x="13.5" y="3.25" width="7.25" height="7.25" rx="2" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><rect x="3.25" y="13.5" width="7.25" height="7.25" rx="2" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><rect x="13.5" y="13.5" width="7.25" height="7.25" rx="2" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/>"#,
};

pub static FOLDER: Icon = Icon {
    name: "rv-folder",
    view: 24.0,
    body: r#"<path d="M3 6.5C3 5.12 4.12 4 5.5 4H9.4L11.4 6.25H18.5C19.88 6.25 21 7.37 21 8.75V17.5C21 18.88 19.88 20 18.5 20H5.5C4.12 20 3 18.88 3 17.5V6.5Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static FOLDER_UP: Icon = Icon {
    name: "rv-folder-up",
    view: 24.0,
    body: r#"<path d="M3 6.5C3 5.12 4.12 4 5.5 4H9.4L11.4 6.25H18.5C19.88 6.25 21 7.37 21 8.75V17.5C21 18.88 19.88 20 18.5 20H5.5C4.12 20 3 18.88 3 17.5V6.5Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 16.25V10.25M9.25 12.75L12 10L14.75 12.75" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

// --- Editing ---

pub static ROTATE_CCW: Icon = Icon {
    name: "rv-rotate-ccw",
    view: 24.0,
    body: r#"<path d="M6.43 6.98A7.50 7.50 0 1 1 6.09 16.62" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/><path d="M6.43 2.83V6.98H10.58" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ROTATE_CW: Icon = Icon {
    name: "rv-rotate-cw",
    view: 24.0,
    body: r#"<path d="M17.57 6.98A7.50 7.50 0 1 0 17.91 16.62" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/><path d="M17.57 2.83V6.98H13.42" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static FLIP_H: Icon = Icon {
    name: "rv-flip-h",
    view: 24.0,
    body: r#"<path d="M12 3.5V6M12 10.75V13.25M12 18V20.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/><path d="M8.5 6.75L3.25 17.25H8.5V6.75Z" fill="currentColor" fill-opacity="0.24" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M15.5 6.75L20.75 17.25H15.5V6.75Z" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static FLIP_V: Icon = Icon {
    name: "rv-flip-v",
    view: 24.0,
    body: r#"<path d="M3.5 12H6M10.75 12H13.25M18 12H20.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/><path d="M6.75 8.5L17.25 3.25V8.5H6.75Z" fill="currentColor" fill-opacity="0.24" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M6.75 15.5L17.25 20.75V15.5H6.75Z" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static CROP: Icon = Icon {
    name: "rv-crop",
    view: 24.0,
    body: r#"<rect x="7" y="7" width="10" height="10" rx="1" fill="currentColor" fill-opacity="0.16"/><path d="M7 3V15.25C7 16.22 7.78 17 8.75 17H21" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M3 7H15.25C16.22 7 17 7.78 17 8.75V21" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static RESIZE: Icon = Icon {
    name: "rv-resize",
    view: 24.0,
    body: r#"<rect x="3.25" y="3.25" width="17.5" height="17.5" rx="2.5" fill="currentColor" fill-opacity="0.10" stroke="currentColor" stroke-width="1.85"/><path d="M3.25 12.25H9.75A2 2 0 0 1 11.75 14.25V20.75H5.75A2.5 2.5 0 0 1 3.25 18.25Z" fill="currentColor" fill-opacity="0.24" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M13.5 10.5L17.75 6.25M14 6.25H17.75V10" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static UNDO: Icon = Icon {
    name: "rv-undo",
    view: 24.0,
    body: r#"<path d="M8.5 5.25L4 9.75L8.5 14.25" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.5 9.75H14.25A5 5 0 0 1 14.25 19.75H10" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/>"#,
};

pub static REDO: Icon = Icon {
    name: "rv-redo",
    view: 24.0,
    body: r#"<path d="M15.5 5.25L20 9.75L15.5 14.25" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/><path d="M19.5 9.75H9.75A5 5 0 0 0 9.75 19.75H14" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/>"#,
};

pub static RESET: Icon = Icon {
    name: "rv-reset",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="2.25" fill="currentColor"/><path d="M6.43 6.98A7.50 7.50 0 1 1 6.09 16.62" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/><path d="M6.43 2.83V6.98H10.58" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static LOCK: Icon = Icon {
    name: "rv-lock",
    view: 24.0,
    body: r#"<rect x="4.75" y="10.5" width="14.5" height="10" rx="2.5" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M8.25 10.5V7.5A3.75 3.75 0 0 1 15.75 7.5V10.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/><circle cx="12" cy="15.5" r="1.25" fill="currentColor"/>"#,
};

pub static UNLOCK: Icon = Icon {
    name: "rv-unlock",
    view: 24.0,
    body: r#"<rect x="4.75" y="10.5" width="14.5" height="10" rx="2.5" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M8.25 10.5V7.5A3.75 3.75 0 0 1 15.35 5.75" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/><circle cx="12" cy="15.5" r="1.25" fill="currentColor"/>"#,
};

// --- View & Chrome ---

pub static ZOOM_IN: Icon = Icon {
    name: "rv-zoom-in",
    view: 24.0,
    body: r#"<circle cx="10.5" cy="10.5" r="7" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M15.75 15.75L20.75 20.75M10.5 7.5V13.5M7.5 10.5H13.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static ZOOM_OUT: Icon = Icon {
    name: "rv-zoom-out",
    view: 24.0,
    body: r#"<circle cx="10.5" cy="10.5" r="7" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M15.75 15.75L20.75 20.75M7.5 10.5H13.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static MAXIMIZE: Icon = Icon {
    name: "rv-maximize",
    view: 24.0,
    body: r#"<rect x="7.5" y="7.5" width="9" height="9" rx="1.5" fill="currentColor" fill-opacity="0.14"/><path d="M4 9V4H9M15 4H20V9M20 15V20H15M9 20H4V15" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static MINIMIZE: Icon = Icon {
    name: "rv-minimize",
    view: 24.0,
    body: r#"<path d="M9 4V9H4M20 9H15V4M15 20V15H20M4 15H9V20" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static CHECKERBOARD: Icon = Icon {
    name: "rv-checkerboard",
    view: 24.0,
    body: r#"<rect x="3.5" y="3.5" width="17" height="17" rx="2.5" fill="currentColor" fill-opacity="0.10" stroke="currentColor" stroke-width="1.85"/><path d="M6 4.45H12V12H4.45V6A1.55 1.55 0 0 1 6 4.45Z" fill="currentColor"/><path d="M12 12H19.55V18A1.55 1.55 0 0 1 18 19.55H12V12Z" fill="currentColor"/>"#,
};

pub static SIDEBAR: Icon = Icon {
    name: "rv-sidebar",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="16" rx="2.5" fill="currentColor" fill-opacity="0.10" stroke="currentColor" stroke-width="1.85"/><path d="M14.5 4H18.5A2.5 2.5 0 0 1 21 6.5V17.5A2.5 2.5 0 0 1 18.5 20H14.5Z" fill="currentColor" fill-opacity="0.22"/><path d="M14.5 4V20" stroke="currentColor" stroke-width="1.85"/>"#,
};

pub static SUN: Icon = Icon {
    name: "rv-sun",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="3.75" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.85"/><path d="M12 2.5V4.35M12 19.65V21.5M2.5 12H4.35M19.65 12H21.5M5.28 5.28L6.6 6.6M17.4 17.4L18.72 18.72M18.72 5.28L17.4 6.6M6.6 17.4L5.28 18.72" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static MOON: Icon = Icon {
    name: "rv-moon",
    view: 24.0,
    body: r#"<path d="M19.75 14.75A7.75 7.75 0 0 1 9.25 4.25A8.25 8.25 0 1 0 19.75 14.75Z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static MONITOR: Icon = Icon {
    name: "rv-monitor",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="12.5" rx="2.5" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M8.25 20H15.75M12 16.5V20" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static GLOBE: Icon = Icon {
    name: "rv-globe",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.5" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.85"/><path d="M3.75 12H20.25M12 3.5C14.75 6 14.75 18 12 20.5C9.25 18 9.25 6 12 3.5Z" stroke="currentColor" stroke-width="1.85"/>"#,
};

pub static TERMINAL: Icon = Icon {
    name: "rv-terminal",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="16" rx="2.5" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M7.25 9.25L10.5 12L7.25 14.75M12.5 15H16.75" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static SETTINGS: Icon = Icon {
    name: "rv-settings",
    view: 24.0,
    body: r#"<path d="M10.08 5.32L10.26 2.61L13.74 2.61L13.92 5.32A6.95 6.95 0 0 1 16.83 7.00L19.26 5.80L21.00 8.81L18.74 10.32A6.95 6.95 0 0 1 18.74 13.68L21.00 15.19L19.26 18.20L16.83 17.00A6.95 6.95 0 0 1 13.92 18.68L13.74 21.39L10.26 21.39L10.08 18.68A6.95 6.95 0 0 1 7.17 17.00L4.74 18.20L3.00 15.19L5.26 13.68A6.95 6.95 0 0 1 5.26 10.32L3.00 8.81L4.74 5.80L7.17 7.00A6.95 6.95 0 0 1 10.08 5.32ZM15.15 12.00A3.15 3.15 0 1 0 8.85 12.00A3.15 3.15 0 1 0 15.15 12.00Z" fill="currentColor" fill-opacity="0.16" fill-rule="evenodd"/><path d="M10.08 5.32L10.26 2.61L13.74 2.61L13.92 5.32A6.95 6.95 0 0 1 16.83 7.00L19.26 5.80L21.00 8.81L18.74 10.32A6.95 6.95 0 0 1 18.74 13.68L21.00 15.19L19.26 18.20L16.83 17.00A6.95 6.95 0 0 1 13.92 18.68L13.74 21.39L10.26 21.39L10.08 18.68A6.95 6.95 0 0 1 7.17 17.00L4.74 18.20L3.00 15.19L5.26 13.68A6.95 6.95 0 0 1 5.26 10.32L3.00 8.81L4.74 5.80L7.17 7.00A6.95 6.95 0 0 1 10.08 5.32Z" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><circle cx="12" cy="12" r="3.15" stroke="currentColor" stroke-width="1.85"/>"#,
};

// --- File & OS ---

pub static STAR: Icon = Icon {
    name: "rv-star",
    view: 24.0,
    body: r#"<path d="M12 3.25L14.65 9.1L21 9.75L16.15 14.1L17.6 20.4L12 17.1L6.4 20.4L7.85 14.1L3 9.75L9.35 9.1Z" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static STAR_FILLED: Icon = Icon {
    name: "rv-star-filled",
    view: 24.0,
    body: r#"<path d="M12 3.25L14.65 9.1L21 9.75L16.15 14.1L17.6 20.4L12 17.1L6.4 20.4L7.85 14.1L3 9.75L9.35 9.1Z" fill="currentColor" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static COPY: Icon = Icon {
    name: "rv-copy",
    view: 24.0,
    body: r#"<rect x="8.25" y="8.25" width="12" height="12" rx="2" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M15.75 8.25V5.75A2 2 0 0 0 13.75 3.75H5.75A2 2 0 0 0 3.75 5.75V13.75A2 2 0 0 0 5.75 15.75H8.25" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static CLIPBOARD: Icon = Icon {
    name: "rv-clipboard",
    view: 24.0,
    body: r#"<path d="M8.5 5.25H7A2.25 2.25 0 0 0 4.75 7.5V18.5A2.25 2.25 0 0 0 7 20.75H17A2.25 2.25 0 0 0 19.25 18.5V7.5A2.25 2.25 0 0 0 17 5.25H15.5V7H8.5Z" fill="currentColor" fill-opacity="0.16"/><path d="M8.5 5.25H7A2.25 2.25 0 0 0 4.75 7.5V18.5A2.25 2.25 0 0 0 7 20.75H17A2.25 2.25 0 0 0 19.25 18.5V7.5A2.25 2.25 0 0 0 17 5.25H15.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><rect x="8.5" y="3" width="7" height="4" rx="1.25" fill="currentColor" fill-opacity="0.24" stroke="currentColor" stroke-width="1.85"/><path d="M8.5 11.5H15.5M8.5 15.25H13.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static SAVE: Icon = Icon {
    name: "rv-save",
    view: 24.0,
    body: r#"<path d="M5.75 4H16L19.75 7.75V18.75A1.75 1.75 0 0 1 18 20.5H6A1.75 1.75 0 0 1 4.25 18.75V5.75A1.75 1.75 0 0 1 5.75 4Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M8.25 4V9H14.75V4M7.75 20.5V14.25H16.25V20.5" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static FOLDER_OPEN: Icon = Icon {
    name: "rv-folder-open",
    view: 24.0,
    body: r#"<path d="M3 18.75V6.25A2 2 0 0 1 5 4.25H9.25L11.35 6.5H18.25A2 2 0 0 1 20.25 8.5V10.75" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M3 18.75L5.35 11H21L18.65 18.75H3Z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static EXTERNAL_LINK: Icon = Icon {
    name: "rv-external-link",
    view: 24.0,
    body: r#"<rect x="4" y="6.5" width="13.5" height="13.5" rx="2.5" fill="currentColor" fill-opacity="0.12"/><path d="M14.25 4H20V9.75M20 4L11.25 12.75" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M17.5 14V18A2 2 0 0 1 15.5 20H6A2 2 0 0 1 4 18V8.5A2 2 0 0 1 6 6.5H10" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static WALLPAPER: Icon = Icon {
    name: "rv-wallpaper",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="12.5" rx="2.5" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><circle cx="8" cy="8.25" r="1.25" fill="currentColor"/><path d="M4.25 15.25L9.75 10.5L13.5 13.75L16.25 11.25L19.75 15.25M8.5 20H15.5M12 16.5V20" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static LOCK_SCREEN: Icon = Icon {
    name: "rv-lock-screen",
    view: 24.0,
    body: r#"<path d="M12.25 4H5.5A2.5 2.5 0 0 0 3 6.5V14A2.5 2.5 0 0 0 5.5 16.5H18.5A2.5 2.5 0 0 0 21 14V13.5H14.25A2 2 0 0 1 12.25 11.5Z" fill="currentColor" fill-opacity="0.14"/><path d="M12.25 4H5.5A2.5 2.5 0 0 0 3 6.5V14A2.5 2.5 0 0 0 5.5 16.5H18.5A2.5 2.5 0 0 0 21 14V13.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.5 20H15.5M12 16.5V20" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/><rect x="14.25" y="6.25" width="6.75" height="5.25" rx="1.25" fill="currentColor" fill-opacity="0.24" stroke="currentColor" stroke-width="1.75"/><path d="M15.75 6.25V4.85A1.88 1.88 0 0 1 19.5 4.85V6.25" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
};

pub static TRASH: Icon = Icon {
    name: "rv-trash",
    view: 24.0,
    body: r#"<path d="M4.25 6.5H19.75M9 6.5V4H15V6.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.25 6.5L7.4 19.75H16.6L17.75 6.5H6.25Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.25 10.5V16M13.75 10.5V16" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static CLOSE: Icon = Icon {
    name: "rv-close",
    view: 24.0,
    body: r#"<path d="M6 6L18 18M18 6L6 18" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/>"#,
};

pub static ALERT: Icon = Icon {
    name: "rv-alert",
    view: 24.0,
    body: r#"<path d="M12 3.5L21 19.75H3L12 3.5Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M12 9.5V14M12 16.8V17.3" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static CHECK_CIRCLE: Icon = Icon {
    name: "rv-check-circle",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.5" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85"/><path d="M8.5 12.25L10.85 14.6L15.75 9.7" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

// --- Playback ---

pub static PLAY: Icon = Icon {
    name: "rv-play",
    view: 24.0,
    body: r#"<path d="M7 4.75L19.25 12L7 19.25V4.75Z" fill="currentColor" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static PAUSE: Icon = Icon {
    name: "rv-pause",
    view: 24.0,
    body: r#"<rect x="6" y="4.75" width="4.25" height="14.5" rx="1.25" fill="currentColor"/><rect x="13.75" y="4.75" width="4.25" height="14.5" rx="1.25" fill="currentColor"/>"#,
};

pub static SKIP_BACK: Icon = Icon {
    name: "rv-skip-back",
    view: 24.0,
    body: r#"<path d="M5.5 5.25V18.75" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/><path d="M18.75 5.75L9.75 12L18.75 18.25V5.75Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static SKIP_FORWARD: Icon = Icon {
    name: "rv-skip-forward",
    view: 24.0,
    body: r#"<path d="M18.5 5.25V18.75" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/><path d="M5.25 5.75L14.25 12L5.25 18.25V5.75Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/>"#,
};

pub static VOLUME: Icon = Icon {
    name: "rv-volume",
    view: 24.0,
    body: r#"<path d="M3.75 9.25H7.75L13 4.75V19.25L7.75 14.75H3.75V9.25Z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M16.5 8.25A5.25 5.25 0 0 1 16.5 15.75M19 5.75A8.75 8.75 0 0 1 19 18.25" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

pub static VOLUME_MUTE: Icon = Icon {
    name: "rv-volume-mute",
    view: 24.0,
    body: r#"<path d="M3.75 9.25H7.75L13 4.75V19.25L7.75 14.75H3.75V9.25Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M16.25 9L21 15M21 9L16.25 15" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/>"#,
};

pub static REPEAT: Icon = Icon {
    name: "rv-repeat",
    view: 24.0,
    body: r#"<path d="M3.75 11.25V10A3.75 3.75 0 0 1 7.5 6.25H20M20.25 12.75V14A3.75 3.75 0 0 1 16.5 17.75H4" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/><path d="M16.75 2.75L20.25 6.25L16.75 9.75M7.25 14.25L3.75 17.75L7.25 21.25" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_icons_have_24px_viewbox_and_unique_names() {
        let catalog: &[&Icon] = &[
            &BRAND_MARK,
            &IMAGE,
            &GRID,
            &FOLDER,
            &FOLDER_UP,
            &ROTATE_CCW,
            &ROTATE_CW,
            &FLIP_H,
            &FLIP_V,
            &CROP,
            &RESIZE,
            &UNDO,
            &REDO,
            &RESET,
            &LOCK,
            &UNLOCK,
            &ZOOM_IN,
            &ZOOM_OUT,
            &MAXIMIZE,
            &MINIMIZE,
            &CHECKERBOARD,
            &SIDEBAR,
            &SUN,
            &MOON,
            &MONITOR,
            &GLOBE,
            &TERMINAL,
            &SETTINGS,
            &STAR,
            &STAR_FILLED,
            &COPY,
            &CLIPBOARD,
            &SAVE,
            &FOLDER_OPEN,
            &EXTERNAL_LINK,
            &WALLPAPER,
            &LOCK_SCREEN,
            &TRASH,
            &CLOSE,
            &ALERT,
            &CHECK_CIRCLE,
            &PLAY,
            &PAUSE,
            &SKIP_BACK,
            &SKIP_FORWARD,
            &VOLUME,
            &VOLUME_MUTE,
            &REPEAT,
        ];
        let mut names = HashSet::new();
        for glyph in catalog {
            assert_eq!(
                glyph.view, 24.0,
                "icon {} must use 24px viewBox",
                glyph.name
            );
            assert!(!glyph.name.is_empty());
            assert!(!glyph.body.trim().is_empty());
            assert!(
                glyph.view_box().is_some(),
                "invalid viewBox for {}",
                glyph.name
            );
            assert!(
                names.insert(glyph.name),
                "duplicate icon name: {}",
                glyph.name
            );
            if glyph.name == BRAND_MARK.name {
                assert!(
                    glyph.body.contains("currentColor") && glyph.body.contains("fill=\"#"),
                    "BRAND_MARK should mix currentColor with brand hex accents"
                );
                // Every element in a ColorAndCurrent icon must specify `fill=` so rune-svg never defaults to black.
                for tag in glyph.body.split('<').skip(1) {
                    assert!(
                        tag.contains("fill=\""),
                        "BRAND_MARK element missing explicit fill attribute: <{tag}"
                    );
                }
            } else {
                assert!(
                    !glyph.body.contains("fill=\"#")
                        && !glyph.body.contains("stroke=\"#")
                        && !glyph.body.contains("stop-color=\"#"),
                    "action icon {} must stay pure currentColor",
                    glyph.name
                );
            }
        }
    }
}
