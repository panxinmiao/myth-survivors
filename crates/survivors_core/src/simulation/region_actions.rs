// SHA0258 dispatcher 14592c190 and hazard updater 145922f90. The source's
// 48-byte Action payloads are preserved by all_region_actions_data.rs.
#[derive(Clone, Debug)]
pub(super) enum RegionAction {
    Line {
        spell: u32,
        length: f32,
        width: f32,
        cast: f32,
        mult: f32,
    },
    SafeCircles {
        spell: u32,
        count: u32,
        radius: f32,
        spread: f32,
        cast: f32,
        mult: f32,
    },
    RotatingBeam {
        spell: u32,
        length: f32,
        width: f32,
        cast: f32,
        duration: f32,
        mult: f32,
    },
    Cross {
        spell: u32,
        length: f32,
        width: f32,
        cast: f32,
        mult: f32,
    },
    GridWave {
        spell: u32,
        rows: u32,
        columns: u32,
        radius: f32,
        cast: f32,
        spacing: f32,
        mult: f32,
    },
    Shield {
        spell: u32,
        duration: f32,
    },
    StandStill {
        spell: u32,
        cast: f32,
        mult: f32,
    },
    SafeRing {
        spell: u32,
        radius: f32,
        cast: f32,
        duration: f32,
        mult: f32,
    },
    LaneWaves {
        spell: u32,
        count: u32,
        width: f32,
        cast: f32,
        spacing: f32,
        waves: u32,
        mult: f32,
    },
    HeroBomb {
        spell: u32,
        radius: f32,
        cast: f32,
        mult: f32,
        enemy_mult: f32,
    },
    SummonImpacts {
        spell: u32,
        enemy_index: u32,
        count: u32,
        radius: f32,
        spread: f32,
        cast: f32,
        mult: f32,
    },
    WeakeningCrystals {
        spell: u32,
        count: u32,
        radius: f32,
        spread: f32,
        cast: f32,
        duration: f32,
    },
    Objects {
        entry: u32,
        count: u32,
        hp_fraction: f32,
        lifetime: f32,
        radius: f32,
        heal_fraction: f32,
    },
}
impl RegionAction {
    fn passive(&self) -> bool {
        matches!(self, Self::Objects { .. } | Self::Shield { .. })
    }
    fn duration(&self) -> f32 {
        match self {
            Self::Objects { .. } | Self::Shield { .. } => 0.,
            Self::RotatingBeam { cast, duration, .. } => cast + duration,
            Self::GridWave {
                cast,
                columns,
                spacing,
                ..
            } => cast + *columns as f32 * spacing,
            Self::LaneWaves {
                cast,
                waves,
                spacing,
                ..
            } => cast + *waves as f32 * spacing,
            Self::SummonImpacts { cast, count, .. } => cast + *count as f32 * 0.45,
            Self::Line { cast, .. }
            | Self::SafeCircles { cast, .. }
            | Self::Cross { cast, .. }
            | Self::StandStill { cast, .. }
            | Self::SafeRing { cast, .. }
            | Self::HeroBomb { cast, .. }
            | Self::WeakeningCrystals { cast, .. } => *cast,
        }
    }
    fn movement_duration(&self) -> f32 {
        match self {
            Self::Objects { .. } | Self::Shield { .. } => 0.,
            Self::RotatingBeam { cast, duration, .. } => cast + duration,
            Self::Line { cast, .. }
            | Self::SafeCircles { cast, .. }
            | Self::Cross { cast, .. }
            | Self::GridWave { cast, .. }
            | Self::StandStill { cast, .. }
            | Self::SafeRing { cast, .. }
            | Self::LaneWaves { cast, .. }
            | Self::HeroBomb { cast, .. }
            | Self::SummonImpacts { cast, .. }
            | Self::WeakeningCrystals { cast, .. } => *cast,
        }
    }
    fn cast_duration(&self) -> f32 {
        // 14592cffb locks a rotating beam for cast+duration, while
        // 14592d013 sends only cast to the visual cast-bar helper.
        match self {
            Self::RotatingBeam { cast, .. } => *cast,
            _ => self.movement_duration(),
        }
    }
    fn spell(&self) -> u32 {
        match self {
            Self::Objects { .. } => 0,
            Self::Line { spell, .. }
            | Self::SafeCircles { spell, .. }
            | Self::RotatingBeam { spell, .. }
            | Self::Cross { spell, .. }
            | Self::GridWave { spell, .. }
            | Self::Shield { spell, .. }
            | Self::StandStill { spell, .. }
            | Self::SafeRing { spell, .. }
            | Self::LaneWaves { spell, .. }
            | Self::HeroBomb { spell, .. }
            | Self::SummonImpacts { spell, .. }
            | Self::WeakeningCrystals { spell, .. } => *spell,
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum HazardRule {
    Normal,
    SafeGroup(EntityId),
    StandStill { lock: u64 },
    Bomb { lock: u64, enemy_damage: f32 },
    Summon(u32),
    Crystal { duration: f32 },
}
#[derive(Clone, Debug)]
struct Protection {
    owner: EntityId,
    shield_spell: u32,
    shield_until: u64,
    weak_until: u64,
}

impl Simulation {
    fn region_status(state: &mut BossHordeState, owner: EntityId) -> &mut Protection {
        if let Some(i) = state.protections.iter().position(|p| p.owner == owner) {
            return &mut state.protections[i];
        }
        state.protections.push(Protection {
            owner,
            shield_spell: 0,
            shield_until: 0,
            weak_until: 0,
        });
        state.protections.last_mut().unwrap()
    }
    fn region_hazard_point(&self, p: Vec2) -> Vec2 {
        let center = self.config.start_position;
        let delta = p - center;
        let radius = self
            .config
            .battlefield_radius
            .unwrap_or(self.config.arena_half_size)
            + 10.;
        if delta.length() > radius {
            center + delta.normalized() * radius
        } else {
            p
        }
    }
    #[allow(clippy::too_many_arguments)] // Preserve the source event's owner, boss identity, origin, direction, damage and action payload.
    fn perform_region_action(
        &mut self,
        state: &mut BossHordeState,
        owner: EntityId,
        boss: Option<BossId>,
        origin: Vec2,
        dir: Vec2,
        damage: f32,
        action: RegionAction,
    ) {
        let spell = action.spell();
        let cast = action.cast_duration();
        self.begin_encounter_cast(state, owner, spell, cast);
        if let Some(boss_id) = boss {
            self.events.push(Event::BossAction {
                id: owner,
                boss_id,
                kind: if action.passive() {
                    BossActionKind::Summon
                } else {
                    BossActionKind::Cast
                },
                spell_id: spell,
                position: origin,
                target: self.position,
                cast_time: cast,
            });
        } else {
            self.events.push(Event::EnemyCastStarted {
                id: owner,
                spell_id: spell,
                position: origin,
                target: self.position,
                cast_time: cast,
            });
        }
        match action {
            RegionAction::Line {
                length,
                width,
                cast,
                mult,
                ..
            } => self.new_hazard(
                state,
                owner,
                boss,
                spell,
                origin,
                dir,
                HazardShape::Line { length, width },
                cast,
                damage * mult,
                false,
                0.,
                0.,
            ),
            RegionAction::Cross {
                length,
                width,
                cast,
                mult,
                ..
            } => {
                let angle = dir.z.atan2(dir.x);
                for i in 0..4 {
                    self.new_hazard(
                        state,
                        owner,
                        boss,
                        spell,
                        origin,
                        direction(angle + i as f32 * PI * 0.5),
                        HazardShape::Line { length, width },
                        cast,
                        damage * mult,
                        false,
                        0.,
                        0.,
                    );
                }
            }
            RegionAction::SafeCircles {
                count,
                radius,
                spread,
                cast,
                mult,
                ..
            }
            | RegionAction::WeakeningCrystals {
                count,
                radius,
                spread,
                cast,
                duration: mult,
                ..
            } => {
                let safe_group = self.serial();
                let base = self.rng.f32() * TAU;
                let crystals = matches!(action, RegionAction::WeakeningCrystals { .. });
                for i in 0..count.max(1) {
                    let d = spread * self.rng.range(0.7, 1.);
                    let p = self.region_hazard_point(
                        self.position + direction(base + i as f32 * TAU / count.max(1) as f32) * d,
                    );
                    self.new_hazard(
                        state,
                        owner,
                        boss,
                        spell,
                        p,
                        dir,
                        HazardShape::Circle { radius },
                        cast,
                        if crystals { 0. } else { damage * mult },
                        false,
                        0.,
                        0.,
                    );
                    let h = state.hazards.last_mut().unwrap();
                    h.snapshot.safe = true;
                    h.rule = if crystals {
                        HazardRule::Crystal { duration: mult }
                    } else {
                        HazardRule::SafeGroup(safe_group)
                    };
                }
            }
            RegionAction::RotatingBeam {
                length,
                width,
                cast,
                duration,
                mult,
                ..
            } => {
                self.new_hazard(
                    state,
                    owner,
                    boss,
                    spell,
                    origin,
                    dir,
                    HazardShape::Line { length, width },
                    cast,
                    damage * mult,
                    true,
                    duration,
                    0.,
                );
                let h = state.hazards.last_mut().unwrap();
                h.interval = seconds_to_ticks(0.25);
                h.motion = HazardMotion::Rotate(
                    if self.rng.f32() < 0.5 { -PI } else { PI } / duration.max(FIXED_DT),
                );
            }
            RegionAction::GridWave {
                rows,
                columns,
                radius,
                cast,
                spacing,
                mult,
                ..
            } => {
                let angle = self.rng.f32() * TAU;
                let along = direction(angle);
                let across = direction(angle + PI * 0.5);
                for row in 0..rows {
                    for col in 0..columns {
                        let a = (row as f32 - (rows.saturating_sub(1)) as f32 * 0.5) * radius * 2.6;
                        let b = (col as f32 - columns as f32 * 0.5)
                            * radius
                            * 1.6
                            * if row % 2 == 0 { 1. } else { -1. };
                        let p = self.region_hazard_point(self.position + across * a + along * b);
                        self.new_hazard(
                            state,
                            owner,
                            boss,
                            spell,
                            p,
                            along,
                            HazardShape::Circle { radius },
                            cast + col as f32 * spacing,
                            damage * mult,
                            false,
                            0.,
                            0.,
                        );
                    }
                }
            }
            RegionAction::Shield { duration, .. } => {
                let status = Self::region_status(state, owner);
                status.shield_spell = spell;
                status.shield_until = self.ticks + seconds_to_ticks(duration);
            }
            RegionAction::StandStill { cast, mult, .. } => {
                self.new_hazard(
                    state,
                    owner,
                    boss,
                    spell,
                    self.position,
                    dir,
                    HazardShape::Circle { radius: 2.5 },
                    cast,
                    damage * mult,
                    false,
                    0.,
                    0.,
                );
                let h = state.hazards.last_mut().unwrap();
                h.rule = HazardRule::StandStill {
                    lock: self.ticks + seconds_to_ticks(0.8),
                };
                h.snapshot.safe = true;
            }
            RegionAction::SafeRing {
                radius,
                cast,
                duration,
                mult,
                ..
            } => self.new_hazard(
                state,
                owner,
                boss,
                spell,
                self.position,
                dir,
                HazardShape::Ring {
                    inner: radius,
                    outer: radius + 40.,
                },
                cast,
                damage * mult,
                false,
                duration,
                0.,
            ),
            RegionAction::LaneWaves {
                count,
                width,
                cast,
                spacing,
                waves,
                mult,
                ..
            } => {
                let angle = self.rng.f32() * TAU;
                let along = direction(angle);
                let across = direction(angle + PI * 0.5);
                for wave in 0..waves.max(1) {
                    for lane in 0..count.max(1) {
                        if lane % 2 != wave % 2 {
                            continue;
                        }
                        let p = self.position - along * 30.
                            + across
                                * ((lane as f32 - (count.saturating_sub(1)) as f32 * 0.5) * width);
                        self.new_hazard(
                            state,
                            owner,
                            boss,
                            spell,
                            p,
                            along,
                            HazardShape::Line { length: 60., width },
                            cast + wave as f32 * spacing,
                            damage * mult,
                            false,
                            0.,
                            0.,
                        );
                        if wave > 0 {
                            let h = state.hazards.last_mut().unwrap();
                            h.visible_from = h
                                .first
                                .saturating_sub(seconds_to_ticks((spacing * 0.9).min(1.4)));
                        }
                    }
                }
            }
            RegionAction::HeroBomb {
                radius,
                cast,
                mult,
                enemy_mult,
                ..
            } => {
                self.new_hazard(
                    state,
                    owner,
                    boss,
                    spell,
                    self.position,
                    dir,
                    HazardShape::Circle { radius },
                    cast,
                    damage * mult,
                    false,
                    0.,
                    0.,
                );
                state.hazards.last_mut().unwrap().rule = HazardRule::Bomb {
                    lock: self.ticks + seconds_to_ticks((cast - 1.6).max(0.)),
                    enemy_damage: damage * enemy_mult,
                };
            }
            RegionAction::SummonImpacts {
                enemy_index,
                count,
                radius,
                spread,
                cast,
                mult,
                ..
            } => {
                let base = self.rng.f32() * TAU;
                for i in 0..count {
                    let p = if i == 0 {
                        self.position
                    } else {
                        self.position
                            + direction(base + i as f32 * TAU / count as f32)
                                * (spread * self.rng.range(0.7, 1.))
                    };
                    self.new_hazard(
                        state,
                        owner,
                        boss,
                        spell,
                        self.region_hazard_point(p),
                        dir,
                        HazardShape::Circle { radius },
                        cast + i as f32 * 0.45,
                        damage * mult,
                        false,
                        0.,
                        0.,
                    );
                    state.hazards.last_mut().unwrap().rule = HazardRule::Summon(enemy_index);
                }
            }
            RegionAction::Objects {
                entry,
                count,
                hp_fraction,
                lifetime,
                radius,
                heal_fraction,
            } => {
                let hp = self
                    .enemies
                    .iter()
                    .find(|e| e.id == owner)
                    .map_or(1., |e| e.max_hp)
                    * hp_fraction;
                for i in 0..count {
                    let p = origin + direction(TAU * i as f32 / count.max(1) as f32) * radius;
                    let Some(p) = self.grounded_spawn_near(p, origin, 0.55) else {
                        continue;
                    };
                    let spec = EnemyArchetype {
                        id: entry,
                        name: region_object_name(entry),
                        name_zh: region_object_name(entry),
                        speed: 0.,
                        damage: 0.,
                        xp: 0.,
                        spawn_cost: 0.,
                        radius: 0.55,
                        ..EnemyArchetype::default()
                    };
                    let id = self.add_enemy(p, &spec);
                    let e = self.enemies.last_mut().unwrap();
                    e.hp = hp.max(1.);
                    e.max_hp = e.hp;
                    e.summoned_by = Some(owner);
                    state.wards.push(Ward {
                        id,
                        owner,
                        expire: self.ticks + seconds_to_ticks(lifetime),
                        heal_fraction,
                        next_heal: self.ticks + seconds_to_ticks(1.),
                    });
                }
            }
        }
    }
}
