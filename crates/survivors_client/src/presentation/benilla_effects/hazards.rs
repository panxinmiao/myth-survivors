//! Source hazard presentation. Damage pulses do not restart a cast or its M2 clock.
use super::*;
use survivors_core::{EnemyHazardSnapshot, HazardShape};

/// Shared visual/audio receipts: one release per caster action, one impact per
/// hazard, including instantaneous cells absent from the post-step snapshot.
#[derive(Default)]
pub(crate) struct Lifecycle {
    seen: BTreeMap<u64, f32>,
    released: BTreeMap<(u64, u32), bool>,
}
impl Lifecycle {
    pub(crate) fn clear(&mut self) {
        self.seen.clear();
        self.released.clear();
    }
    pub(crate) fn begin(&mut self, owner: u64, spell: u32, cast_time: f32) {
        // Zero-time actions already emitted their Cast at BossAction.
        self.released.insert((owner, spell), cast_time <= 0.);
    }
    pub(crate) fn claim(&mut self, id: u64, now: f32, remaining: f32) -> bool {
        let first = !self.seen.contains_key(&id);
        self.seen.insert(id, now + remaining.max(0.) + 2.);
        first
    }
    pub(crate) fn release(&mut self, owner: u64, spell: u32) -> bool {
        let released = self.released.entry((owner, spell)).or_insert(false);
        let first = !*released;
        *released = true;
        first
    }
    pub(crate) fn retain(&mut self, snapshot: &Snapshot) {
        self.seen.retain(|_, until| *until >= snapshot.elapsed);
        self.released.retain(|(owner, _), _| {
            snapshot
                .enemies
                .iter()
                .any(|enemy| enemy.id == *owner && enemy.hp > 0.)
        });
    }
}

pub(crate) fn live(snapshot: &Snapshot, hazard: &EnemyHazardSnapshot) -> bool {
    hazard.active
        && hazard.active_remaining > 0.
        && !matches!(snapshot.phase, Phase::Menu | Phase::Won | Phase::Lost)
        && snapshot
            .enemies
            .iter()
            .any(|e| e.id == hazard.owner && e.hp > 0.)
}
pub(crate) fn holds_cast(shape: HazardShape) -> bool {
    matches!(shape, HazardShape::Line { .. })
}
fn radius(shape: HazardShape) -> Option<f32> {
    match shape {
        HazardShape::Circle { radius } | HazardShape::Cone { radius, .. } => Some(radius),
        HazardShape::Ring { outer, .. } => Some(outer),
        HazardShape::Line { .. } => None,
    }
}
fn ground_frame(
    position: Vec2,
    direction: Vec2,
    shape: HazardShape,
    source: f32,
    ground: &dyn Fn(Vec2) -> f32,
) -> Mat4 {
    let mut frame = placement(position, position + direction, ground);
    if let Some(radius) = radius(shape).filter(|r| *r > 0. && source > 0.) {
        frame *= Mat4::from_scale(Vec3::splat(radius / source));
    }
    frame
}

impl BenillaEffects {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hazard_trigger(
        &mut self,
        snapshot: &Snapshot,
        id: u64,
        owner: u64,
        spell: u32,
        position: Vec2,
        direction: Vec2,
        shape: HazardShape,
        remaining: f32,
        ground: &dyn Fn(Vec2) -> f32,
    ) {
        if !self.hazard_lifecycle.claim(id, snapshot.elapsed, remaining) {
            return;
        }
        let release = self.hazard_lifecycle.release(owner, spell);
        if release {
            for instance in &mut self.instances {
                if instance.stage == Stage::Precast
                    && instance
                        .attached
                        .is_some_and(|(actor, _)| actor == Some(owner))
                {
                    instance.duration = instance.age;
                }
            }
        }
        let frame = placement(position, position + direction, ground);
        // A living line holds its actual Cast art (dragon breath / C'Thun eye).
        // Grid cells share one caster release, but each retains its own Area art.
        if release && !(remaining > 0. && holds_cast(shape)) {
            self.boss_stage(spell, Stage::Cast, frame, 0., Some(Some(owner)));
        }
        self.boss_stage(spell, Stage::Impact, frame, 0., None);
        if remaining <= 0. {
            let source = self
                .boss_spells
                .get(&spell)
                .and_then(|s| s.definition.as_deref())
                .map_or(0., |d| d.source_radius);
            self.boss_stage(
                spell,
                Stage::Area,
                ground_frame(position, direction, shape, source, ground),
                0.,
                None,
            );
        }
    }

    pub(super) fn sync_hazard_effects(
        &mut self,
        snapshot: &Snapshot,
        dt: f32,
        ground: &dyn Fn(Vec2) -> f32,
    ) {
        for hazard in snapshot.enemy_hazards.iter().filter(|h| live(snapshot, h)) {
            let Some(spell) = self.boss_spells.get(&hazard.spell_id) else {
                continue;
            };
            let bindings = spell.bindings.clone();
            let source_radius = spell.definition.as_deref().map_or(0., |d| d.source_radius);
            let channeled = spell.definition.as_deref().is_some_and(|d| d.channeled);
            let shard = spell.shard;
            for stage in [Stage::Cast, Stage::Channel, Stage::Area] {
                if (stage == Stage::Cast && !holds_cast(hazard.shape))
                    || (stage == Stage::Channel && !channeled)
                    || self.instances.iter().any(|i| {
                        i.enemy_hazard == Some(hazard.id)
                            && i.stage == stage
                            && i.decay_age.is_none()
                    })
                {
                    continue;
                }
                for binding in bindings.iter().filter(|b| b.stage == stage) {
                    let is_ground = stage == Stage::Area;
                    let frame = if is_ground {
                        ground_frame(
                            hazard.position,
                            hazard.direction,
                            hazard.shape,
                            source_radius,
                            ground,
                        )
                    } else {
                        placement(hazard.position, hazard.position + hazard.direction, ground)
                    };
                    let attached = (!is_ground && binding.attachment != u16::MAX)
                        .then_some((Some(hazard.owner), binding.attachment));
                    // Cast/channel models belong to the actual caster. Area
                    // art is the independent DynamicObject, not its caster's body.
                    let host = menilla_world::effects::host::EffectHost::new(
                        (!is_ground).then_some(Some(hazard.owner)),
                        binding.effect_id,
                        binding.attachment,
                    );
                    self.replace_slot(host);
                    let start = self.instances.len();
                    self.spawn(
                        binding.model,
                        stage,
                        frame,
                        hazard.active_remaining,
                        attached,
                        None,
                        None,
                    );
                    if let Some(instance) = self.instances.get_mut(start) {
                        instance.host = host;
                        instance.enemy_hazard = Some(hazard.id);
                    }
                }
            }
            // The source Area char-proc owns Blizzard/Rain shards, independently
            // of the cast/impact models. The visual RNG never touches core RNG.
            if let Some((model, rate)) = shard {
                let owner = (true, hazard.id);
                self.dynamic_objects.begin(
                    owner,
                    hazard.id.rotate_left(1) | 1,
                    model,
                    radius(hazard.shape).unwrap_or(0.),
                    rate,
                    self.spell_effect_level,
                );
                for birth in self
                    .dynamic_objects
                    .step(&owner, at(hazard.position, ground), dt)
                {
                    self.spawn(
                        birth.model,
                        Stage::Shard,
                        Mat4::from_translation(birth.position),
                        0.,
                        None,
                        None,
                        None,
                    );
                }
            }
        }
    }
}

/// Run after bone attachments: the source bone supplies translation, but the
/// authoritative rotating beam direction must not be overwritten by actor yaw.
pub(super) fn update_instance(
    instance: &mut Instance,
    snapshot: &Snapshot,
    ground: &dyn Fn(Vec2) -> f32,
) {
    let Some(id) = instance.enemy_hazard else {
        return;
    };
    let Some(hazard) = snapshot
        .enemy_hazards
        .iter()
        .find(|h| h.id == id && live(snapshot, h))
    else {
        instance.duration = instance.age;
        return;
    };
    instance.duration = instance.age + hazard.active_remaining;
    if instance.stage == Stage::Area {
        instance.transform = placement(hazard.position, hazard.position + hazard.direction, ground)
            * Mat4::from_scale(Vec3::splat(instance.attachment_scale));
    } else if holds_cast(hazard.shape) {
        let origin = if instance.attached.is_some() {
            instance.transform.w_axis.truncate()
        } else {
            at(hazard.position, ground)
        };
        let mut frame = placement(hazard.position, hazard.position + hazard.direction, ground);
        frame.w_axis = origin.extend(1.);
        instance.transform = frame * Mat4::from_scale(Vec3::splat(instance.attachment_scale));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot() -> Snapshot {
        let mut s = survivors_core::Simulation::new(44).snapshot();
        s.phase = Phase::Playing;
        s.waiting_for_movement = false;
        s.enemies.push(survivors_core::EnemySnapshot {
            id: 81,
            level: 1,
            position: Vec2::new(2., 3.),
            hp: 100.,
            max_hp: 100.,
            radius: 1.,
            boss: false,
            boss_id: None,
            archetype_id: 1010,
            elite: true,
            casting: None,
            attack_range: 2.,
            attack_cooldown_remaining: 0.,
            speed: 0.,
            root_remaining: 0.,
            slow_remaining: 0.,
            polymorph_remaining: 0.,
        });
        s.enemy_hazards.push(EnemyHazardSnapshot {
            id: 91,
            owner: 81,
            boss_id: None,
            spell_id: 16396,
            position: Vec2::new(2., 3.),
            direction: Vec2::new(1., 0.),
            shape: HazardShape::Line {
                length: 26.,
                width: 5.,
            },
            remaining: 0.,
            active_remaining: 5.,
            cast_time: 1.8,
            active: true,
            damage: 10.,
            safe: false,
        });
        s
    }
    fn trigger(s: &Snapshot) -> Event {
        let h = &s.enemy_hazards[0];
        Event::EnemyHazardTriggered {
            id: h.id,
            owner: h.owner,
            spell_id: h.spell_id,
            position: h.position,
            direction: h.direction,
            shape: h.shape,
            active_remaining: h.active_remaining,
        }
    }
    #[test]
    fn damage_ticks_and_grid_cells_share_only_the_caster_release() {
        let mut state = Lifecycle::default();
        state.begin(1, 2120, 2.);
        assert!(state.claim(11, 2., 5.));
        assert!(state.release(1, 2120));
        assert!(!state.claim(11, 2.25, 4.75));
        assert!(state.claim(12, 2.55, 0.));
        assert!(!state.release(1, 2120));
        state.begin(1, 2120, 2.);
        assert!(state.release(1, 2120));
        state.clear();
        assert!(state.claim(11, 0., 1.));
    }

    #[test]
    fn held_beam_rotates_after_attachment_and_expires_with_owner_without_rearming() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(Model {
            path: "fixture".into(),
            bounds: None,
            owner_reach: 0.,
            idle_seq: None,
            meshes: vec![],
            skeleton: Skeleton { bones: vec![] },
            globals: vec![],
            animations: vec![],
            emitters: vec![],
            ribbons: vec![],
        });
        fx.boss_spells.insert(
            16396,
            Spell {
                bindings: [Stage::Cast, Stage::Channel, Stage::Area, Stage::State]
                    .map(|stage| Binding {
                        effect_id: 0,
                        stage,
                        model: 0,
                        attachment: 15,
                    })
                    .to_vec(),
                definition: Some(Arc::new(SpellVisualDefinition {
                    channeled: true,
                    ..Default::default()
                })),
                ..Default::default()
            },
        );
        let mut s = snapshot();
        let ground = |_: Vec2| 0.;
        let bone =
            |_: Option<u64>, _: Endpoint| Some(Mat4::from_translation(Vec3::new(2., 7., 3.)));
        fx.sync(&s, &[trigger(&s)], 0.02, &ground, &bone, None);
        assert_eq!(
            fx.instances
                .iter()
                .filter(|i| i.enemy_hazard == Some(91))
                .count(),
            3
        );
        assert!(
            fx.instances.iter().all(|i| i.stage != Stage::State),
            "no invented immolate aura"
        );
        let count = fx.spawned_instances;
        let frame = fx
            .instances
            .iter()
            .find(|i| i.stage == Stage::Cast)
            .unwrap()
            .transform;
        assert_eq!(frame.w_axis.truncate(), Vec3::new(2., 7., 3.));
        s.elapsed += 0.25;
        s.enemy_hazards[0].direction = Vec2::new(0., 1.);
        s.enemy_hazards[0].active_remaining = 4.75;
        fx.sync(&s, &[trigger(&s)], 0.02, &ground, &bone, None);
        assert_eq!(
            fx.spawned_instances, count,
            "damage tick must not restart source art"
        );
        let beam = fx
            .instances
            .iter()
            .find(|i| i.stage == Stage::Cast)
            .unwrap();
        assert!(!beam.transform.abs_diff_eq(frame, 1e-6));
        assert_eq!(beam.transform.w_axis.truncate(), frame.w_axis.truncate());
        let age = beam.age;
        s.phase = Phase::Paused;
        fx.sync(&s, &[], 1., &ground, &bone, None);
        assert_eq!(
            fx.instances
                .iter()
                .find(|i| i.stage == Stage::Cast)
                .unwrap()
                .age,
            age
        );
        s.phase = Phase::Playing;
        s.enemies.clear();
        fx.sync(&s, &[], 0.02, &ground, &bone, None);
        assert!(fx.instances.iter().all(|i| i.enemy_hazard.is_none()));
    }

    #[test]
    fn instantaneous_grid_area_survives_missing_snapshot_and_uses_source_radius() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(Model {
            path: "fixture ground".into(),
            bounds: None,
            owner_reach: 0.,
            idle_seq: None,
            meshes: vec![],
            skeleton: Skeleton { bones: vec![] },
            globals: vec![],
            animations: vec![],
            emitters: vec![],
            ribbons: vec![],
        });
        fx.boss_spells.insert(
            2120,
            Spell {
                definition: Some(Arc::new(SpellVisualDefinition {
                    source_radius: 5.,
                    ..Default::default()
                })),
                bindings: vec![Binding {
                    effect_id: 0,
                    stage: Stage::Area,
                    model: 0,
                    attachment: u16::MAX,
                }],
                ..Default::default()
            },
        );
        let mut s = snapshot();
        s.enemy_hazards.clear();
        fx.sync(
            &s,
            &[Event::EnemyHazardTriggered {
                id: 92,
                owner: 81,
                spell_id: 2120,
                position: Vec2::new(11., 13.),
                direction: Vec2::new(0., 1.),
                shape: HazardShape::Circle { radius: 3.5 },
                active_remaining: 0.,
            }],
            0.02,
            &|_| 4.,
            &|_, _| None,
            None,
        );
        let area = fx
            .instances
            .iter()
            .find(|i| i.stage == Stage::Area)
            .unwrap();
        assert_eq!(area.enemy_hazard, None);
        assert_eq!(area.transform.w_axis.truncate(), Vec3::new(11., 4., 13.));
        assert!((area.transform.x_axis.truncate().length() - 0.7).abs() < 1e-6);
        assert!(area.decay_age.is_none());
    }

    #[test]
    #[ignore = "reads original MPQ models and textures for rotating beams and grid cells"]
    fn installed_beam_and_grid_use_actual_source_models_and_no_state_aura() {
        let mut fx = BenillaEffects::load(Path::new(r"Data")).unwrap();
        let ground = |_: Vec2| 0.;
        let bone =
            |_: Option<u64>, _: Endpoint| Some(Mat4::from_translation(Vec3::new(2., 2., 3.)));
        for (spell, path) in [
            (16396, "dragonflamebreath180.m2"),
            (26029, "cthuneeyeattack.m2"),
        ] {
            fx.clear_run();
            let mut s = snapshot();
            s.enemy_hazards[0].spell_id = spell;
            fx.sync(&s, &[trigger(&s)], 0.02, &ground, &bone, None);
            assert!(fx.instances.iter().any(|i| i.enemy_hazard == Some(91)
                && fx.models[i.model].path.to_lowercase().ends_with(path)));
            // Dormant guardian lairs are real world-object State effects in
            // the base snapshot; they are unrelated to this boss's cast.
            assert!(fx
                .instances
                .iter()
                .all(|i| i.stage != Stage::State || i.world_object.is_some()));
            let count = fx.spawned_instances;
            s.enemy_hazards[0].direction = Vec2::new(0., -1.);
            fx.sync(&s, &[trigger(&s)], 0.02, &ground, &bone, None);
            assert_eq!(fx.spawned_instances, count);
        }
        assert!(fx.boss_spells[&2120].bindings.iter().any(|b| {
            b.stage == Stage::Area
                && fx.models[b.model]
                    .path
                    .to_lowercase()
                    .ends_with("flamestrike_impact_base.m2")
        }));
    }
}
