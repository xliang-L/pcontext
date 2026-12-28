use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("core error: {0}")]
    Core(#[from] pcontext_core::CoreError),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("cryptographic error: {0}")]
    Crypto(String),

    #[error("vault is not initialized; run `pcontext vault init` first")]
    NotInitialized,

    #[error("vault is locked; unlock with passphrase or OS keychain")]
    Locked,

    #[error("vault item not found: '{0}'")]
    ItemNotFound(String),

    #[error("requested field '{field}' not found on vault item '{item}'")]
    FieldNotFound { item: String, field: String },

    #[error("vault item '{0}' has no encrypted binary asset")]
    NoBlob(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("OS keychain error: {0}")]
    Keyring(String),

    #[error(
        "条目已在其他位置修改，请重新打开后再编辑。 / This item changed. Reopen it before saving."
    )]
    Changed,

    #[error("已有相同的记忆，请检查时间线或待确认区 / This memory already exists.")]
    DuplicateMoment,

    #[error("invalid vault input: {0}")]
    InvalidInput(String),
}

pub type Result<T> = std::result::Result<T, VaultError>;
