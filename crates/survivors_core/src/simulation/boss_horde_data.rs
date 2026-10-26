// Extracted fixed-client records; see scripts/extract_original_boss_hordes.py.
pub const BOSS_VISUAL_SPELLS: &[u32] = &[
    100, 339, 1680, 1856, 5740, 6304, 6432, 6917, 8599, 13812, 15284, 18499, 20549,
];
fn original_abilities(id: BossId) -> Vec<Ability> {
    match id {
        BossId::Hogger => vec![
            Ability {
                cooldown: 9.0,
                action: Action::Sequence {
                    spacing: 1.6,
                    actions: vec![
                        Action::Charge { spell: 100 },
                        Action::Cone {
                            spell: 15284,
                            radius: 8.0,
                            angle: 90.0,
                            cast: 1.0,
                            mult: 1.4,
                        },
                    ],
                },
            },
            Ability {
                cooldown: 14.0,
                action: Action::Summon(5),
            },
        ],
        BossId::MotherFang => vec![
            Ability {
                cooldown: 8.0,
                action: Action::Circle {
                    spell: 339,
                    radius: 8.0,
                    mult: 1.2,
                    knockback: 0.0,
                },
            },
            Ability {
                cooldown: 11.0,
                action: Action::Scatter {
                    spell: 6917,
                    count: 3,
                    radius: 3.0,
                    spread: 6.0,
                    cast: 1.6,
                    mult: 1.4,
                },
            },
            Ability {
                cooldown: 18.0,
                action: Action::Eggs {
                    entry:9600,
                    hatch_index:0,
                    count: 3,
                    hp_fraction: 0.03,
                    lifetime: 10.0,
                    hatch_count: 2,
                    radius: 6.0,
                },
            },
            Ability {
                cooldown: 16.0,
                action: Action::Summon(5),
            },
        ],
        BossId::RhahkZor => vec![
            Ability {
                cooldown: 7.0,
                action: Action::Cone {
                    spell: 6304,
                    radius: 11.0,
                    angle: 80.0,
                    cast: 1.1,
                    mult: 1.8,
                },
            },
            Ability {
                cooldown: 10.0,
                action: Action::Circle {
                    spell: 20549,
                    radius: 8.0,
                    mult: 1.4,
                    knockback: 12.0,
                },
            },
            Ability {
                cooldown: 11.0,
                action: Action::Charge { spell: 100 },
            },
            Ability {
                cooldown: 14.0,
                action: Action::Summon(8),
            },
        ],
        BossId::MrSmite => vec![
            Ability {
                cooldown: 8.0,
                action: Action::Charge { spell: 100 },
            },
            Ability {
                cooldown: 7.0,
                action: Action::Circle {
                    spell: 6432,
                    radius: 9.0,
                    mult: 1.8,
                    knockback: 0.0,
                },
            },
            Ability {
                cooldown: 13.0,
                action: Action::Summon(10),
            },
        ],
        BossId::EdwinVanCleef => vec![
            Ability {
                cooldown: 9.0,
                action: Action::Sequence {
                    spacing: 0.5,
                    actions: vec![
                        Action::Blink {
                            spell: 1856,
                            offset: 6.0,
                        },
                        Action::Cone {
                            spell: 15284,
                            radius: 10.0,
                            angle: 70.0,
                            cast: 1.2,
                            mult: 2.4,
                        },
                    ],
                },
            },
            Ability {
                cooldown: 7.0,
                action: Action::Target {
                    spell: 5740,
                    impact: 13812,
                    radius: 9.0,
                    cast: 1.5,
                    mult: 2.6,
                },
            },
            Ability {
                cooldown: 13.0,
                action: Action::Sequence {
                    spacing: 1.4,
                    actions: vec![
                        Action::Circle {
                            spell: 1680,
                            radius: 8.0,
                            mult: 2.0,
                            knockback: 0.0,
                        },
                        Action::Ring {
                            spell: 1680,
                            inner: 6.0,
                            outer: 16.0,
                            cast: 1.4,
                            mult: 2.2,
                        },
                    ],
                },
            },
            Ability {
                cooldown: 12.0,
                action: Action::Summon(12),
            },
        ],
        _ => vec![],
    }
}
fn original_phases(id: BossId) -> Vec<PhaseAction> {
    match id {
        BossId::Hogger => vec![PhaseAction {
            threshold: 0.5,
            action: Action::Circle {
                spell: 20549,
                radius: 7.0,
                mult: 1.0,
                knockback: 10.0,
            },
        }],
        BossId::MotherFang => vec![],
        BossId::RhahkZor => vec![],
        BossId::MrSmite => vec![
            PhaseAction {
                threshold: 0.66,
                action: Action::Replace {
                    spell: 18499,
                    main: 1390,
                    off: 1390,
                    abilities: vec![
                        Ability {
                            cooldown: 12.0,
                            action: Action::Whirl {
                                spell: 1680,
                                radius: 5.0,
                                duration: 2.5,
                                mult: 0.35,
                            },
                        },
                        Ability {
                            cooldown: 7.0,
                            action: Action::Charge { spell: 100 },
                        },
                        Ability {
                            cooldown: 13.0,
                            action: Action::Summon(8),
                        },
                    ],
                },
            },
            PhaseAction {
                threshold: 0.33,
                action: Action::Replace {
                    spell: 8599,
                    main: 1726,
                    off: 0,
                    abilities: vec![
                        Ability {
                            cooldown: 6.0,
                            action: Action::Cone {
                                spell: 15284,
                                radius: 12.0,
                                angle: 100.0,
                                cast: 1.2,
                                mult: 2.4,
                            },
                        },
                        Ability {
                            cooldown: 10.0,
                            action: Action::Circle {
                                spell: 20549,
                                radius: 9.0,
                                mult: 1.5,
                                knockback: 13.0,
                            },
                        },
                        Ability {
                            cooldown: 14.0,
                            action: Action::Summon(8),
                        },
                    ],
                },
            },
        ],
        BossId::EdwinVanCleef => vec![
            PhaseAction {
                threshold: 0.5,
                action: Action::Summon(8),
            },
            PhaseAction {
                threshold: 0.25,
                action: Action::Scatter {
                    spell: 13812,
                    count: 6,
                    radius: 4.0,
                    spread: 10.0,
                    cast: 2.0,
                    mult: 2.4,
                },
            },
        ],
        _ => vec![],
    }
}
