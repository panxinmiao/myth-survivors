// Generated from SHA-checked client data by scripts/extract_original_guardians.py.
fn abilities(entry: u32) -> Vec<Ability> {
    match entry {
        609 => vec![
            Ability {
                cooldown: 9.0,
                action: Action::Charge { spell: 100 },
            },
            Ability {
                cooldown: 10.0,
                action: Action::Scatter {
                    spell: 133,
                    count: 3,
                    radius: 3.5,
                    spread: 7.0,
                    cast: 1.6,
                    mult: 1.2,
                },
            },
            Ability {
                cooldown: 15.0,
                action: Action::Summon(4),
            },
        ],
        610 => vec![
            Ability {
                cooldown: 11.0,
                action: Action::Sequence {
                    spacing: 1.6,
                    actions: vec![Action::Charge { spell: 100 }, Action::Charge { spell: 100 }],
                },
            },
            Ability {
                cooldown: 7.0,
                action: Action::Cone {
                    spell: 15284,
                    radius: 7.0,
                    angle: 90.0,
                    cast: 1.0,
                    mult: 1.4,
                },
            },
            Ability {
                cooldown: 16.0,
                action: Action::Summon(3),
            },
        ],
        611 => vec![
            Ability {
                cooldown: 9.0,
                action: Action::Circle {
                    spell: 20549,
                    radius: 7.0,
                    mult: 1.3,
                    knockback: 12.0,
                },
            },
            Ability {
                cooldown: 12.0,
                action: Action::Ground {
                    spell: 6524,
                    radius: 5.0,
                    cast: 1.6,
                    mult: 1.2,
                    duration: 6.0,
                    dot: 0.3,
                },
            },
            Ability {
                cooldown: 9.0,
                action: Action::Charge { spell: 100 },
            },
        ],
        _ => vec![],
    }
}
fn phases(entry: u32) -> Vec<(f32, Action)> {
    match entry {
        609 => vec![],
        610 => vec![],
        611 => vec![(
            0.5,
            Action::Sequence {
                spacing: 1.6,
                actions: vec![Action::Charge { spell: 100 }, Action::Charge { spell: 100 }],
            },
        )],
        _ => vec![],
    }
}
