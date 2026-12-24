//! Settings shared by the CLI, the server and the library modules. A default that more than one
//! of them uses is defined here and nowhere else.

use std::path::PathBuf;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

pub const DATABASE_URL_ENV: &str = "DATABASE_URL";
/// Per-item media, captions and output written by ingest.
pub const DEFAULT_WORK_DIR: &str = "use-case-output/youtube-corpus";
/// Downloaded model bundles.
pub const DEFAULT_MODEL_DIR: &str = "use-case-output/models";
/// Caption language requested when none is named.
pub const DEFAULT_CAPTION_LANGUAGE: &str = "en";
/// Origin of the hosted frontend, which may call the local server from the browser.
pub const DEFAULT_ALLOWED_ORIGIN: &str = "https://moritzbrantner.github.io";

/// The database URL from the command line, else from `DATABASE_URL`. A blank value counts as
/// not set.
pub fn database_url(command_line: Option<String>) -> Option<String> {
    first_configured(command_line, std::env::var(DATABASE_URL_ENV).ok())
}

fn first_configured(command_line: Option<String>, environment: Option<String>) -> Option<String> {
    [command_line, environment]
        .into_iter()
        .flatten()
        .map(|value| value.trim().to_string())
        .find(|value| !value.is_empty())
}

/// `languages`, or the default caption language when the list is empty.
pub fn caption_languages_or_default(languages: Vec<String>) -> Vec<String> {
    if languages.is_empty() {
        vec![DEFAULT_CAPTION_LANGUAGE.to_string()]
    } else {
        languages
    }
}

/// Where the server keeps generated files when a request does not say.
#[derive(Debug, Clone)]
pub struct StorageDirs {
    pub work_dir: PathBuf,
    pub model_dir: PathBuf,
}

impl Default for StorageDirs {
    fn default() -> Self {
        Self {
            work_dir: PathBuf::from(DEFAULT_WORK_DIR),
            model_dir: PathBuf::from(DEFAULT_MODEL_DIR),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
}

impl AppConfig {
    pub fn from_env_and_cli(command_line: Option<String>) -> anyhow::Result<Self> {
        let database_url = database_url(command_line)
            .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required or pass --database-url"))?;
        Ok(Self { database_url })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CorpusSource {
    YoutubeUrl { url: String },
    PlaylistUrl { url: String },
    ChannelUrl { url: String },
    LocalFile { path: PathBuf },
}

impl CorpusSource {
    pub fn source_url(&self) -> String {
        match self {
            Self::YoutubeUrl { url } | Self::PlaylistUrl { url } | Self::ChannelUrl { url } => {
                url.clone()
            }
            Self::LocalFile { path } => path.to_string_lossy().into_owned(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptionConfig {
    pub enabled: bool,
    pub include_auto_captions: bool,
    pub languages: Vec<String>,
}

impl Default for CaptionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            include_auto_captions: true,
            languages: caption_languages_or_default(Vec::new()),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct YtDlpConfig {
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    #[serde(default)]
    pub cookies_from_browser: Option<BrowserCookieSource>,
    #[serde(default)]
    pub cache_dir: Option<PathBuf>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub sleep_requests_seconds: Option<f64>,
    #[serde(default)]
    pub sleep_interval_seconds: Option<f64>,
    #[serde(default)]
    pub max_sleep_interval_seconds: Option<f64>,
    #[serde(default)]
    pub socket_timeout_seconds: Option<f64>,
    #[serde(default)]
    pub retry_sleep: Option<String>,
    #[serde(default)]
    pub retries: Option<u32>,
    #[serde(default)]
    pub fragment_retries: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCookieSource {
    pub browser: String,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub keyring: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    CaptionManual,
    CaptionAuto,
    Asr,
    VisualOcr,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CaptionManual => "caption_manual",
            Self::CaptionAuto => "caption_auto",
            Self::Asr => "asr",
            Self::VisualOcr => "visual_ocr",
        }
    }
}

/// Parses the stored form written by [`SourceKind::as_str`].
impl std::str::FromStr for SourceKind {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> anyhow::Result<Self> {
        match value {
            "caption_manual" => Ok(Self::CaptionManual),
            "caption_auto" => Ok(Self::CaptionAuto),
            "asr" => Ok(Self::Asr),
            "visual_ocr" => Ok(Self::VisualOcr),
            _ => anyhow::bail!("invalid source_kind: {value}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    Hybrid,
    Fts,
    Semantic,
}

#[cfg(test)]
mod tests {
    use super::first_configured;

    fn set(value: &str) -> Option<String> {
        Some(value.to_string())
    }

    #[test]
    fn the_command_line_wins_over_the_environment() {
        assert_eq!(first_configured(set(" cli "), set("env")), set("cli"));
        assert_eq!(first_configured(None, set("env ")), set("env"));
    }

    #[test]
    fn a_blank_value_counts_as_not_set() {
        assert_eq!(first_configured(set(" "), set("env")), set("env"));
        assert_eq!(first_configured(None, set("")), None);
        assert_eq!(first_configured(None, None), None);
    }
}
