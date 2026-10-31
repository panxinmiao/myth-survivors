//! Game identities and interaction facts for Menilla's resident source picker.
//! Ray construction, posed geometry, halo ranking and world occlusion are shared.
use super::*;
use menilla_world::runtime::source_picking::{
    self as source, Candidate, PickKey, PickKind, StaticModel,
};
use survivors_core::LootKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldHover {
    Enemy(u64),
    Loot(u64),
}

impl WowWorld {
    fn pick_ray(
        &self,
        engine: &Engine,
        pixel: [f32; 2],
        size: (u32, u32),
    ) -> Option<source::PickRay> {
        let (eye, _, vp) = self.view_frame(engine);
        source::screen_ray(eye, vp, pixel, size)
    }

    fn pick_statics(&self) -> impl Iterator<Item = StaticModel<'_>> {
        self.statics.iter().filter_map(|prop| {
            // Source pick traces map-doodad opaque render batches, never M2
            // collision hulls. Terrain/WMO walk faces already live in the BVH.
            let extension = prop.source.rsplit('.').next().unwrap_or("");
            if !extension.eq_ignore_ascii_case("m2") && !extension.eq_ignore_ascii_case("mdx") {
                return None;
            }
            Some(StaticModel {
                root: prop.node?,
                model: self.package.models.get(&prop.asset_key)?,
            })
        })
    }

    pub(super) fn pick_enemy_hit(
        &self,
        engine: &Engine,
        pixel: [f32; 2],
        size: (u32, u32),
    ) -> Option<(u64, f32)> {
        let ray = self.pick_ray(engine, pixel, size)?;
        let scene = engine.scene_manager.active_scene()?;
        let candidates = self.enemies.iter().map(|(&id, actor)| Candidate {
            key: PickKey::Unit(id),
            kind: PickKind::Unit { alive: true },
            root: actor.root,
            model: &self
                .enemy_assets
                .get(&actor.role)
                .unwrap_or(&self.monster_asset)
                .decoded,
        });
        let (key, distance) = self.pick_state.pick(
            scene,
            ray,
            &self.camera_collision,
            candidates,
            self.pick_statics(),
        )?;
        match key {
            PickKey::Unit(id) => Some((id, distance)),
            PickKey::Object(_) => None,
        }
    }

    pub(crate) fn hover_object(
        &self,
        engine: &Engine,
        snapshot: &Snapshot,
        pixel: [f32; 2],
        size: (u32, u32),
    ) -> Option<WorldHover> {
        let ray = self.pick_ray(engine, pixel, size)?;
        let scene = engine.scene_manager.active_scene()?;
        let live: BTreeSet<_> = snapshot
            .enemies
            .iter()
            .filter(|enemy| enemy.hp > 0.)
            .map(|enemy| enemy.id)
            .collect();
        let enemies = self.enemies.iter().filter_map(|(&id, actor)| {
            if !live.contains(&id) {
                return None;
            }
            Some(Candidate {
                key: PickKey::Unit(id),
                kind: PickKind::Unit { alive: true },
                root: actor.root,
                model: &self
                    .enemy_assets
                    .get(&actor.role)
                    .unwrap_or(&self.monster_asset)
                    .decoded,
            })
        });
        let objects = snapshot.loot.pickups.iter().filter_map(|loot| {
            if loot.kind == LootKind::Gold {
                return None;
            }
            let (root, model) = self.markers.loot_pick_model(loot.id)?;
            Some(Candidate {
                key: PickKey::Object(loot.id),
                kind: PickKind::Object { interactive: true },
                root,
                model,
            })
        });
        self.pick_state
            .pick(
                scene,
                ray,
                &self.camera_collision,
                enemies.chain(objects),
                self.pick_statics(),
            )
            .map(|(key, _)| match key {
                PickKey::Unit(id) => WorldHover::Enemy(id),
                PickKey::Object(id) => WorldHover::Loot(id),
            })
    }
}
