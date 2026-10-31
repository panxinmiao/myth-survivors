//! M2-timed melee audio, adapted from pinned benilla sound/combat.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//! Source item fields are recovered by extract_warrior_weapon_audio.py. Audio
//! neither predicts hits nor schedules a second attack clock.
use super::CreatureSounds;
use anyhow::Result;
use benilla_formats as bf;
use menilla_world::sound::combat::{
    self, CombatAnimationEvent, CombatCatalog, WeaponFacts, WeaponRoute,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use survivors_core::{ClassId, EnemyAttackKind, Event, Phase, Snapshot};

// Weapon fields come from the exact-SHA all-class equipment generator.
const MISS_1H: u32 = 7080;
const MISS_2H: u32 = 7081;
#[derive(Clone)]
struct RouteSet {
    swing: [[u32; 2]; 6],
    impact: [[[u32; 10]; 2]; 6],
    miss: [u32; 6],
}
struct Routes {
    classes: BTreeMap<u8, RouteSet>,
    catalog: Option<CombatCatalog>,
}
impl Routes {
    fn load(chain: &mut bf::Chain) -> Result<Self> {
        let catalog = CombatCatalog::load(chain)?;
        let mut classes = BTreeMap::new();
        for raw in ClassId::ALL.into_iter().map(ClassId::raw).chain([0]) {
            let mut out = RouteSet {
                swing: [[0; 2]; 6],
                impact: [[[0; 10]; 2]; 6],
                miss: [MISS_1H; 6],
            };
            for q in 0..6 {
                let weapon = crate::assets::content::class_weapon(raw, 0, q as u8);
                let route = catalog.weapon(weapon.map(|w| WeaponFacts {
                    class: w.item_class,
                    subclass: w.subclass,
                    material: w.material,
                    disarmed: false,
                }));
                out.miss[q] = route.miss;
                out.swing[q] = route.swing;
                out.impact[q] = route.impact;
            }
            classes.insert(raw, out);
        }
        Ok(Self {
            classes,
            catalog: Some(catalog),
        })
    }
    fn for_snapshot(&self, snapshot: &Snapshot) -> &RouteSet {
        let raw =
            if crate::presentation::class_presentation::form_display(snapshot.hero.form_spell_id)
                .is_some()
            {
                0
            } else {
                snapshot.class_id.raw()
            };
        self.classes
            .get(&raw)
            .expect("source class weapon audio route")
    }
}

pub(super) use combat::Cue;
struct Attack {
    instance: Option<u64>,
    swing: u32,
    contacts: Vec<(u64, WeaponRoute, CreatureSounds, bool, [f32; 3])>,
    swung: bool,
    contacted: bool,
}
pub(super) struct Melee {
    routes: Routes,
    run: Option<u64>,
    attacks: BTreeMap<u64, Attack>,
    swung: u64,
    contacts: u64,
    npc: BTreeMap<u64, NpcAttack>,
    start_cues: Vec<Cue>,
    player_voice: CreatureSounds,
    player_chest_material: Option<u32>,
    npc_markers: u64,
    npc_cues: u64,
    impacts: Vec<combat::VictimImpact>,
}
struct NpcAttack {
    route: WeaponRoute,
    voice: CreatureSounds,
    slot: usize,
    damage: f32,
    instance: Option<u64>,
    swung: bool,
    contacted: bool,
    /// Confirmed Core direct-contact result; legacy EnemyAttack is not enough.
    wound: bool,
}
impl Melee {
    pub fn new(chain: &mut bf::Chain) -> Result<Self> {
        Ok(Self::with_routes(Routes::load(chain)?))
    }
    fn with_routes(routes: Routes) -> Self {
        Self {
            routes,
            run: None,
            attacks: BTreeMap::new(),
            swung: 0,
            contacts: 0,
            npc: BTreeMap::new(),
            start_cues: Vec::new(),
            player_voice: Default::default(),
            player_chest_material: None,
            npc_markers: 0,
            npc_cues: 0,
            impacts: Vec::new(),
        }
    }
    pub fn reset(&mut self) {
        self.run = None;
        self.attacks.clear();
        self.npc.clear();
        self.start_cues.clear();
        self.impacts.clear();
    }
    pub fn set_player_chest_material(&mut self, material: Option<u32>) {
        self.player_chest_material = material;
    }
    pub fn kit_ids(&self) -> Vec<u32> {
        let mut kits = vec![MISS_1H, MISS_2H];
        for routes in self.routes.classes.values() {
            kits.extend(routes.swing.iter().flatten().copied());
            kits.extend(routes.impact.iter().flatten().flat_map(|row| {
                [
                    bf::impact_slot::FLESH,
                    bf::impact_slot::STONE,
                    bf::impact_slot::WOOD,
                    bf::impact_slot::ETHEREAL,
                ]
                .map(|slot| row[slot])
            }));
        }
        kits.sort_unstable();
        kits.dedup();
        kits.retain(|v| *v != 0);
        kits
    }
    pub fn ingest(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        creatures: &HashMap<u32, CreatureSounds>,
        rng: &mut u32,
    ) {
        if self.run != Some(snapshot.run_id) {
            self.reset();
            self.run = Some(snapshot.run_id);
        }
        if snapshot.phase == Phase::Menu {
            self.attacks.clear();
            self.npc.clear();
            self.start_cues.clear();
            return;
        }
        let quality = snapshot.gear.equipped[8]
            .filter(|item| item.class_id() == snapshot.class_id)
            .map_or(0, |item| item.quality().min(5) as usize);
        let routes = self.routes.for_snapshot(snapshot).clone();
        for event in events {
            let Event::EnemyAttack {
                id,
                position,
                damage,
            } = event
            else {
                continue;
            };
            let Some(enemy) = snapshot.enemies.iter().find(|e| e.id == *id) else {
                continue;
            };
            let voice = creatures
                .get(&enemy.archetype_id)
                .copied()
                .unwrap_or_default();
            let Some(catalog) = self.routes.catalog.as_ref() else {
                continue;
            };
            let route = catalog.weapon(None);
            let at = [position.x, snapshot.hero.ground_y + 1., position.z];
            if *damage > 0. {
                if let Some(cue) = combat::exertion(voice, false, false, at, rng) {
                    self.start_cues.push(cue);
                }
            }
            // Core supplies damage, not parry/block/immune/critical result flags.
            self.npc.insert(
                *id,
                NpcAttack {
                    route,
                    voice,
                    slot: catalog.player_impact_slot(self.player_chest_material),
                    damage: *damage,
                    instance: None,
                    swung: false,
                    contacted: false,
                    wound: false,
                },
            );
        }
        self.npc_results(events);
        self.npc
            .retain(|id, _| snapshot.enemies.iter().any(|e| e.id == *id));
        for event in events {
            let Event::MeleeAttackResolved {
                attack_id, hits, ..
            } = event
            else {
                continue;
            };
            if !self.attacks.contains_key(attack_id) {
                if let Some(hit) = hits.first() {
                    if let Some(cue) = combat::exertion(
                        self.player_voice,
                        true,
                        hit.critical,
                        [
                            snapshot.hero.position.x,
                            snapshot.hero.ground_y + 1.,
                            snapshot.hero.position.z,
                        ],
                        rng,
                    ) {
                        self.start_cues.push(cue);
                    }
                }
            }
            // Repeated host delivery must not rearm an already played attack.
            self.attacks.entry(*attack_id).or_insert_with(|| {
                let swing = hits.first().map_or(routes.miss[quality], |hit| {
                    routes.swing[quality][usize::from(hit.critical)]
                });
                let contacts = hits
                    .iter()
                    .map(|hit| {
                        // Same source fallback as benilla: absent CSD takes flesh.
                        (
                            hit.target,
                            WeaponRoute {
                                swing: routes.swing[quality],
                                impact: routes.impact[quality],
                                miss: routes.miss[quality],
                            },
                            creatures
                                .get(&hit.creature_source_id)
                                .copied()
                                .unwrap_or_default(),
                            hit.critical,
                            [hit.position.x, snapshot.hero.ground_y + 1., hit.position.z],
                        )
                    })
                    .collect();
                Attack {
                    instance: None,
                    swing,
                    contacts,
                    swung: false,
                    contacted: false,
                }
            });
        }
        // Unpresented concurrent casts stay silent and cannot accumulate forever.
        // This is a bounded association cache, not an audio timing mechanism.
        while self.attacks.len() > 128 {
            self.attacks.pop_first();
        }
    }
    fn npc_results(&mut self, events: &[Event]) {
        // The original EnemyAttack continues to create the one audio context.
        // Its same-action resolved receipt supplies contact eligibility only,
        // never a second voice/exertion/swing or a substitute hit clock.
        for event in events {
            if let Event::EnemyAttackResolved {
                id, kind, outcome, ..
            } = event
            {
                if let Some(attack) = self.npc.get_mut(id) {
                    attack.wound = *kind == EnemyAttackKind::Melee
                        && !outcome.immune
                        && outcome.damage.is_finite()
                        && outcome.damage > 0.;
                }
            }
        }
    }
    pub fn event(
        &mut self,
        snapshot: &Snapshot,
        attack_id: u64,
        instance: u64,
        ident: [u8; 4],
        position: [f32; 3],
        rng: &mut u32,
    ) -> Vec<Cue> {
        if self.run != Some(snapshot.run_id)
            || snapshot.phase != Phase::Playing
            || snapshot.waiting_for_movement
        {
            return Vec::new();
        }
        let Some(attack) = self.attacks.get_mut(&attack_id) else {
            return Vec::new();
        };
        if attack.instance.is_some_and(|old| old != instance) {
            return Vec::new();
        }
        attack.instance = Some(instance);
        if ident == *b"$CSS" && !attack.swung {
            attack.swung = true;
            self.swung += 1;
            return vec![Cue::new(
                attack.swing,
                position,
                if attack.contacts.is_empty() { 0 } else { 6 },
            )];
        }
        if matches!(&ident, b"$AH0" | b"$AH1" | b"$AH2" | b"$AH3" | b"$CAH") && !attack.contacted {
            attack.contacted = true;
            self.contacts += attack.contacts.len() as u64;
            let mut cues = Vec::new();
            for (target, route, victim, critical, at) in std::mem::take(&mut attack.contacts) {
                self.impacts.push(combat::VictimImpact {
                    victim: target,
                    critical: Some(critical),
                    kind: combat::ImpactKind::Melee,
                    source_hand: None,
                    source_position: position,
                });
                if let Some(cue) = combat::impact(
                    route,
                    self.player_voice,
                    ident,
                    combat::creature_impact_slot(victim.impact_type),
                    critical,
                    position,
                ) {
                    cues.push(cue);
                }
                if let Some(cue) = combat::injury(victim, false, false, critical, false, at, rng) {
                    cues.push(cue);
                }
            }
            return cues;
        }
        Vec::new()
    }
    pub fn npc_injury(
        &self,
        snapshot: &Snapshot,
        events: &[Event],
        creatures: &HashMap<u32, CreatureSounds>,
        target: u64,
        position: [f32; 3],
        damage: f32,
        critical: bool,
        rng: &mut u32,
    ) -> Option<Cue> {
        if damage <= 0. {
            return None;
        }
        let source = snapshot
            .enemies
            .iter()
            .find(|e| e.id == target)
            .map(|e| e.archetype_id)
            .or_else(|| {
                events.iter().find_map(|e| match e {
                    Event::EnemyDied {
                        id, archetype_id, ..
                    } if *id == target => Some(*archetype_id),
                    _ => None,
                })
            })?;
        combat::injury(
            creatures.get(&source).copied().unwrap_or_default(),
            false,
            false,
            critical,
            false,
            position,
            rng,
        )
    }
    pub fn take_impacts(&mut self) -> Vec<combat::VictimImpact> {
        std::mem::take(&mut self.impacts)
    }
    pub fn hero_injury(&self, snapshot: &Snapshot, damage: f32, rng: &mut u32) -> Option<Cue> {
        if damage <= 0. {
            return None;
        }
        combat::injury(
            self.player_voice,
            true,
            true,
            false,
            false,
            [
                snapshot.hero.position.x,
                snapshot.hero.ground_y + 1.,
                snapshot.hero.position.z,
            ],
            rng,
        )
    }
    pub fn set_player_voice(&mut self, voice: CreatureSounds) {
        self.player_voice = voice;
    }
    pub fn take_start_cues(&mut self) -> Vec<Cue> {
        std::mem::take(&mut self.start_cues)
    }
    pub fn npc_event(&mut self, snapshot: &Snapshot, event: CombatAnimationEvent) -> Vec<Cue> {
        if self.run != Some(snapshot.run_id)
            || snapshot.phase != Phase::Playing
            || snapshot.waiting_for_movement
        {
            return vec![];
        }
        self.npc_markers += 1;
        let Some(attack) = self.npc.get_mut(&event.attacker) else {
            return vec![];
        };
        if attack.instance.is_some_and(|old| old != event.instance) {
            return vec![];
        }
        attack.instance = Some(event.instance);
        if event.ident == *b"$CSS" && !attack.swung {
            attack.swung = true;
            self.swung += 1;
            let cues = combat::swing(attack.route, attack.damage > 0., false, event.position)
                .into_iter()
                .collect::<Vec<_>>();
            self.npc_cues += cues.len() as u64;
            return cues;
        }
        if matches!(
            &event.ident,
            b"$AH0" | b"$AH1" | b"$AH2" | b"$AH3" | b"$CAH"
        ) && !attack.contacted
        {
            attack.contacted = true;
            if std::mem::take(&mut attack.wound) {
                self.impacts.push(combat::VictimImpact {
                    victim: 0,
                    // Core's NPC direct attacks have no critical roll.
                    critical: Some(false),
                    kind: combat::ImpactKind::Melee,
                    source_hand: None,
                    source_position: event.position,
                });
            }
            if attack.damage <= 0. {
                return vec![];
            }
            let mut cues = Vec::new();
            if let Some(cue) = combat::impact(
                attack.route,
                attack.voice,
                event.ident,
                attack.slot,
                false,
                event.position,
            ) {
                cues.push(cue);
            }
            self.contacts += cues.len() as u64;
            self.npc_cues += cues.len() as u64;
            return cues;
        }
        vec![]
    }
    pub fn evidence(&self) -> Value {
        json!({"source":"M2 $CSS/$AH + WeaponSwingSounds2/WeaponImpactSounds/ItemSubClass/Material/CreatureSoundData",
            "clock":"accepted live full-body or masked upper-body attack animation", "attack_contexts":self.attacks.len(),"npc_attack_contexts":self.npc.len(),"npc_markers":self.npc_markers,"npc_cues":self.npc_cues,
            "swing_keys":self.swung,"contact_cues":self.contacts,"kit_ids":self.kit_ids(),
            "class_routes":self.routes.classes.keys().collect::<Vec<_>>(),
            "weapon_fields":"SHA-bound class_weapon(class,hand,quality); forms use unarmed routing",
            "limits":["Player confirmed direct melee and NPC actual EnemyAttack; no synthetic periodic contacts",
                "NPC wound requires same-action EnemyAttackResolved Melee, positive post-absorb damage and nonimmune; source AH/CAH only",
                "Core has no parry/block/offhand/critical NPC result model; none is inferred",
                "This ports benilla routing, not proof original Survivors dispatched every attack identically"]})
    }
}
#[cfg(test)]
fn creature_slot(kind: u32) -> usize {
    combat::creature_impact_slot(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::{Config, GearId, MeleeHitOutcome, RegionId, Simulation, SkillId, Vec2};
    fn fixture() -> Snapshot {
        let mut s =
            Simulation::with_config(1, Config::for_content(ClassId::Warrior, RegionId::Elwynn))
                .snapshot();
        s.phase = Phase::Playing;
        s.waiting_for_movement = false;
        s
    }
    fn routes() -> Routes {
        let mut row = RouteSet {
            swing: [[20, 21]; 6],
            impact: [[[30; 10], [31; 10]]; 6],
            miss: [MISS_2H; 6],
        };
        row.impact[4] = [[40; 10], [41; 10]];
        Routes {
            classes: BTreeMap::from([(1, row)]),
            catalog: None,
        }
    }

    fn resolved(id: u64, critical: bool) -> Event {
        Event::MeleeAttackResolved {
            attack_id: id,
            skill: SkillId::Cleave,
            hits: vec![MeleeHitOutcome {
                target: 9,
                position: Vec2::new(2., 3.),
                creature_source_id: 600,
                damage: 18.,
                critical,
            }],
        }
    }
    #[test]
    fn actual_keys_only_aoe_whoosh_once_and_dead_target_retained() {
        let s = fixture();
        assert!(s.enemies.is_empty());
        let mut e = resolved(1, false);
        if let Event::MeleeAttackResolved { hits, .. } = &mut e {
            let mut h = hits[0].clone();
            h.target = 10;
            h.critical = true;
            hits.push(h);
        }
        let mut m = Melee::with_routes(routes());
        m.ingest(&s, &[e.clone()], &HashMap::new(), &mut 42);
        assert_eq!(m.swung, 0);
        assert_eq!(m.contacts, 0);
        assert!(m.event(&s, 1, 7, *b"$FSD", [0.; 3], &mut 42).is_empty());
        assert!(m.take_impacts().is_empty());
        assert_eq!(m.event(&s, 1, 7, *b"$CSS", [0.; 3], &mut 42).len(), 1);
        m.ingest(&s, &[e], &HashMap::new(), &mut 42);
        assert!(m.event(&s, 1, 7, *b"$CSS", [0.; 3], &mut 42).is_empty());
        let hit = m.event(&s, 1, 7, *b"$CAH", [0.; 3], &mut 42);
        let impacts = m.take_impacts();
        assert_eq!(
            impacts.iter().map(|i| i.victim).collect::<Vec<_>>(),
            vec![9, 10]
        );
        assert_eq!(
            impacts.iter().map(|i| i.critical).collect::<Vec<_>>(),
            vec![Some(false), Some(true)]
        );
        assert!(
            impacts
                .iter()
                .all(|i| i.source_hand.is_none() && i.source_position == [0.; 3])
        );
        assert_eq!(hit.iter().map(|v| v.kit).collect::<Vec<_>>(), vec![30, 31]);
        assert_eq!(hit[0].position[0], 0.);
        assert!(m.event(&s, 1, 7, *b"$CAH", [0.; 3], &mut 42).is_empty());
        assert!(m.take_impacts().is_empty());
    }
    #[test]
    fn gear_is_captured_per_attack_and_run_pause_instance_guards_hold() {
        let mut s = fixture();
        let mut m = Melee::with_routes(routes());
        m.ingest(&s, &[resolved(1, true)], &HashMap::new(), &mut 42);
        s.gear.equipped[8] = GearId::from_parts_for_class(ClassId::Warrior, 8, 4);
        m.ingest(&s, &[resolved(2, false)], &HashMap::new(), &mut 42);
        s.phase = Phase::Paused;
        assert!(m.event(&s, 1, 7, *b"$CSS", [0.; 3], &mut 42).is_empty());
        s.phase = Phase::Playing;
        assert_eq!(m.event(&s, 1, 7, *b"$CSS", [0.; 3], &mut 42)[0].kit, 21);
        assert!(m.event(&s, 1, 8, *b"$CAH", [0.; 3], &mut 42).is_empty());
        assert_eq!(m.event(&s, 1, 7, *b"$CAH", [0.; 3], &mut 42)[0].kit, 31);
        assert_eq!(m.event(&s, 2, 8, *b"$CAH", [0.; 3], &mut 42)[0].kit, 40);
        s.run_id += 1;
        m.ingest(&s, &[], &HashMap::new(), &mut 42);
        assert!(m.event(&s, 2, 8, *b"$CSS", [0.; 3], &mut 42).is_empty());
    }
    #[test]
    fn npc_markers_require_real_attack_context_and_never_replay_across_instances_or_reset() {
        let s = fixture();
        let mut m = Melee::with_routes(routes());
        m.run = Some(s.run_id);
        let event = CombatAnimationEvent {
            attacker: 7,
            instance: 1,
            ident: *b"$CSS",
            position: [1., 2., 3.],
        };
        assert!(m.npc_event(&s, event.clone()).is_empty());
        m.npc.insert(
            7,
            NpcAttack {
                route: WeaponRoute {
                    swing: [20, 21],
                    impact: [[30; 10]; 2],
                    miss: 7080,
                },
                voice: CreatureSounds {
                    custom_attack: [40, 0, 0, 0],
                    ..Default::default()
                },
                slot: 0,
                damage: 12.,
                instance: None,
                swung: false,
                contacted: false,
                wound: false,
            },
        );
        assert_eq!(m.npc_event(&s, event.clone())[0].kit, 20);
        assert!(m.npc_event(&s, event.clone()).is_empty());
        let contact = CombatAnimationEvent {
            ident: *b"$AH0",
            ..event.clone()
        };
        assert!(
            m.npc_event(
                &s,
                CombatAnimationEvent {
                    instance: 2,
                    ..contact.clone()
                },
            )
            .is_empty()
        );
        assert_eq!(m.npc_event(&s, contact.clone())[0].kit, 40);
        assert!(m.npc_event(&s, contact).is_empty());
        m.reset();
        assert!(m.npc_event(&s, event).is_empty());
    }

    #[test]
    fn npc_direct_result_waits_for_real_contact_and_other_outcomes_do_not_wound() {
        use survivors_core::DamageTakenOutcome;
        let s = fixture();
        let mut m = Melee::with_routes(routes());
        m.run = Some(s.run_id);
        let attack = || NpcAttack {
            route: WeaponRoute {
                swing: [20, 21],
                impact: [[30; 10]; 2],
                miss: 7080,
            },
            voice: CreatureSounds::default(),
            slot: 0,
            damage: 12.,
            instance: None,
            swung: false,
            contacted: false,
            wound: false,
        };
        let marker = CombatAnimationEvent {
            attacker: 7,
            instance: 1,
            ident: *b"$CSS",
            position: [1., 2., 3.],
        };
        m.npc.insert(7, attack());
        let result = |kind, outcome| Event::EnemyAttackResolved {
            id: 7,
            position: Vec2::ZERO,
            kind,
            outcome,
        };
        m.npc_results(&[
            Event::EnemyAttack {
                id: 7,
                position: Vec2::ZERO,
                damage: 12.,
            },
            result(
                EnemyAttackKind::Melee,
                DamageTakenOutcome {
                    damage: 8.,
                    absorbed: 4.,
                    immune: false,
                },
            ),
        ]);
        assert!(
            m.take_start_cues().is_empty(),
            "receipt is not a second audio attack"
        );
        assert_eq!(m.npc_event(&s, marker.clone())[0].kit, 20);
        assert!(m.take_impacts().is_empty(), "whoosh is not actual contact");
        let contact = CombatAnimationEvent {
            ident: *b"$CAH",
            ..marker
        };
        m.npc_event(&s, contact.clone());
        let impacts = m.take_impacts();
        assert_eq!(impacts.len(), 1);
        assert_eq!(
            (impacts[0].victim, impacts[0].critical, impacts[0].kind),
            (0, Some(false), combat::ImpactKind::Melee)
        );
        assert_eq!(impacts[0].source_position, [1., 2., 3.]);
        assert!(impacts[0].source_hand.is_none());
        m.npc_event(&s, contact.clone());
        assert!(
            m.take_impacts().is_empty(),
            "same contact cannot replay the receipt"
        );
        // These are distinct actual Core result kinds, rather than HP-difference
        // inference or an invented NPC critical/defense outcome.
        for (kind, outcome) in [
            (
                EnemyAttackKind::Ranged { spell_id: 133 },
                DamageTakenOutcome {
                    damage: 12.,
                    absorbed: 0.,
                    immune: false,
                },
            ),
            (
                EnemyAttackKind::Melee,
                DamageTakenOutcome {
                    damage: 0.,
                    absorbed: 0.,
                    immune: true,
                },
            ),
            (
                EnemyAttackKind::Melee,
                DamageTakenOutcome {
                    damage: 0.,
                    absorbed: 12.,
                    immune: false,
                },
            ),
        ] {
            m.npc.insert(7, attack());
            m.npc_results(&[result(kind, outcome)]);
            m.npc_event(&s, contact.clone());
            assert!(m.take_impacts().is_empty());
        }
    }
    #[test]
    fn no_contact_is_miss_whoosh_only_and_no_cast_or_dot_invents_a_hit() {
        let s = fixture();
        let mut m = Melee::with_routes(routes());
        let e = Event::MeleeAttackResolved {
            attack_id: 1,
            skill: SkillId::Cleave,
            hits: vec![],
        };
        m.ingest(
            &s,
            &[
                e,
                Event::Hit {
                    target: 9,
                    position: Vec2::ZERO,
                    damage: 1.,
                    critical: true,
                    skill: SkillId::Rend,
                },
            ],
            &HashMap::new(),
            &mut 42,
        );
        assert_eq!(
            m.event(&s, 1, 2, *b"$CSS", [0.; 3], &mut 42)[0].kit,
            MISS_2H,
        );
        assert!(m.event(&s, 1, 2, *b"$CAH", [0.; 3], &mut 42).is_empty());
        assert!(m.event(&s, 2, 3, *b"$CSS", [0.; 3], &mut 42).is_empty());
        assert_eq!(
            [
                creature_slot(0),
                creature_slot(1),
                creature_slot(2),
                creature_slot(3)
            ],
            [0, 8, 7, 9]
        );
    }
}
