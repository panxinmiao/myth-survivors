//! Source marker queues are read after the engine sampled the actual palette.
//! This binding owns no animation timer and never drains cast/missile/FSD lanes.
use super::*;
use menilla_world::{runtime::source_equipment, sound::SourceSoundEvent};

pub(super) fn owner_visible(scene: &Scene, root: NodeHandle) -> bool {
    let mut current = Some(root);
    for _ in 0..256 {
        let Some(node) = current else {
            return true;
        };
        let Some(view) = scene.node(node) else {
            return false;
        };
        if !view.visible {
            return false;
        }
        current = view.parent();
    }
    false
}

fn event_point(
    scene: &Scene,
    root: NodeHandle,
    event: &menilla_world::runtime::actor_pose::CastAnimationEvent,
) -> Option<[f32; 3]> {
    menilla_assets::source_attachments::event_point(
        scene,
        root,
        event.bone,
        event.offset,
        event.source_point,
    )
    .map(|point| point.to_array())
}

impl WowWorld {
    pub(crate) fn source_audio_environment(
        &mut self,
        engine: &Engine,
    ) -> Option<menilla_assets::source_wmo_portal::AudioEnvironmentFrame> {
        let root = self.hero_form.as_ref().or(self.hero.as_ref())?.root;
        let scene = engine.scene_manager.active_scene()?;
        self.source_renderer
            .audio_environment(scene, &self.source_scene, root)
    }

    /// Every body submits only its actual crossed $FSD keys and its own source
    /// room/liquid verdict. Hidden/replaced bodies drain without replaying later.
    pub(crate) fn drain_source_footfalls(
        &mut self,
        engine: &Engine,
    ) -> Vec<menilla_world::runtime::source_footfall::FootfallFrame> {
        use menilla_world::runtime::source_footfall::{FootfallFrame, FootfallKind};
        let selected = self
            .hero_form
            .as_ref()
            .or(self.hero.as_ref())
            .map(|a| a.root);
        let human = self.hero.as_ref().map(|a| a.root);
        let sampled = self
            .sound_bodies()
            .into_iter()
            .map(|(root, pose, _)| {
                (
                    root,
                    pose.map_or_else(Vec::new, |p| p.drain_footstep_events()),
                )
            })
            .collect::<Vec<_>>();
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Vec::new();
        };
        let mut frames = Vec::new();
        for (root, events) in sampled {
            if events.is_empty()
                || !owner_visible(scene, root)
                || (Some(root) == human && Some(root) != selected)
            {
                continue;
            }
            let actor = self
                .hero
                .iter()
                .chain(self.enemies.values())
                .chain(self.summons.values())
                .chain(self.talent_pet.iter())
                .chain(self.hero_form.iter())
                .chain(self.corpses.values().map(|c| &c.actor))
                .find(|a| a.root == root);
            let Some(actor) = actor else { continue };
            let model = if Some(root) == human {
                &self.mage_asset
            } else {
                self.enemy_assets
                    .get(&actor.role)
                    .unwrap_or(&self.monster_asset)
            };
            let display_id = model.decoded.metadata["display_id"].as_u64().unwrap_or(0) as u32;
            let kind = if Some(root) == selected {
                FootfallKind::Player
            } else {
                FootfallKind::Creature
            };
            let native_display_id = if kind == FootfallKind::Player {
                self.mage_asset.decoded.metadata["display_id"]
                    .as_u64()
                    .unwrap_or(0) as u32
            } else {
                display_id
            };
            let scale = actor.scale;
            let origin = scene
                .world_transform(root)
                .map(|world| world.transform_point3(Vec3::ZERO).to_array());
            let Some(origin) = origin else { continue };
            let Some(environment) =
                self.source_renderer
                    .audio_environment(scene, &self.source_scene, root)
            else {
                continue;
            };
            frames.extend(events.into_iter().filter_map(|event| {
                Some(FootfallFrame {
                    kind,
                    display_id,
                    native_display_id,
                    scale,
                    origin,
                    point: event_point(scene, root, &event)?,
                    environment,
                    foley_material: (kind == FootfallKind::Player)
                        .then(|| {
                            self.mage_asset.decoded.metadata["appearance"]["chest_material"]
                                .as_u64()
                                .and_then(|material| u32::try_from(material).ok())
                        })
                        .flatten(),
                    hover: false,
                    stealth: false,
                    ghost: false,
                })
            }));
        }
        frames
    }
    pub(crate) fn source_sound_kit_ids(&self) -> Vec<u32> {
        self.package
            .models
            .values()
            .map(Arc::as_ref)
            .chain(std::iter::once(self.mage_asset.decoded.as_ref()))
            .chain(
                self.enemy_assets
                    .values()
                    .map(|model| model.decoded.as_ref()),
            )
            .flat_map(source_equipment::model_sound_kit_ids)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn sound_bodies(&self) -> Vec<(NodeHandle, Option<&ActorPoseHandle>, bool)> {
        let equipped = |model: &menilla_assets::DecodedModel| {
            model.metadata["appearance"]["attachments"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
        };
        let mut bodies = Vec::new();
        if let Some(hero) = &self.hero {
            bodies.push((
                hero.root,
                self.hero_pose.as_ref(),
                equipped(&self.mage_asset.decoded),
            ));
        }
        for actor in self
            .enemies
            .values()
            .chain(self.summons.values())
            .chain(self.talent_pet.iter())
            .chain(self.hero_form.iter())
            .chain(self.corpses.values().map(|corpse| &corpse.actor))
        {
            let model = self
                .enemy_assets
                .get(&actor.role)
                .unwrap_or(&self.monster_asset);
            bodies.push((
                actor.root,
                actor.source_animation.as_ref().map(|(pose, _)| pose),
                equipped(&model.decoded),
            ));
        }
        bodies
    }

    /// Consume once after AfterAnimation. All source owners have independent
    /// queues; hidden/replaced bodies still drain silently, so they cannot replay.
    pub(crate) fn drain_source_sound_events(&mut self, engine: &Engine) -> Vec<SourceSoundEvent> {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let mut item_events = Vec::new();
        for (root, pose, equipped) in self.sound_bodies() {
            let visible = owner_visible(scene, root);
            for event in pose.map_or_else(Vec::new, |pose| pose.drain_sound_events()) {
                if visible {
                    if let Some(position) = event_point(scene, root, &event) {
                        events.push(SourceSoundEvent {
                            owner: format!("{root:?}:body"),
                            ident: event.ident,
                            kit: event.data,
                            position,
                        });
                    }
                }
            }
            if equipped {
                let sounds = source_equipment::drain_sounds(scene, root);
                if visible {
                    item_events.extend(sounds.into_iter().map(|event| (root, event)));
                }
            }
        }
        // Only source-bearing props need this actual attachment/palette readback;
        // ordinary NPCs never scan equipment registries or rebuild item frames.
        if !item_events.is_empty() {
            let frames = self.source_renderer.native_emitter_frames(scene);
            let basis = menilla_world::runtime::pose::math::basis();
            for (root, event) in item_events {
                let owner = format!("{root:?}:item:{}", event.index);
                let Some(frame) = frames.iter().find(|frame| frame.key == owner) else {
                    continue;
                };
                let matrix = frame
                    .bones
                    .get(event.bone as usize)
                    .and_then(|bone| *bone)
                    .unwrap_or(frame.model * basis);
                events.push(SourceSoundEvent {
                    owner,
                    ident: event.ident,
                    kit: event.kit,
                    position: matrix
                        .transform_point3(Vec3::from_array(event.point))
                        .to_array(),
                });
            }
        }
        events.extend(self.live_doodads.drain_sound_events(scene));
        events
    }

    /// Owner lifetime only. A DSL keeps its precise event-bone point; the shared
    /// source pool updates that record on the next marker, not to the root origin.
    pub(crate) fn source_sound_owners(&self, engine: &Engine) -> Vec<String> {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Vec::new();
        };
        let mut owners = Vec::new();
        for (root, _, equipped) in self.sound_bodies() {
            if scene.node(root).is_none() {
                continue;
            }
            owners.push(format!("{root:?}:body"));
            if equipped {
                owners.extend(
                    source_equipment::sound_owner_indices(scene, root)
                        .into_iter()
                        .map(|index| format!("{root:?}:item:{index}")),
                );
            }
        }
        owners.extend(self.live_doodads.sound_owners(scene));
        owners
    }
}
