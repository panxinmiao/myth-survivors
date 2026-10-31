//! Read the source attachment lookup and address the same baked M2 bones Myth poses.
use anyhow::{Context, Result};
use benilla_formats::parse_m2_skeleton;
use menilla_assets::source_attachments::{self, AttachmentPoints};
use myth::prelude::*;
use serde_json::Value;
use std::{cell::Cell, collections::BTreeMap};

pub struct AttachmentLibrary {
    models: BTreeMap<String, AttachmentPoints>,
    exact: Cell<u64>,
    fallback: Cell<u64>,
    root: Cell<u64>,
}

impl AttachmentLibrary {
    pub fn load(source: &crate::assets::content::WowSource, manifest: &Value) -> Result<Self> {
        let mut library = Self::empty();
        for (role, model) in manifest["models"]
            .as_object()
            .context("actor models missing")?
        {
            library.prepare_model(source, role, model)?;
        }
        Ok(library)
    }

    pub(crate) fn empty() -> Self {
        Self {
            models: BTreeMap::new(),
            exact: Cell::new(0),
            fallback: Cell::new(0),
            root: Cell::new(0),
        }
    }

    pub(crate) fn prepare_model(
        &mut self,
        source: &crate::assets::content::WowSource,
        role: &str,
        model: &Value,
    ) -> Result<()> {
        if model["source_missing"].as_bool() == Some(true) {
            // Explicit geometry proxy for a client-referenced missing file;
            // its attachment fallback is the unit root, not another rig.
            self.models.insert(role.to_owned(), BTreeMap::new());
            return Ok(());
        }
        let path = model["source_m2"]
            .as_str()
            .context("actor source M2 path missing")?;
        let bytes = source.read_actor_source_bytes(path)?;
        let skeleton = parse_m2_skeleton(&bytes)?;
        let points = source_attachments::read(&bytes, &skeleton)?;
        self.models.insert(role.to_owned(), points);
        Ok(())
    }

    pub fn sample(&self, scene: &Scene, root: NodeHandle, role: &str, tag: u16) -> Option<Mat4> {
        let frame = source_attachments::sample(scene, root, self.models.get(role), tag)?;
        let counter = match frame.tag {
            Some(selected) if selected == tag => &self.exact,
            Some(_) => &self.fallback,
            None => &self.root,
        };
        counter.set(counter.get() + 1);
        Some(frame.matrix)
    }

    pub fn stats(&self) -> Value {
        serde_json::json!({"exact":self.exact.get(),"source_fallback":self.fallback.get(),"unit_root":self.root.get()})
    }
}
