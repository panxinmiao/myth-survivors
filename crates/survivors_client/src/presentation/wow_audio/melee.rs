//! M2-timed melee audio, adapted from pinned benilla sound/combat.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//! Source item fields are recovered by extract_warrior_weapon_audio.py. Audio
//! neither predicts hits nor schedules a second attack clock.
use super::CreatureSounds;
use anyhow::Result;
use benilla_formats as bf;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use survivors_core::{ClassId, Event, Phase, Snapshot};

// Weapon fields come from the exact-SHA all-class equipment generator.
const MISS_1H: u32 = 7080;
const MISS_2H: u32 = 7081;
#[derive(Clone)]
struct RouteSet {
    swing: [[u32; 2]; 6],
    impact: [[[u32; 10]; 2]; 6],
    miss: [u32; 6],
}
#[derive(Clone)]
struct Routes {
    classes: BTreeMap<u8, RouteSet>,
}
impl Routes {
    fn load(chain: &mut bf::Chain) -> Result<Self> {
        let swings = bf::load_weapon_swing_catalog(chain)?;
        let impacts = bf::load_weapon_impact_catalog(chain)?;
        let materials = bf::load_material_catalog(chain)?;
        let subclasses = bf::load_item_sub_classes(chain)?;
        let mut classes = BTreeMap::new();
        for raw in ClassId::ALL.into_iter().map(ClassId::raw).chain([0]) {
            let mut out = RouteSet {
                swing: [[0; 2]; 6],
                impact: [[[0; 10]; 2]; 6],
                miss: [MISS_1H; 6],
            };
            for q in 0..6 {
                let weapon = crate::assets::content::class_weapon(raw, 0, q as u8);
                let subclass = weapon
                    .filter(|w| w.item_class == 2)
                    .map_or(13, |w| w.subclass);
                let material = weapon.map_or(0, |w| w.material);
                out.miss[q] = if weapon.is_some_and(|w| w.inventory_type == 17) {
                    MISS_2H
                } else {
                    MISS_1H
                };
                for critical in [false, true] {
                    out.swing[q][usize::from(critical)] = subclasses
                        .weapon_swing_size(2, subclass)
                        .and_then(|weight| swings.kit(weight, critical))
                        .unwrap_or(0);
                }
                if let Some(row) = impacts.get(subclass, materials.is_metal(material)) {
                    out.impact[q] = [row.impact, row.crit];
                }
            }
            classes.insert(raw, out);
        }
        Ok(Self { classes })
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

pub(super) struct Cue {
    pub kit: u32,
    pub position: [f32; 3],
}
struct Attack {
    instance: Option<u64>,
    swing: u32,
    contacts: Vec<Cue>,
    swung: bool,
    contacted: bool,
}
pub(super) struct Melee {
    routes: Routes,
    run: Option<u64>,
    attacks: BTreeMap<u64, Attack>,
    swung: u64,
    contacts: u64,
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
        }
    }
    pub fn reset(&mut self) {
        self.run = None;
        self.attacks.clear();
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
    ) {
        if self.run != Some(snapshot.run_id) {
            self.reset();
            self.run = Some(snapshot.run_id);
        }
        if snapshot.phase == Phase::Menu {
            self.attacks.clear();
            return;
        }
        let quality = snapshot.gear.equipped[8]
            .filter(|item| item.class_id() == snapshot.class_id)
            .map_or(0, |item| item.quality().min(5) as usize);
        let routes = self.routes.for_snapshot(snapshot);
        for event in events {
            let Event::MeleeAttackResolved {
                attack_id, hits, ..
            } = event
            else {
                continue;
            };
            // Repeated host delivery must not rearm an already played attack.
            self.attacks.entry(*attack_id).or_insert_with(|| {
                let swing = hits.first().map_or(routes.miss[quality], |hit| {
                    routes.swing[quality][usize::from(hit.critical)]
                });
                let contacts = hits
                    .iter()
                    .map(|hit| {
                        // Same source fallback as benilla: absent CSD takes flesh.
                        let material = creatures
                            .get(&hit.creature_source_id)
                            .map_or(0, |v| v.impact_type);
                        Cue {
                            kit: routes.impact[quality][usize::from(hit.critical)]
                                [creature_slot(material)],
                            position: [hit.position.x, snapshot.hero.ground_y + 1., hit.position.z],
                        }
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
    pub fn event(
        &mut self,
        snapshot: &Snapshot,
        attack_id: u64,
        instance: u64,
        ident: [u8; 4],
        position: [f32; 3],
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
            return vec![Cue {
                kit: attack.swing,
                position,
            }];
        }
        if matches!(&ident, b"$AH0" | b"$AH1" | b"$AH2" | b"$AH3" | b"$CAH") && !attack.contacted {
            attack.contacted = true;
            self.contacts += attack.contacts.len() as u64;
            return std::mem::take(&mut attack.contacts);
        }
        Vec::new()
    }
    pub fn evidence(&self) -> Value {
        json!({"source":"M2 $CSS/$AH + WeaponSwingSounds2/WeaponImpactSounds/ItemSubClass/Material/CreatureSoundData",
            "clock":"accepted live full-body or masked upper-body attack animation", "attack_contexts":self.attacks.len(),
            "swing_keys":self.swung,"contact_cues":self.contacts,"kit_ids":self.kit_ids(),
            "class_routes":self.routes.classes.keys().collect::<Vec<_>>(),
            "weapon_fields":"SHA-bound class_weapon(class,hand,quality); forms use unarmed routing",
            "limits":["Player direct melee only; no invented periodic, exertion or injury vocal routes",
                "Current core has confirmed hits and absent contacts; no parry/block/immune outcome model",
                "This ports benilla routing, not proof original Survivors dispatched every attack identically"]})
    }
}
fn creature_slot(kind: u32) -> usize {
    match kind {
        1 => bf::impact_slot::STONE,
        2 => bf::impact_slot::WOOD,
        3 => bf::impact_slot::ETHEREAL,
        _ => bf::impact_slot::FLESH,
    }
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
        m.ingest(&s, &[e.clone()], &HashMap::new());
        assert_eq!(m.swung, 0);
        assert_eq!(m.contacts, 0);
        assert!(m.event(&s, 1, 7, *b"$FSD", [0.; 3]).is_empty());
        assert_eq!(m.event(&s, 1, 7, *b"$CSS", [0.; 3]).len(), 1);
        m.ingest(&s, &[e], &HashMap::new());
        assert!(m.event(&s, 1, 7, *b"$CSS", [0.; 3]).is_empty());
        let hit = m.event(&s, 1, 7, *b"$AH0", [0.; 3]);
        assert_eq!(hit.iter().map(|v| v.kit).collect::<Vec<_>>(), vec![30, 31]);
        assert_eq!(hit[0].position[0], 2.);
        assert!(m.event(&s, 1, 7, *b"$CAH", [0.; 3]).is_empty());
    }
    #[test]
    fn gear_is_captured_per_attack_and_run_pause_instance_guards_hold() {
        let mut s = fixture();
        let mut m = Melee::with_routes(routes());
        m.ingest(&s, &[resolved(1, true)], &HashMap::new());
        s.gear.equipped[8] = GearId::from_parts_for_class(ClassId::Warrior, 8, 4);
        m.ingest(&s, &[resolved(2, false)], &HashMap::new());
        s.phase = Phase::Paused;
        assert!(m.event(&s, 1, 7, *b"$CSS", [0.; 3]).is_empty());
        s.phase = Phase::Playing;
        assert_eq!(m.event(&s, 1, 7, *b"$CSS", [0.; 3])[0].kit, 21);
        assert!(m.event(&s, 1, 8, *b"$AH0", [0.; 3]).is_empty());
        assert_eq!(m.event(&s, 1, 7, *b"$AH0", [0.; 3])[0].kit, 31);
        assert_eq!(m.event(&s, 2, 8, *b"$AH0", [0.; 3])[0].kit, 40);
        s.run_id += 1;
        m.ingest(&s, &[], &HashMap::new());
        assert!(m.event(&s, 2, 8, *b"$CSS", [0.; 3]).is_empty());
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
        );
        assert_eq!(m.event(&s, 1, 2, *b"$CSS", [0.; 3])[0].kit, MISS_2H);
        assert!(m.event(&s, 1, 2, *b"$AH0", [0.; 3]).is_empty());
        assert!(m.event(&s, 2, 3, *b"$CSS", [0.; 3]).is_empty());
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
