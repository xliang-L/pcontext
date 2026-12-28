use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("{0}")]
    Conflict(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("TOML parse error: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("TOML serialize error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("YAML error: {0}")]
    Yaml(#[from] serde_yaml::Error),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("invalid identifier '{0}': use lowercase letters, digits, '-' or '_'")]
    InvalidId(String),

    #[error("PContext home is not initialized at '{0}'; run `pcontext init` first")]
    NotInitialized(String),

    #[error("scene not found: '{0}'")]
    SceneNotFound(String),

    #[error("scene '{id}' is still referenced by: {}", references.join(", "))]
    SceneInUse { id: String, references: Vec<String> },

    #[error("context item not found: '{kind}/{id}'")]
    ItemNotFound { kind: String, id: String },

    #[error("scene inheritance cycle detected involving '{0}'")]
    CycleDetected(String),

    #[error("skill not found: '{0}'")]
    SkillNotFound(String),

    #[error("binding not found: '{0}'")]
    BindingNotFound(String),

    #[error("inbox candidate not found: '{0}'")]
    CandidateNotFound(String),

    #[error("invalid markdown frontmatter in '{path}': {reason}")]
    InvalidFrontmatter { path: String, reason: String },
}

pub type Result<T> = std::result::Result<T, CoreError>;
