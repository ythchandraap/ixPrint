use crate::domain::preset::{validate_preset_name, Preset};
use crate::domain::settings::Paper;
use crate::domain::template::{Layout, Template};
use crate::shared::sync::RwLockExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Debug, PartialEq)]
pub enum Error {
    Invalid(String),
    HashMismatch,
    Missing,
    Storage,
    Limit,
    Changed,
    Confirm { current: String, from: String, to: String },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Revision {
    pub(crate) hash: String,
    design: Template,
}

impl Revision {
    pub fn verified(name: &str, hash: &str, raw: Value) -> Result<Self, Error> {
        validate_preset_name(name).map_err(Error::Invalid)?;
        if name.contains(['/', '\\']) || name.chars().any(char::is_control) {
            return Err(Error::Invalid("Use a single printable preset name.".into()));
        }
        let bytes = serde_json_canonicalizer::to_vec(&raw).map_err(|e| Error::Invalid(e.to_string()))?;
        if format!("{:x}", Sha256::digest(bytes)) != hash {
            return Err(Error::HashMismatch);
        }
        let design: Template = serde_json::from_value(raw).map_err(|e| Error::Invalid(e.to_string()))?;
        design.validate().map_err(Error::Invalid)?;
        Ok(Self {
            hash: hash.into(),
            design,
        })
    }
}

fn media(t: &Template) -> Paper {
    if matches!(t.layout, Layout::List { roll: true, .. }) {
        Paper::Roll { width_mm: t.width_mm }
    } else {
        Paper::Custom {
            width_mm: t.width_mm,
            height_mm: t.height_mm,
        }
    }
}

fn compatible(local: &Preset, design: &Template) -> bool {
    let target = media(design);
    if let Some(previous) = &local.design {
        return media(previous) == target;
    }
    local
        .settings
        .paper
        .as_ref()
        .is_some_and(|paper| paper == &target || (paper.size_mm().is_some() && paper.size_mm() == target.size_mm()))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Reference {
    pub preset: String,
    pub revision: String,
}

pub type Catalog = BTreeMap<String, BTreeMap<String, Vec<Revision>>>;
type Save = dyn Fn(&Catalog) -> Result<(), Error> + Send + Sync;

pub struct Registry {
    catalog: RwLock<Option<Catalog>>,
    save: Box<Save>,
}

impl Registry {
    pub fn new(initial: Option<Catalog>, save: impl Fn(&Catalog) -> Result<(), Error> + Send + Sync + 'static) -> Self {
        Self {
            catalog: RwLock::new(initial),
            save: Box::new(save),
        }
    }

    pub fn list(&self, app: &str) -> Result<Vec<Reference>, Error> {
        let guard = self.catalog.read_safe();
        let all = guard.as_ref().ok_or(Error::Storage)?;
        Ok(all
            .get(app)
            .into_iter()
            .flatten()
            .filter_map(|(name, versions)| {
                Some(Reference {
                    preset: name.clone(),
                    revision: versions.last()?.hash.clone(),
                })
            })
            .collect())
    }

    // Select the design and its hash under the same lock. A job owns this snapshot.
    pub fn resolve(
        &self,
        app: &str,
        name: &str,
        pinned: Option<&str>,
        local: Option<&Preset>,
    ) -> Result<(Reference, Preset), Error> {
        let guard = self.catalog.read_safe();
        let versions = guard
            .as_ref()
            .ok_or(Error::Storage)?
            .get(app)
            .and_then(|a| a.get(name))
            .ok_or(Error::Missing)?;
        let chosen = match pinned {
            Some(hash) => versions.iter().find(|r| r.hash == hash),
            None => versions.last(),
        }
        .ok_or(Error::Missing)?;
        let settings = local
            .filter(|p| compatible(p, &chosen.design))
            .map(|p| p.settings.clone())
            .unwrap_or_default();
        Ok((
            Reference {
                preset: name.into(),
                revision: chosen.hash.clone(),
            },
            Preset {
                design: Some(chosen.design.clone()),
                settings,
            },
        ))
    }

    pub fn register(
        &self,
        app: &str,
        name: &str,
        revision: &Revision,
        approved: Option<&str>,
    ) -> Result<Reference, Error> {
        let mut guard = self.catalog.write_safe();
        let all = guard.as_mut().ok_or(Error::Storage)?;
        let result = Reference {
            preset: name.into(),
            revision: revision.hash.clone(),
        };
        let versions = all.entry(app.into()).or_default().entry(name.into()).or_default();
        // An older tab can retry registration without rolling back the active design.
        if versions.iter().any(|old| old.hash == revision.hash) {
            return Ok(result);
        }
        if let Some(active) = versions.last() {
            if approved.is_some_and(|hash| hash != active.hash) {
                return Err(Error::Changed);
            }
            let from = media(&active.design);
            let to = media(&revision.design);
            if from != to && approved.is_none() {
                return Err(Error::Confirm {
                    current: active.hash.clone(),
                    from: from.to_string(),
                    to: to.to_string(),
                });
            }
        }
        versions.push(revision.clone());
        if let Err(error) = (self.save)(all) {
            let presets = all.get_mut(app).unwrap();
            let versions = presets.get_mut(name).unwrap();
            versions.pop();
            if versions.is_empty() {
                presets.remove(name);
            }
            if presets.is_empty() {
                all.remove(app);
            }
            return Err(error);
        }
        Ok(result)
    }
}
