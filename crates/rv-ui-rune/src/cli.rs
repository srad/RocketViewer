use clap::{Parser, ValueEnum};
use rv_domain::ThemeMode;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliTheme {
    System,
    Light,
    Dark,
}

impl From<CliTheme> for ThemeMode {
    fn from(value: CliTheme) -> Self {
        match value {
            CliTheme::System => ThemeMode::System,
            CliTheme::Light => ThemeMode::Light,
            CliTheme::Dark => ThemeMode::Dark,
        }
    }
}

#[derive(Debug, Clone, Parser)]
#[command(name = "rocketviewer", version, about)]
pub struct CliArgs {
    pub file: Option<PathBuf>,
    #[arg(long)]
    pub info: bool,
    #[arg(long)]
    pub self_test: bool,
    #[arg(long)]
    pub log_level: Option<String>,
    #[arg(long)]
    pub locale: Option<String>,
    #[arg(long, value_enum)]
    pub theme: Option<CliTheme>,
    #[arg(long)]
    pub pseudo_l10n: bool,
}

impl CliArgs {
    pub fn parsed_theme(&self) -> Option<ThemeMode> {
        self.theme.map(ThemeMode::from)
    }

    /// These options change how the app starts, so a running window can't take the start over.
    #[cfg(feature = "rune-ui")]
    pub fn needs_own_process(&self) -> bool {
        self.info
            || self.pseudo_l10n
            || self.theme.is_some()
            || self.locale.is_some()
            || self.log_level.is_some()
    }
}
