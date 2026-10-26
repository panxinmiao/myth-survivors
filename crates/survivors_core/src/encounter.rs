//! Elwynn encounter identity and renderer-free content records.
//! Encounter records include extracted data and inferred runtime rules.

use crate::EntityId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BossId {
    Hogger,
    MotherFang,
    RhahkZor,
    MrSmite,
    EdwinVanCleef,
    Naraxis,
    MorLadim,
    Stitches,
    Lupos,
    MorbentFel,
}

impl BossId {
    pub const ELWYNN: [Self; 5] = [
        Self::Hogger,
        Self::MotherFang,
        Self::RhahkZor,
        Self::MrSmite,
        Self::EdwinVanCleef,
    ];
    pub const DUSKWOOD: [Self; 5] = [
        Self::Naraxis,
        Self::MorLadim,
        Self::Stitches,
        Self::Lupos,
        Self::MorbentFel,
    ];
    pub const ALL: [Self; 10] = [
        Self::Hogger,
        Self::MotherFang,
        Self::RhahkZor,
        Self::MrSmite,
        Self::EdwinVanCleef,
        Self::Naraxis,
        Self::MorLadim,
        Self::Stitches,
        Self::Lupos,
        Self::MorbentFel,
    ];
    pub const fn index(self) -> usize {
        self as usize
    }
    pub const fn original_id(self) -> u32 {
        if self.index() < 5 {
            690 + self.index() as u32
        } else {
            790 + self.index() as u32 - 5
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Hogger => "hogger",
            Self::MotherFang => "mother_fang",
            Self::RhahkZor => "rhahk_zor",
            Self::MrSmite => "mr_smite",
            Self::EdwinVanCleef => "edwin_van_cleef",
            Self::Naraxis => "naraxis",
            Self::MorLadim => "mor_ladim",
            Self::Stitches => "stitches",
            Self::Lupos => "lupos",
            Self::MorbentFel => "morbent_fel",
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hogger => "Hogger",
            Self::MotherFang => "Mother Fang",
            Self::RhahkZor => "Rhahk'Zor",
            Self::MrSmite => "Mr. Smite",
            Self::EdwinVanCleef => "Edwin VanCleef",
            Self::Naraxis => "Naraxis",
            Self::MorLadim => "Mor Ladim",
            Self::Stitches => "Stitches",
            Self::Lupos => "Lupos",
            Self::MorbentFel => "Morbent Fel",
        }
    }
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Hogger => "霍格",
            Self::MotherFang => "毒牙之母",
            Self::RhahkZor => "拉克佐",
            Self::MrSmite => "斯迈特先生",
            Self::EdwinVanCleef => "艾德温·范克里夫",
            Self::Naraxis => "纳拉克西斯",
            Self::MorLadim => "摩拉迪姆",
            Self::Stitches => "缝合怪",
            Self::Lupos => "鲁伯斯",
            Self::MorbentFel => "摩本特·费尔",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BossEncounter {
    pub id: BossId,
    pub spawn_seconds: f32,
    pub hp: f32,
    pub damage: f32,
    pub speed: f32,
    pub radius: f32,
    pub attack_range: f32,
    pub attack_interval: f32,
    pub xp: f32,
    pub final_boss: bool,
}

/// Immutable schedule plus current authority state. An overdue undefeated boss
/// remains alive when later bosses arrive; a schedule entry never spawns twice.
#[derive(Clone, Debug, PartialEq)]
pub struct BossProgress {
    pub id: BossId,
    pub spawn_seconds: f32,
    pub spawned: bool,
    pub defeated: bool,
    pub entity_id: Option<EntityId>,
    pub final_boss: bool,
}

/// HP, contact damage, speed and schedule directly extracted from the installed
/// original EXE's Elwynn table. Attack interval/reach and XP base come from its
/// spawn/death code. Collision radius is still a local navigation adapter.
pub fn elwynn_bosses() -> Vec<BossEncounter> {
    BossId::ELWYNN
        .into_iter()
        .zip([
            (180.0, 3600.0, 22.0, 5.6, 3.5),
            (360.0, 9000.0, 30.0, 6.0, 0.83),
            (540.0, 17000.0, 38.0, 5.4, 2.98),
            (720.0, 28000.0, 46.0, 6.2, 4.46),
            (960.0, 52500.0, 54.0, 6.6, 8.24),
        ])
        .map(
            |(id, (spawn_seconds, hp, damage, speed, scale))| BossEncounter {
                id,
                spawn_seconds,
                hp,
                damage,
                speed,
                radius: 1.2,
                attack_range: (1.5_f32 * scale + 3.5).min(9.0),
                attack_interval: 2.0,
                xp: 60.0,
                final_boss: id == BossId::EdwinVanCleef,
            },
        )
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangedAttack {
    pub spell_id: u32,
    pub range: f32,
    pub cast_time: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnemyArchetype {
    pub id: u32,
    pub name: &'static str,
    pub name_zh: &'static str,
    pub hp: f32,
    pub damage: f32,
    pub attack_interval: f32,
    pub speed: f32,
    pub radius: f32,
    pub attack_range: f32,
    pub xp: f32,
    pub spawn_cost: f32,
    pub first_seconds: f32,
    pub elite: bool,
    pub ranged: Option<RangedAttack>,
}

impl Default for EnemyArchetype {
    fn default() -> Self {
        elwynn_enemies().remove(0)
    }
}

/// Original EXE records at file 0x6cb3d00, stride 80. The collision radius
/// is an adapter constant; the rest of each record is extracted content.
pub fn elwynn_enemies() -> Vec<EnemyArchetype> {
    vec![
        EnemyArchetype {
            id: 600,
            name: "Kobold Vermin",
            name_zh: "狗头人寄生虫",
            hp: 24.0,
            damage: 3.0,
            attack_interval: 1.6,
            speed: 5.0,
            xp: 1.0,
            spawn_cost: 1.0,
            attack_range: 3.28,
            radius: 0.55,
            first_seconds: 0.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 601,
            name: "Young Wolf",
            name_zh: "幼狼",
            hp: 18.0,
            damage: 3.0,
            attack_interval: 1.3,
            speed: 7.4,
            xp: 1.0,
            spawn_cost: 1.0,
            attack_range: 3.04,
            radius: 0.55,
            first_seconds: 30.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 602,
            name: "Murloc Streamrunner",
            name_zh: "鱼人激流者",
            hp: 30.0,
            damage: 4.0,
            attack_interval: 1.6,
            speed: 5.6,
            xp: 1.0,
            spawn_cost: 1.0,
            attack_range: 3.4,
            radius: 0.55,
            first_seconds: 72.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 603,
            name: "Kobold Geomancer",
            name_zh: "狗头人地卜师",
            hp: 30.0,
            damage: 6.0,
            attack_interval: 3.2,
            speed: 5.0,
            xp: 2.0,
            spawn_cost: 2.0,
            attack_range: 3.4,
            radius: 0.55,
            first_seconds: 120.0,
            elite: false,
            ranged: Some(RangedAttack {
                spell_id: 133,
                range: 18.0,
                cast_time: 1.8,
            }),
        },
        EnemyArchetype {
            id: 604,
            name: "Defias Thug",
            name_zh: "迪菲亚暴徒",
            hp: 44.0,
            damage: 6.0,
            attack_interval: 1.8,
            speed: 5.4,
            xp: 2.0,
            spawn_cost: 1.5,
            attack_range: 3.4,
            radius: 0.55,
            first_seconds: 180.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 605,
            name: "Riverpaw Brute",
            name_zh: "河爪蛮兵",
            hp: 120.0,
            damage: 9.0,
            attack_interval: 2.2,
            speed: 4.6,
            xp: 4.0,
            spawn_cost: 3.0,
            attack_range: 3.52,
            radius: 0.55,
            first_seconds: 270.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 606,
            name: "Prowler",
            name_zh: "潜伏者",
            hp: 50.0,
            damage: 7.0,
            attack_interval: 1.3,
            speed: 7.6,
            xp: 2.0,
            spawn_cost: 1.5,
            attack_range: 3.76,
            radius: 0.55,
            first_seconds: 360.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 607,
            name: "Defias Rogue Wizard",
            name_zh: "迪菲亚流氓巫师",
            hp: 40.0,
            damage: 7.0,
            attack_interval: 3.2,
            speed: 5.0,
            xp: 3.0,
            spawn_cost: 2.0,
            attack_range: 3.4,
            radius: 0.55,
            first_seconds: 450.0,
            elite: false,
            ranged: Some(RangedAttack {
                spell_id: 116,
                range: 18.0,
                cast_time: 1.6,
            }),
        },
        EnemyArchetype {
            id: 608,
            name: "Defias Enforcer",
            name_zh: "迪菲亚执行者",
            hp: 170.0,
            damage: 12.0,
            attack_interval: 2.2,
            speed: 4.8,
            xp: 4.0,
            spawn_cost: 3.0,
            attack_range: 3.7,
            radius: 0.55,
            first_seconds: 540.0,
            elite: false,
            ranged: None,
        },
        EnemyArchetype {
            id: 609,
            name: "Kobold Taskmaster",
            name_zh: "狗头人工头",
            hp: 600.0,
            damage: 18.0,
            attack_interval: 2.0,
            speed: 5.4,
            xp: 25.0,
            spawn_cost: 12.0,
            attack_range: 4.636,
            radius: 0.85,
            first_seconds: 210.0,
            elite: true,
            ranged: None,
        },
        EnemyArchetype {
            id: 610,
            name: "Gruff Swiftbite",
            name_zh: "格鲁夫·迅牙",
            hp: 800.0,
            damage: 22.0,
            attack_interval: 1.6,
            speed: 6.6,
            xp: 28.0,
            spawn_cost: 13.0,
            attack_range: 4.144,
            radius: 0.85,
            first_seconds: 480.0,
            elite: true,
            ranged: None,
        },
        EnemyArchetype {
            id: 611,
            name: "Bellygrub",
            name_zh: "大肚子",
            hp: 1000.0,
            damage: 26.0,
            attack_interval: 2.4,
            speed: 5.0,
            xp: 30.0,
            spawn_cost: 14.0,
            attack_range: 5.764,
            radius: 0.85,
            first_seconds: 780.0,
            elite: true,
            ranged: None,
        },
    ]
}

#[path = "duskwood_data.rs"]
mod duskwood;
pub use duskwood::{duskwood_bosses, duskwood_enemies};
