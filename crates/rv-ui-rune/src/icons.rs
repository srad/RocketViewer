//! Uniform 16x16 stroke SVG icon catalog for RocketViewer's Rune UI shell.
//! Every icon uses `currentColor` so `rune-kit` automatically tints it across light, dark,
//! hover, pressed, active, and danger states.

use rune::Icon;

// --- Navigation & Mode ---

pub static IMAGE: Icon = Icon {
    name: "rv-image",
    view: 16.0,
    body: r#"<rect x="2" y="2.5" width="12" height="11" rx="1.75" stroke="currentColor" stroke-width="1.5"/><circle cx="5.75" cy="6" r="1" fill="currentColor"/><path d="M2.5 11.5L6 8L9 11L11 9L13.5 11.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static GRID: Icon = Icon {
    name: "rv-grid",
    view: 16.0,
    body: r#"<rect x="2" y="2" width="4.75" height="4.75" rx="1" stroke="currentColor" stroke-width="1.5"/><rect x="9.25" y="2" width="4.75" height="4.75" rx="1" stroke="currentColor" stroke-width="1.5"/><rect x="2" y="9.25" width="4.75" height="4.75" rx="1" stroke="currentColor" stroke-width="1.5"/><rect x="9.25" y="9.25" width="4.75" height="4.75" rx="1" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static FOLDER: Icon = Icon {
    name: "rv-folder",
    view: 16.0,
    body: r#"<path d="M2 4C2 3.17 2.67 2.5 3.5 2.5H6.2L7.7 4H12.5C13.33 4 14 4.67 14 5.5V12C14 12.83 13.33 13.5 12.5 13.5H3.5C2.67 13.5 2 12.83 2 12V4Z" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static FOLDER_UP: Icon = Icon {
    name: "rv-folder-up",
    view: 16.0,
    body: r#"<path d="M2 4C2 3.17 2.67 2.5 3.5 2.5H6.2L7.7 4H12.5C13.33 4 14 4.67 14 5.5V12C14 12.83 13.33 13.5 12.5 13.5H3.5C2.67 13.5 2 12.83 2 12V4Z" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 10.75V6.75M6.25 8.5L8 6.75L9.75 8.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

// --- Editing ---

pub static ROTATE_CCW: Icon = Icon {
    name: "rv-rotate-ccw",
    view: 16.0,
    body: r#"<path d="M3.25 6.5A5.25 5.25 0 1 1 4.1 11.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M2.75 3.25V6.75H6.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ROTATE_CW: Icon = Icon {
    name: "rv-rotate-cw",
    view: 16.0,
    body: r#"<path d="M12.75 6.5A5.25 5.25 0 1 0 11.9 11.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M13.25 3.25V6.75H9.75" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static FLIP_H: Icon = Icon {
    name: "rv-flip-h",
    view: 16.0,
    body: r#"<path d="M8 2V14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M5.5 4.25L2.25 11.75H5.5V4.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M10.5 4.25L13.75 11.75H10.5V4.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static FLIP_V: Icon = Icon {
    name: "rv-flip-v",
    view: 16.0,
    body: r#"<path d="M2 8H14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M4.25 5.5L11.75 2.25V5.5H4.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M4.25 10.5L11.75 13.75V10.5H4.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static CROP: Icon = Icon {
    name: "rv-crop",
    view: 16.0,
    body: r#"<path d="M4.5 2V11.5H14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M2 4.5H11.5V14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static RESIZE: Icon = Icon {
    name: "rv-resize",
    view: 16.0,
    body: r#"<path d="M9.5 2.5H13.5V6.5M13.5 2.5L9.25 6.75" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.5 13.5H2.5V9.5M2.5 13.5L6.75 9.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static UNDO: Icon = Icon {
    name: "rv-undo",
    view: 16.0,
    body: r#"<path d="M5.5 3.5L2.5 6.5L5.5 9.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M2.75 6.5H9.5A3.5 3.5 0 0 1 9.5 13.5H6.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static REDO: Icon = Icon {
    name: "rv-redo",
    view: 16.0,
    body: r#"<path d="M10.5 3.5L13.5 6.5L10.5 9.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M13.25 6.5H6.5A3.5 3.5 0 0 0 6.5 13.5H9.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static RESET: Icon = Icon {
    name: "rv-reset",
    view: 16.0,
    body: r#"<path d="M13.25 8A5.25 5.25 0 1 1 11.7 4.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M12.5 2V5H9.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static LOCK: Icon = Icon {
    name: "rv-lock",
    view: 16.0,
    body: r#"<rect x="3.25" y="7" width="9.5" height="6.75" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M5.5 7V5A2.5 2.5 0 0 1 10.5 5V7" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static UNLOCK: Icon = Icon {
    name: "rv-unlock",
    view: 16.0,
    body: r#"<rect x="3.25" y="7" width="9.5" height="6.75" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M5.5 7V5A2.5 2.5 0 0 1 10.25 3.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

// --- View & Chrome ---

pub static ZOOM_IN: Icon = Icon {
    name: "rv-zoom-in",
    view: 16.0,
    body: r#"<circle cx="7" cy="7" r="4.75" stroke="currentColor" stroke-width="1.5"/><path d="M10.6 10.6L14 14M7 5V9M5 7H9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static ZOOM_OUT: Icon = Icon {
    name: "rv-zoom-out",
    view: 16.0,
    body: r#"<circle cx="7" cy="7" r="4.75" stroke="currentColor" stroke-width="1.5"/><path d="M10.6 10.6L14 14M5 7H9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static MAXIMIZE: Icon = Icon {
    name: "rv-maximize",
    view: 16.0,
    body: r#"<path d="M2.5 6V2.5H6M10 2.5H13.5V6M13.5 10V13.5H10M6 13.5H2.5V10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static MINIMIZE: Icon = Icon {
    name: "rv-minimize",
    view: 16.0,
    body: r#"<path d="M6 2.5V6H2.5M13.5 6H10V2.5M10 13.5V10H13.5M2.5 10H6V13.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static CHECKERBOARD: Icon = Icon {
    name: "rv-checkerboard",
    view: 16.0,
    body: r#"<rect x="2.25" y="2.25" width="11.5" height="11.5" rx="1.5" stroke="currentColor" stroke-width="1.5"/><rect x="3" y="3" width="5" height="5" fill="currentColor"/><rect x="8" y="8" width="5" height="5" fill="currentColor"/>"#,
};

pub static SIDEBAR: Icon = Icon {
    name: "rv-sidebar",
    view: 16.0,
    body: r#"<rect x="2" y="2.5" width="12" height="11" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M10 2.5V13.5" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static SUN: Icon = Icon {
    name: "rv-sun",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.75" stroke="currentColor" stroke-width="1.5"/><path d="M8 1.75V3M8 13V14.25M1.75 8H3M13 8H14.25M3.6 3.6L4.5 4.5M11.5 11.5L12.4 12.4M12.4 3.6L11.5 4.5M4.5 11.5L3.6 12.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static MOON: Icon = Icon {
    name: "rv-moon",
    view: 16.0,
    body: r#"<path d="M13 9.75A5.25 5.25 0 0 1 6.25 3A5.5 5.5 0 1 0 13 9.75Z" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static MONITOR: Icon = Icon {
    name: "rv-monitor",
    view: 16.0,
    body: r#"<rect x="2" y="2.5" width="12" height="8.25" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M5.5 13.5H10.5M8 10.75V13.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static GLOBE: Icon = Icon {
    name: "rv-globe",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.75" stroke="currentColor" stroke-width="1.5"/><path d="M2.5 8H13.5M8 2.25C9.75 4 9.75 12 8 13.75C6.25 12 6.25 4 8 2.25Z" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static TERMINAL: Icon = Icon {
    name: "rv-terminal",
    view: 16.0,
    body: r#"<rect x="2" y="2.5" width="12" height="11" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M4.75 6.25L7 8.25L4.75 10.25M8.5 10.25H11.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static SETTINGS: Icon = Icon {
    name: "rv-settings",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.25" stroke="currentColor" stroke-width="1.5"/><path d="M8 1.75V3.1M8 12.9V14.25M1.75 8H3.1M12.9 8H14.25M3.58 3.58L4.53 4.53M11.47 11.47L12.42 12.42M12.42 3.58L11.47 4.53M4.53 11.47L3.58 12.42" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

// --- File & OS ---

pub static STAR: Icon = Icon {
    name: "rv-star",
    view: 16.0,
    body: r#"<path d="M8 2.1L9.75 6.1L14.1 6.5L10.8 9.4L11.8 13.7L8 11.45L4.2 13.7L5.2 9.4L1.9 6.5L6.25 6.1Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static STAR_FILLED: Icon = Icon {
    name: "rv-star-filled",
    view: 16.0,
    body: r#"<path d="M8 2.1L9.75 6.1L14.1 6.5L10.8 9.4L11.8 13.7L8 11.45L4.2 13.7L5.2 9.4L1.9 6.5L6.25 6.1Z" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static COPY: Icon = Icon {
    name: "rv-copy",
    view: 16.0,
    body: r#"<rect x="5.5" y="5.5" width="8" height="8" rx="1.25" stroke="currentColor" stroke-width="1.5"/><path d="M10.5 5.5V3.75A1.25 1.25 0 0 0 9.25 2.5H3.75A1.25 1.25 0 0 0 2.5 3.75V9.25A1.25 1.25 0 0 0 3.75 10.5H5.5" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static CLIPBOARD: Icon = Icon {
    name: "rv-clipboard",
    view: 16.0,
    body: r#"<rect x="3" y="3.25" width="10" height="10.75" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M5.75 2H10.25V4.5H5.75V2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static SAVE: Icon = Icon {
    name: "rv-save",
    view: 16.0,
    body: r#"<path d="M3 2.5H11L13.5 5V13.5H3V2.5Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M5.5 2.5V6H10V2.5M5.5 13.5V9.5H10.5V13.5" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static FOLDER_OPEN: Icon = Icon {
    name: "rv-folder-open",
    view: 16.0,
    body: r#"<path d="M2 12.75V4A1.25 1.25 0 0 1 3.25 2.75H6.2L7.7 4.25H12.5A1.25 1.25 0 0 1 13.75 5.5V7" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M2 12.75L3.75 7.25H14.25L12.5 12.75H2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static EXTERNAL_LINK: Icon = Icon {
    name: "rv-external-link",
    view: 16.0,
    body: r#"<path d="M9.5 2.5H13.5V6.5M13.5 2.5L7.5 8.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 9.25V12.25A1.25 1.25 0 0 1 10.75 13.5H3.75A1.25 1.25 0 0 1 2.5 12.25V5.25A1.25 1.25 0 0 1 3.75 4H6.75" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static WALLPAPER: Icon = Icon {
    name: "rv-wallpaper",
    view: 16.0,
    body: r#"<rect x="2" y="2.5" width="12" height="8.5" rx="1.5" stroke="currentColor" stroke-width="1.5"/><path d="M2.5 9.5L5.5 6.75L8 9L10.25 7.25L13.5 10M5.75 13.5H10.25M8 11V13.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static LOCK_SCREEN: Icon = Icon {
    name: "rv-lock-screen",
    view: 16.0,
    body: r#"<rect x="2" y="2.25" width="12" height="11.5" rx="1.75" stroke="currentColor" stroke-width="1.5"/><rect x="5.5" y="7.75" width="5" height="3.75" rx="0.75" stroke="currentColor" stroke-width="1.5"/><path d="M6.5 7.75V6.5A1.5 1.5 0 0 1 9.5 6.5V7.75" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static TRASH: Icon = Icon {
    name: "rv-trash",
    view: 16.0,
    body: r#"<path d="M2.75 4.25H13.25M6 4.25V2.5H10V4.25M4.25 4.25L5 13.5H11L11.75 4.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.75 7V11M9.25 7V11" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static CLOSE: Icon = Icon {
    name: "rv-close",
    view: 16.0,
    body: r#"<path d="M4 4L12 12M12 4L4 12" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static ALERT: Icon = Icon {
    name: "rv-alert",
    view: 16.0,
    body: r#"<path d="M8 2.25L14 13.25H2L8 2.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M8 6.5V9.5M8 11.4V11.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

// --- Playback ---

pub static PLAY: Icon = Icon {
    name: "rv-play",
    view: 16.0,
    body: r#"<path d="M4.5 3L12.75 8L4.5 13V3Z" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static PAUSE: Icon = Icon {
    name: "rv-pause",
    view: 16.0,
    body: r#"<rect x="4" y="3" width="2.75" height="10" rx="0.75" fill="currentColor"/><rect x="9.25" y="3" width="2.75" height="10" rx="0.75" fill="currentColor"/>"#,
};

pub static SKIP_BACK: Icon = Icon {
    name: "rv-skip-back",
    view: 16.0,
    body: r#"<path d="M3.5 3.5V12.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M12.5 3.75L6.5 8L12.5 12.25V3.75Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static SKIP_FORWARD: Icon = Icon {
    name: "rv-skip-forward",
    view: 16.0,
    body: r#"<path d="M12.5 3.5V12.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M3.5 3.75L9.5 8L3.5 12.25V3.75Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static VOLUME: Icon = Icon {
    name: "rv-volume",
    view: 16.0,
    body: r#"<path d="M2.5 6.25H5.25L8.75 3.25V12.75L5.25 9.75H2.5V6.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M11.25 5.5A3.5 3.5 0 0 1 11.25 10.5M13 3.75A6 6 0 0 1 13 12.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static VOLUME_MUTE: Icon = Icon {
    name: "rv-volume-mute",
    view: 16.0,
    body: r#"<path d="M2.5 6.25H5.25L8.75 3.25V12.75L5.25 9.75H2.5V6.25Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M11 6L14 10M14 6L11 10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};
