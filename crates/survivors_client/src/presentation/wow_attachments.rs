//! Read the source attachment lookup and address the same baked M2 bones Myth poses.
use anyhow::{Context, Result};
use benilla_formats::parse_m2_skeleton;
use myth::prelude::*;
use serde_json::Value;
use std::{cell::Cell, collections::BTreeMap, io::Cursor};

pub struct AttachmentLibrary {
    models: BTreeMap<String, BTreeMap<u16, (usize, Vec3)>>,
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
        let m2 = benilla_m2::parse_m2(&mut Cursor::new(bytes.as_slice()))?;
        let skeleton = parse_m2_skeleton(&bytes)?;
        let mut points = BTreeMap::new();
        for id in 0..m2.model().attach_lookup.len() {
            if let Some(point) = m2.model().attachment(id as u16) {
                if let Some(bone) = skeleton.bones.get(point.bone as usize) {
                    let offset = Vec3::from_array(point.position) - Vec3::from_array(bone.pivot);
                    points.insert(
                        id as u16,
                        (
                            point.bone as usize,
                            Vec3::new(-offset.y, offset.z, -offset.x),
                        ),
                    );
                }
            }
        }
        self.models.insert(role.to_owned(), points);
        Ok(())
    }

    pub fn sample(&self, scene: &Scene, root: NodeHandle, role: &str, tag: u16) -> Option<Mat4> {
        // benilla spell_fx::attach_spell_fx: requested tag -> 0x0f -> 0x13 -> unit root.
        if let (Some(points), Some(mixer)) =
            (self.models.get(role), scene.animation_mixers.get(root))
        {
            for candidate in [tag, 0x0f, 0x13] {
                if let Some(&(index, offset)) = points.get(&candidate) {
                    let name = format!("m2_bone_{index}");
                    if let Some(bone) = mixer
                        .rig()
                        .bones
                        .iter()
                        .copied()
                        .find(|h| scene.name(*h) == Some(name.as_str()))
                    {
                        let counter = if candidate == tag {
                            &self.exact
                        } else {
                            &self.fallback
                        };
                        counter.set(counter.get() + 1);
                        return Some(
                            Mat4::from(*scene.node(bone)?.world_matrix())
                                * Mat4::from_translation(offset),
                        );
                    }
                }
            }
        }
        self.root.set(self.root.get() + 1);
        Some(Mat4::from(*scene.node(root)?.world_matrix()))
    }

    pub fn stats(&self) -> Value {
        serde_json::json!({"exact":self.exact.get(),"source_fallback":self.fallback.get(),"unit_root":self.root.get()})
    }
}
