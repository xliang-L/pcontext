//! Safe discovery for instructions and MCP. Never read a label, filename, field,
//! ID, user-supplied description, date, place, or encrypted value on this path.
use crate::{HarnessBinding, PContextStore, VaultAccess, VaultScope, WritePolicy};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// A missing vault is normal. An unreadable one must block deletion, even
// while locked. Neither this check nor the agent directory needs plaintext.
fn open_catalog(store: &PContextStore) -> rusqlite::Result<Option<Connection>> {
    let path = store.vault_dir().join("vault.enc.db");
    if path.is_symlink() || store.vault_dir().is_symlink() {
        return Err(rusqlite::Error::InvalidPath(path));
    }
    match path.try_exists() {
        Ok(false) => return Ok(None),
        Ok(true) if path.is_file() => {}
        _ => return Err(rusqlite::Error::InvalidPath(path)),
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_millis(100))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF; BEGIN;")?;
    Ok(Some(conn))
}

fn has_moments(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='personal_moments')",
        [],
        |r| r.get(0),
    )
}

/// Owner-only deletion checks include private and pending records. Only
/// counts leave SQLite. These must never enter the tool-facing directory.
pub(crate) fn private_references(
    store: &PContextStore,
    id: &str,
    refs: &mut Vec<String>,
) -> rusqlite::Result<()> {
    let Some(conn) = open_catalog(store)? else {
        return Ok(());
    };
    let count: u64 = conn.query_row(
        "SELECT COUNT(*) FROM vault_items WHERE EXISTS (SELECT 1 FROM json_each(vault_items.scenes_json) WHERE value=?1)",
        [id], |row| row.get(0))?;
    if count > 0 {
        refs.push(format!("vault:{count}"));
    }
    if has_moments(&conn)? {
        let count: u64 = conn.query_row(
            "SELECT COUNT(*) FROM personal_moments WHERE scene=?1",
            [id],
            |row| row.get(0),
        )?;
        if count > 0 {
            refs.push(format!("moments:{count}"));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetCount {
    pub kind: String,
    pub total: usize,
    pub requestable: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetDirectory {
    pub categories: Vec<AssetCount>,
    pub unavailable: bool,
}

#[derive(Default)]
pub(crate) struct Catalog {
    rows: Vec<(&'static str, Vec<String>, VaultAccess)>,
    unavailable: bool,
}

impl Catalog {
    pub(crate) fn load(store: &PContextStore) -> Self {
        Self::read(store).unwrap_or_else(|_| Self {
            unavailable: true,
            ..Self::default()
        })
    }

    fn read(store: &PContextStore) -> rusqlite::Result<Self> {
        let mut catalog = Self::default();
        let Some(conn) = open_catalog(store)? else {
            return Ok(catalog);
        };
        let mut stmt = conn.prepare(
            "SELECT kind, scenes_json, policy,
            blob_mime IN ('image/jpeg','image/png','image/webp') FROM vault_items
            WHERE policy IN ('ask-each-time','metadata-only')",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let kind = match row.get::<_, String>(0)?.as_str() {
                "account" => "accounts",
                "identity" => "identity",
                "preference" => "preferences",
                "asset" if row.get::<_, Option<bool>>(3)? == Some(true) => "images",
                "asset" => "files",
                "secret" => "secrets",
                _ => continue,
            };
            if let Ok(scenes) = serde_json::from_str::<Vec<String>>(&row.get::<_, String>(1)?) {
                catalog.add(kind, scenes, row.get(2)?);
            }
        }
        // Older vaults gain this table on first unlock. Read-only discovery
        // must neither migrate a database nor require a passphrase.
        if has_moments(&conn)? {
            let mut stmt = conn.prepare(
                "SELECT scene, policy FROM personal_moments
                WHERE status='saved' AND policy IN ('ask-each-time','metadata-only')",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                catalog.add("memories", vec![row.get(0)?], row.get(1)?);
            }
        }
        Ok(catalog)
    }

    fn add(&mut self, kind: &'static str, scenes: Vec<String>, raw: String) {
        let policy = match raw.as_str() {
            "ask-each-time" => VaultAccess::AskEachTime,
            "metadata-only" => VaultAccess::MetadataOnly,
            _ => return,
        };
        self.rows.push((kind, scenes, policy));
    }

    pub(crate) fn directory(&self, scope: &VaultScope) -> AssetDirectory {
        if scope.maximum() == VaultAccess::Deny {
            return AssetDirectory::default();
        }
        let mut grouped = BTreeMap::new();
        for (kind, scenes, policy) in &self.rows {
            let access = scenes
                .iter()
                .map(|sc| scope.access(sc))
                .max()
                .unwrap_or_default()
                .min(*policy);
            if access == VaultAccess::Deny {
                continue;
            }
            let count = grouped.entry(kind).or_insert_with(|| AssetCount {
                kind: (*kind).into(),
                total: 0,
                requestable: 0,
            });
            count.total += 1;
            count.requestable += usize::from(access == VaultAccess::AskEachTime);
        }
        AssetDirectory {
            categories: grouped.into_values().collect(),
            unavailable: self.unavailable,
        }
    }
}

impl VaultScope {
    pub fn directory(&self, store: &PContextStore) -> AssetDirectory {
        if self.maximum() == VaultAccess::Deny {
            return AssetDirectory::default();
        }
        Catalog::load(store).directory(self)
    }
}

impl AssetDirectory {
    /// Preserve category counts when a client has a small system prompt.
    /// The full MCP instructions and the live scene check remain available.
    pub fn compact(&self, access: VaultAccess) -> String {
        if access == VaultAccess::Deny {
            return String::new();
        }
        let entries = self
            .categories
            .iter()
            .map(|group| {
                let label = if group.kind == "memories" {
                    "personal memories"
                } else {
                    &group.kind
                };
                format!("{label}: {}", group.total)
            })
            .collect::<Vec<_>>();
        let counts = if self.unavailable {
            "Directory unavailable".to_owned()
        } else if entries.is_empty() {
            "No shared assets".to_owned()
        } else {
            entries.join(" · ")
        };
        let action = if access == VaultAccess::AskEachTime {
            "Each release needs approval via `pcontext_vault_request` or `pcontext_moments_request`."
        } else {
            "Metadata only."
        };
        format!("\n## Private assets · counts only\n{counts}\nCheck `pcontext_scenes` for current access. {action}\n")
    }

    pub fn instructions(&self, binding: &HarnessBinding, access: VaultAccess) -> String {
        if !binding.enabled || !binding.projection.mcp || access == VaultAccess::Deny {
            return String::new();
        }
        let mut text = String::from("\n## Private assets · counts only\n\n");
        if self.unavailable {
            text.push_str("Directory unavailable.\n");
        } else if self.categories.is_empty() {
            text.push_str("No shared assets at last sync.\n");
        } else {
            for group in &self.categories {
                let label = if group.kind == "memories" {
                    "personal memories"
                } else {
                    &group.kind
                };
                text.push_str(&format!("- {label}: {}", group.total));
                if group.requestable > 0 {
                    text.push_str(&format!(" ({} by approval)", group.requestable));
                }
                text.push('\n');
            }
        }
        text.push_str("\nCheck `pcontext_scenes` for current access. Use `pcontext_vault_list` for permitted item metadata.\n");
        if access == VaultAccess::AskEachTime {
            text.push_str("- `pcontext_vault_request` needs item_id, reason and the minimum fields or include_blob for a temporary file.\n- `pcontext_moments_request` needs scene, query and reason. Use only the selected memories for this task.\n");
            if binding.write_policy == WritePolicy::Propose {
                text.push_str("- `pcontext_moments_propose` takes scene, title and story. Suggest a past experience for review, never as a work instruction.\n");
            }
            text.push_str("Every release needs human approval. ");
        } else {
            text.push_str("Metadata only. Personal memories are count-only. ");
        }
        text.push_str(
            "Never ask for secrets in chat. Do not copy private content into instructions.\n",
        );
        text
    }
}
