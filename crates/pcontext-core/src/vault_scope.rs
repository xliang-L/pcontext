//! A scene can narrow a tool's vault permissions, never widen them.
//! Ordinary rules and skills inherit parent scenes. Vault access must be explicitly mounted.
use crate::{HarnessBinding, PContextStore, Result, Scene, VaultAccess};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct VaultScope(BTreeMap<String, VaultAccess>);

impl VaultScope {
    pub fn load(store: &PContextStore, binding: &HarnessBinding) -> Result<Self> {
        let scenes = store
            .list_scenes()?
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect();
        Self::from_catalog(&scenes, binding)
    }

    pub(crate) fn from_catalog(
        scenes: &HashMap<String, Scene>,
        binding: &HarnessBinding,
    ) -> Result<Self> {
        let mut scope = BTreeMap::new();
        for id in &binding.scenes {
            let scene = scenes
                .get(id)
                .ok_or_else(|| crate::CoreError::SceneNotFound(id.clone()))?;
            let permission = if binding.enabled
                && binding.projection.mcp
                && binding.vault.allowed_scenes.contains(id)
            {
                scene.defaults.vault_access.min(binding.vault.policy)
            } else {
                VaultAccess::Deny
            };
            scope.insert(id.clone(), permission);
        }
        Ok(Self(scope))
    }

    pub fn access(&self, scene: &str) -> VaultAccess {
        self.0.get(scene).copied().unwrap_or_default()
    }
    /// Only for capabilities advertised to a tool. Actual reads check the matched scene.
    pub fn maximum(&self) -> VaultAccess {
        self.0.values().copied().max().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permissions_require_a_direct_mount_and_obey_both_limits() {
        let dir = tempfile::tempdir().unwrap();
        let store = PContextStore::new(dir.path().into());
        store.init().unwrap();
        let mut core = store.get_scene("core").unwrap();
        core.defaults.vault_access = VaultAccess::AskEachTime;
        store.save_scene(&core).unwrap();
        let mut binding = HarnessBinding::new(
            "codex",
            vec!["coding".into(), "life-admin".into()],
            VaultAccess::AskEachTime,
        );
        binding.vault.allowed_scenes.push("core".into());
        let scope = VaultScope::load(&store, &binding).unwrap();
        assert_eq!(scope.access("coding"), VaultAccess::Deny);
        assert_eq!(scope.access("core"), VaultAccess::Deny);
        assert_eq!(scope.access("life-admin"), VaultAccess::AskEachTime);
        binding.vault.policy = VaultAccess::MetadataOnly;
        assert_eq!(
            VaultScope::load(&store, &binding).unwrap().maximum(),
            VaultAccess::MetadataOnly
        );
        binding.vault.allowed_scenes.clear();
        assert_eq!(
            VaultScope::load(&store, &binding).unwrap().maximum(),
            VaultAccess::Deny
        );
    }
}
