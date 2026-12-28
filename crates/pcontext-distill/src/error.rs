use thiserror::Error;

#[derive(Debug, Error)]
pub enum DistillError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("core error: {0}")]
    Core(#[from] pcontext_core::CoreError),

    #[error("adapter error: {0}")]
    Adapter(#[from] pcontext_adapters::AdapterError),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("glob pattern error: {0}")]
    Glob(#[from] glob::PatternError),

    #[error("distillation error: {0}")]
    Distill(String),
}

pub type Result<T> = std::result::Result<T, DistillError>;
