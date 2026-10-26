//! Run jewelry recovered from the pinned original executable (SHA 0258b8a4...).
//! Tables: file 0x7004290; increments: VA 0x14583be70; stats: VA 0x14590dd40.
//! The independent state machine never owns a clock or RNG. Simulation supplies
//! reward triggers and random selections and pauses while `offer()` is present.
//! Amulets share the reward transaction while retaining their own rank/proc rules.
#[path = "amulets.rs"]
mod amulets;
pub use amulets::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JewelryKind {
    Ring,
    Trinket,
    Amulet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum JewelryEffect {
    Damage,
    CooldownHaste,
    MaxHealth,
    CritChance,
    CritDamage,
    ReductionAndHealth,
    HealthAndReduction,
    Regeneration,
    Area,
    DoubleCast,
    MovementSpeed,
    PickupRange,
    Experience,
    Gold,
    Luck,
    HealOnKill,
    Revivals,
    BuffStrength,
    Lifesteal,
    DotHaste,
    Amulet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct JewelryId(u8);
impl JewelryId {
    pub const ALL: [Self; 63] = [
        Self(0),
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
        Self(8),
        Self(9),
        Self(10),
        Self(11),
        Self(12),
        Self(13),
        Self(14),
        Self(15),
        Self(16),
        Self(17),
        Self(18),
        Self(19),
        Self(20),
        Self(21),
        Self(22),
        Self(23),
        Self(24),
        Self(25),
        Self(26),
        Self(27),
        Self(28),
        Self(29),
        Self(30),
        Self(31),
        Self(32),
        Self(33),
        Self(34),
        Self(35),
        Self(36),
        Self(37),
        Self(38),
        Self(39),
        Self(40),
        Self(41),
        Self(42),
        Self(43),
        Self(44),
        Self(45),
        Self(46),
        Self(47),
        Self(48),
        Self(49),
        Self(50),
        Self(51),
        Self(52),
        Self(53),
        Self(54),
        Self(55),
        Self(56),
        Self(57),
        Self(58),
        Self(59),
        Self(60),
        Self(61),
        Self(62),
    ];
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key)
    }
    pub fn index(self) -> usize {
        self.0 as usize
    }
    pub fn key(self) -> &'static str {
        self.definition().key
    }
    /// Read-only codex preview of the same first-acquisition transaction as an offer.
    pub fn initial_item(self, quality: u8) -> EquippedJewelry {
        let quality = self.amulet().map_or(quality.min(4), |a| a.quality);
        EquippedJewelry {
            id: self,
            quality,
            rank: 1,
            value: jewelry_increment(self, quality, None),
        }
    }
    pub fn definition(self) -> &'static JewelryDefinition {
        if self.index() < 23 {
            &JEWELRY[self.index()]
        } else if self.index() < 39 {
            &amulets::AMULET_JEWELRY[self.index() - 23]
        } else if self.index() < 52 {
            &amulets::SPELL_AMULET_JEWELRY[self.index() - 39]
        } else {
            &amulets::WARRIOR_SPELL_AMULET_JEWELRY[self.index() - 52]
        }
    }
    pub fn amulet(self) -> Option<&'static AmuletDefinition> {
        if self.index() >= 39 {
            Some(&amulets::SPELL_AMULET_BASE)
        } else {
            self.index().checked_sub(23).and_then(|i| AMULETS.get(i))
        }
    }
    /// Stable IDs 39..51 are the original thirteen Mage spell necklaces.
    pub fn spell_amulet(self) -> Option<&'static SpellAmuletDefinition> {
        if self.index() >= 52 {
            amulets::WARRIOR_SPELL_AMULETS.get(self.index() - 52)
        } else {
            self.index()
                .checked_sub(39)
                .and_then(|i| SPELL_AMULETS.get(i))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JewelryDefinition {
    pub key: &'static str,
    pub name_en: &'static str,
    pub name_zh: &'static str,
    pub icon: &'static str,
    pub kind: JewelryKind,
    pub effect: JewelryEffect,
    pub base_value: f32,
}

pub const JEWELRY: [JewelryDefinition; 23] = [
    JewelryDefinition {
        key: "accuria",
        name_en: "Band of Accuria",
        name_zh: "阿库里亚之戒",
        icon: "INV_Jewelry_Ring_15",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::Damage,
        base_value: 0.17,
    },
    JewelryDefinition {
        key: "quick_strike",
        name_en: "Quick Strike Ring",
        name_zh: "迅击戒指",
        icon: "INV_Jewelry_Ring_07",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::CooldownHaste,
        base_value: 0.09,
    },
    JewelryDefinition {
        key: "dark_iron",
        name_en: "Heavy Dark Iron Ring",
        name_zh: "沉重的黑铁戒指",
        icon: "INV_Jewelry_Ring_14",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::MaxHealth,
        base_value: 0.2,
    },
    JewelryDefinition {
        key: "dragonslayer",
        name_en: "Master Dragonslayer's Ring",
        name_zh: "屠龙大师之戒",
        icon: "INV_Jewelry_Ring_41",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::CritChance,
        base_value: 0.04,
    },
    JewelryDefinition {
        key: "archimtiros",
        name_en: "Archimtiros' Ring of Reckoning",
        name_zh: "阿尔基姆提罗斯的审判之戒",
        icon: "INV_Jewelry_Ring_40",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::ReductionAndHealth,
        base_value: 0.035,
    },
    JewelryDefinition {
        key: "devoured",
        name_en: "Ring of the Devoured",
        name_zh: "吞噬者之戒",
        icon: "INV_Jewelry_Ring_AhnQiraj_05",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::Regeneration,
        base_value: 1.5,
    },
    JewelryDefinition {
        key: "spell_power",
        name_en: "Ring of Spell Power",
        name_zh: "法术能量戒指",
        icon: "INV_Jewelry_Ring_38",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::Area,
        base_value: 0.14,
    },
    JewelryDefinition {
        key: "seal_damned",
        name_en: "Seal of the Damned",
        name_zh: "诅咒者的徽记",
        icon: "INV_Jewelry_Ring_51Naxxramas",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::DotHaste,
        base_value: 0.1,
    },
    JewelryDefinition {
        key: "blooddrinker",
        name_en: "Blooddrinker's Band",
        name_zh: "饮血者指环",
        icon: "INV_Jewelry_Ring_49Naxxramas",
        kind: JewelryKind::Ring,
        effect: JewelryEffect::Lifesteal,
        base_value: 0.01,
    },
    JewelryDefinition {
        key: "earthstrike",
        name_en: "Earthstrike",
        name_zh: "大地之击",
        icon: "Spell_Nature_AbolishMagic",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::Damage,
        base_value: 0.13,
    },
    JewelryDefinition {
        key: "tep",
        name_en: "Talisman of Ephemeral Power",
        name_zh: "短暂能量护符",
        icon: "INV_Misc_StoneTablet_11",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::CooldownHaste,
        base_value: 0.07,
    },
    JewelryDefinition {
        key: "lifegiving",
        name_en: "Lifegiving Gem",
        name_zh: "生命宝石",
        icon: "INV_Misc_Gem_Pearl_05",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::MaxHealth,
        base_value: 0.16,
    },
    JewelryDefinition {
        key: "hoj",
        name_en: "Hand of Justice",
        name_zh: "正义之手",
        icon: "INV_Jewelry_Talisman_01",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::DoubleCast,
        base_value: 0.06,
    },
    JewelryDefinition {
        key: "blackhand",
        name_en: "Blackhand's Breadth",
        name_zh: "黑手的宽容",
        icon: "INV_Misc_ArmorKit_09",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::CritDamage,
        base_value: 0.195,
    },
    JewelryDefinition {
        key: "carrot",
        name_en: "Carrot on a Stick",
        name_zh: "棍子上的胡萝卜",
        icon: "INV_Misc_Food_54",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::MovementSpeed,
        base_value: 0.08,
    },
    JewelryDefinition {
        key: "remote",
        name_en: "Gnomish Universal Remote",
        name_zh: "侏儒万能遥控器",
        icon: "INV_Misc_PocketWatch_01",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::PickupRange,
        base_value: 0.35,
    },
    JewelryDefinition {
        key: "insignia",
        name_en: "Insignia of the Horde",
        name_zh: "部落徽记",
        icon: "INV_Jewelry_TrinketPVP_02",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::Experience,
        base_value: 0.12,
    },
    JewelryDefinition {
        key: "eldre_thalas",
        name_en: "Royal Seal of Eldre'Thalas",
        name_zh: "艾德雷斯皇家徽记",
        icon: "INV_Jewelry_Talisman_10",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::Gold,
        base_value: 0.25,
    },
    JewelryDefinition {
        key: "chosen",
        name_en: "Mark of the Chosen",
        name_zh: "天选者印记",
        icon: "INV_Jewelry_Talisman_08",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::Luck,
        base_value: 0.15,
    },
    JewelryDefinition {
        key: "onyxia_blood",
        name_en: "Onyxia Blood Talisman",
        name_zh: "奥妮克希亚之血护符",
        icon: "Spell_Shadow_LifeDrain",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::HealOnKill,
        base_value: 2.0,
    },
    JewelryDefinition {
        key: "war_horn",
        name_en: "Horn of the Warchief",
        name_zh: "酋长的号角",
        icon: "INV_Misc_Horn_01",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::BuffStrength,
        base_value: 0.15,
    },
    JewelryDefinition {
        key: "soulstone",
        name_en: "Major Soulstone",
        name_zh: "极效灵魂石",
        icon: "INV_Misc_Orb_04",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::Revivals,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "star_of_mystaria",
        name_en: "Star of Mystaria",
        name_zh: "迷斯塔利亚之星",
        icon: "INV_Enchant_EssenceMagicLarge",
        kind: JewelryKind::Trinket,
        effect: JewelryEffect::HealthAndReduction,
        base_value: 0.1666667,
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EquippedJewelry {
    pub id: JewelryId,
    /// Highest quality received, 0=common through 4=legendary.
    pub quality: u8,
    pub rank: u32,
    /// Source accumulated effect value, not an inferred tooltip percentage.
    pub value: f32,
}

/// Additive contributions to the source's global stat accumulators. Recompute
/// from equipped records; never apply these repeatedly to already-derived stats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EquipmentBonuses {
    pub damage: f32,
    pub cooldown_haste: f32,
    pub max_health: f32,
    pub crit_chance: f32,
    pub crit_damage: f32,
    pub damage_reduction: f32,
    pub regeneration: f32,
    pub area: f32,
    pub double_cast: f32,
    pub movement_speed: f32,
    pub pickup_multiplier: f32,
    pub experience: f32,
    pub gold: f32,
    pub luck: f32,
    pub heal_on_kill: f32,
    pub buff_strength: f32,
    pub lifesteal: f32,
    pub dot_haste: f32,
    pub melee_reflect: f32,
    pub extra_targets: u32,
}
impl Default for EquipmentBonuses {
    fn default() -> Self {
        Self {
            damage: 0.,
            cooldown_haste: 0.,
            max_health: 0.,
            crit_chance: 0.,
            crit_damage: 0.,
            damage_reduction: 0.,
            regeneration: 0.,
            area: 0.,
            double_cast: 0.,
            movement_speed: 0.,
            pickup_multiplier: 1.,
            experience: 0.,
            gold: 0.,
            luck: 0.,
            heal_on_kill: 0.,
            buff_strength: 0.,
            lifesteal: 0.,
            dot_haste: 0.,
            melee_reflect: 0.,
            extra_targets: 0,
        }
    }
}
impl EquipmentBonuses {
    pub fn combined(self, other: Self) -> Self {
        Self {
            damage: self.damage + other.damage,
            cooldown_haste: self.cooldown_haste + other.cooldown_haste,
            max_health: self.max_health + other.max_health,
            crit_chance: self.crit_chance + other.crit_chance,
            crit_damage: self.crit_damage + other.crit_damage,
            damage_reduction: self.damage_reduction + other.damage_reduction,
            regeneration: self.regeneration + other.regeneration,
            area: self.area + other.area,
            double_cast: self.double_cast + other.double_cast,
            movement_speed: self.movement_speed + other.movement_speed,
            pickup_multiplier: self.pickup_multiplier * other.pickup_multiplier,
            experience: self.experience + other.experience,
            gold: self.gold + other.gold,
            luck: self.luck + other.luck,
            heal_on_kill: self.heal_on_kill + other.heal_on_kill,
            buff_strength: self.buff_strength + other.buff_strength,
            lifesteal: self.lifesteal + other.lifesteal,
            dot_haste: (self.dot_haste + other.dot_haste).min(0.4),
            melee_reflect: self.melee_reflect + other.melee_reflect,
            extra_targets: self.extra_targets.saturating_add(other.extra_targets),
        }
    }
    pub fn cooldown_multiplier(self) -> f32 {
        1.0 / (1.0 + self.cooldown_haste)
    }
    pub fn movement_multiplier(self) -> f32 {
        (1.0 + self.movement_speed).min(2.2)
    }
    fn add(&mut self, item: EquippedJewelry) {
        use JewelryEffect::*;
        let v = item.value;
        match item.id.definition().effect {
            Damage => self.damage += v,
            CooldownHaste => self.cooldown_haste += v,
            MaxHealth => self.max_health += v,
            CritChance => self.crit_chance += v,
            CritDamage => self.crit_damage += v,
            ReductionAndHealth => {
                self.damage_reduction += v.min(3.0 * item.id.definition().base_value);
                self.max_health += v * 4.0;
            }
            HealthAndReduction => {
                self.max_health += v;
                self.damage_reduction += (v * 0.16).min(0.12);
            }
            Regeneration => self.regeneration += v,
            Area => self.area += v,
            DoubleCast => self.double_cast += v,
            MovementSpeed => self.movement_speed += v,
            PickupRange => self.pickup_multiplier *= 1.0 + v,
            Experience => self.experience += v,
            Gold => self.gold += v,
            Luck => self.luck += v,
            HealOnKill => self.heal_on_kill += v,
            Revivals => {}
            BuffStrength => self.buff_strength += v,
            Lifesteal => self.lifesteal += v,
            DotHaste => self.dot_haste = (self.dot_haste + v).min(0.4),
            Amulet => self.add_amulet(item),
        }
    }
}

/// Source caps; health effects have a soft curve rather than a hard cap.
fn effect_cap(def: &JewelryDefinition) -> f32 {
    use JewelryEffect::*;
    match def.effect {
        DoubleCast => 0.6,
        Regeneration | HealOnKill | Lifesteal => def.base_value * 3.0,
        MovementSpeed | PickupRange | Experience | Gold | Luck | BuffStrength => {
            def.base_value * 5.0
        }
        DotHaste => def.base_value * 4.0,
        Revivals => 2.0,
        _ => f32::INFINITY,
    }
}

/// Exact source jewelry value helper. `current` is the equipped item before
/// this choice, and new acquisitions receive the source's 1.5 multiplier.
pub fn jewelry_increment(id: JewelryId, quality: u8, current: Option<EquippedJewelry>) -> f32 {
    use JewelryEffect::*;
    let def = id.definition();
    if def.kind == JewelryKind::Amulet {
        return amulet_rank_scale(id, current.map_or(1, |i| i.rank.saturating_add(1)))
            - current.map_or(0.0, |i| i.value);
    }
    if def.effect == Revivals {
        return if quality >= 3 { 2.0 } else { 1.0 };
    }
    let value = current.map_or(0.0, |i| i.value);
    let rank = current.map_or(0, |i| i.rank);
    let scale = [1.0, 1.4, 1.8, 2.4, 3.2][quality.min(4) as usize];
    let raw = def.base_value * scale * if current.is_some() { 1.0 } else { 1.5 };
    let cap = effect_cap(def);
    let remaining = (cap - value).max(0.0);
    match def.effect {
        Damage | CooldownHaste | CritChance | CritDamage | Area | DoubleCast => {
            (raw / (1.0 + 0.08 * rank as f32)).min(remaining)
        }
        MaxHealth | ReductionAndHealth | HealthAndReduction => {
            let threshold = 3.0 * def.base_value;
            let step = raw * 0.0625;
            let mut next = value;
            for _ in 0..16 {
                let factor = if next <= threshold {
                    1.0 - 0.75 * next / threshold
                } else {
                    0.25 * (threshold / next).powi(2)
                };
                next += step * factor;
            }
            next - value
        }
        _ => (raw * remaining / cap).min(remaining),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquipmentSource {
    Cache,
    Elite,
    Guardian,
}

/// Original quality draw, shared by spell and jewelry offers. Guardian rewards
/// add .25 to the luck argument; bought caches add zero (VA 0x14597484e).
pub fn quality_weights(level: u32, luck: f32, source_bonus: f32) -> [f32; 5] {
    let x = (1.0 + luck + (level as f32 * 0.01).min(0.3) + source_bonus).max(0.0);
    [60.0, 25.0 * x, 10.0 * x * x, 4.0 * x * x * x, x * x * x * x]
}
pub fn quality_from_roll(weights: [f32; 5], unit_roll: f32) -> u8 {
    let mut r = unit_roll.clamp(0.0, 1.0 - f32::EPSILON) * weights.iter().sum::<f32>();
    for (i, w) in weights.into_iter().enumerate() {
        if r < w {
            return i as u8;
        }
        r -= w;
    }
    4
}
pub fn next_cache_cost(cost: u32) -> u32 {
    (cost as f32 * 1.3 + 5.0) as u32
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentChoice {
    pub id: JewelryId,
    pub quality: u8,
    pub previous: Option<EquippedJewelry>,
    pub increment: f32,
    pub result: EquippedJewelry,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentOffer {
    pub revision: u64,
    pub source: EquipmentSource,
    pub choices: Vec<EquipmentChoice>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EquipmentCandidate {
    pub id: JewelryId,
    pub weight: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquipmentContext {
    pub has_periodic_damage: bool,
    pub has_buffs: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentSnapshot {
    pub items: Vec<EquippedJewelry>,
    pub revivals: u8,
    pub offer: Option<EquipmentOffer>,
    pub bonuses: EquipmentBonuses,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquipmentError {
    PendingOffer,
    NoOffer,
    StaleRevision,
    InvalidChoice,
    Ineligible,
    NoChoices,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EquipmentState {
    items: Vec<EquippedJewelry>,
    revivals: u8,
    offer: Option<EquipmentOffer>,
    revision: u64,
}
impl EquipmentState {
    pub fn fingerprint(&self) -> u64 {
        let mut h = 0xcbf29ce484222325_u64;
        let mut add = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x100000001b3);
        };
        add(self.revision);
        add(self.revivals as u64);
        add(self.items.len() as u64);
        for i in &self.items {
            add(i.id.index() as u64);
            add(i.quality as u64);
            add(i.rank as u64);
            add(i.value.to_bits() as u64);
        }
        if let Some(o) = &self.offer {
            add(1);
            add(o.revision);
            add(o.source as u64);
            add(o.choices.len() as u64);
            for c in &o.choices {
                add(c.id.index() as u64);
                add(c.quality as u64);
                add(c.increment.to_bits() as u64);
                add(c.result.value.to_bits() as u64);
                add(c.result.rank as u64);
            }
        } else {
            add(0);
        }
        h
    }
    pub fn item(&self, id: JewelryId) -> Option<EquippedJewelry> {
        self.items.iter().copied().find(|i| i.id == id)
    }
    pub fn items(&self) -> &[EquippedJewelry] {
        &self.items
    }
    pub fn amulet(&self) -> Option<EquippedJewelry> {
        self.items.iter().copied().find(|i| i.id.amulet().is_some())
    }
    pub fn spell_bonuses(&self, skill: crate::SkillId) -> SpellAmuletBonuses {
        self.amulet()
            .map_or_else(SpellAmuletBonuses::default, |item| {
                spell_amulet_bonuses(item, skill)
            })
    }
    pub fn revivals(&self) -> u8 {
        self.revivals
    }
    pub fn offer(&self) -> Option<&EquipmentOffer> {
        self.offer.as_ref()
    }
    pub fn bonuses(&self) -> EquipmentBonuses {
        let mut bonuses = EquipmentBonuses::default();
        for item in &self.items {
            bonuses.add(*item);
        }
        bonuses
    }
    pub fn snapshot(&self) -> EquipmentSnapshot {
        EquipmentSnapshot {
            items: self.items.clone(),
            revivals: self.revivals,
            offer: self.offer.clone(),
            bonuses: self.bonuses(),
        }
    }
    pub fn reset(&mut self) {
        self.items.clear();
        self.revivals = 0;
        self.offer = None;
        self.revision = self.revision.wrapping_add(1);
    }
    /// Atomically retires a frozen offer without selecting an item.
    pub fn dismiss_offer(&mut self, revision: u64) -> Result<EquipmentSource, EquipmentError> {
        let offer = self.offer.as_ref().ok_or(EquipmentError::NoOffer)?;
        if offer.revision != revision {
            return Err(EquipmentError::StaleRevision);
        }
        let source = offer.source;
        self.offer = None;
        self.revision = self.revision.wrapping_add(1);
        Ok(source)
    }
    pub fn consume_revival(&mut self) -> bool {
        if self.revivals == 0 {
            return false;
        }
        self.revivals -= 1;
        true
    }
    fn eligible(&self, id: JewelryId) -> bool {
        let def = id.definition();
        if def.kind == JewelryKind::Amulet {
            return true;
        }
        if def.effect == JewelryEffect::Revivals && self.revivals >= 2 {
            return false;
        }
        if let Some(item) = self.item(id) {
            return def.effect == JewelryEffect::Revivals || item.value < effect_cap(def) * 0.9;
        }
        self.items
            .iter()
            .filter(|i| i.id.definition().kind == def.kind)
            .count()
            < 2
    }
    pub fn candidates(&self, context: EquipmentContext) -> Vec<EquipmentCandidate> {
        JewelryId::ALL
            .into_iter()
            .take(23)
            .filter(|&id| {
                self.eligible(id)
                    && match id.definition().effect {
                        JewelryEffect::DotHaste => context.has_periodic_damage,
                        JewelryEffect::BuffStrength => context.has_buffs,
                        _ => true,
                    }
            })
            .map(|id| EquipmentCandidate {
                id,
                weight: if self.item(id).is_some() { 2.0 } else { 0.5 },
            })
            .collect()
    }
    /// Receives at most three unique draws from Simulation's authoritative RNG.
    /// No random work is repeated when showing or committing the frozen offer.
    pub fn open_offer(
        &mut self,
        source: EquipmentSource,
        picks: &[(JewelryId, u8)],
    ) -> Result<&EquipmentOffer, EquipmentError> {
        if self.offer.is_some() {
            return Err(EquipmentError::PendingOffer);
        }
        let mut choices = Vec::new();
        for &(id, quality) in picks.iter().take(3) {
            if quality > 4
                || !self.eligible(id)
                || choices.iter().any(|c: &EquipmentChoice| c.id == id)
            {
                continue;
            }
            let previous = self.item(id);
            if let Some(def) = id.amulet() {
                let previous = self.amulet();
                let rank = previous
                    .filter(|i| i.id == id)
                    .map_or(1, |i| i.rank.saturating_add(1));
                let value = amulet_rank_scale(id, rank);
                choices.push(EquipmentChoice {
                    id,
                    quality: def.quality,
                    previous,
                    increment: value - previous.filter(|i| i.id == id).map_or(0.0, |i| i.value),
                    result: EquippedJewelry {
                        id,
                        quality: def.quality,
                        rank,
                        value,
                    },
                });
                continue;
            }
            let mut increment = jewelry_increment(id, quality, previous);
            if id.definition().effect == JewelryEffect::Revivals {
                increment = increment.min((2 - self.revivals) as f32);
            }
            if increment <= 0.0 {
                continue;
            }
            let result = EquippedJewelry {
                id,
                quality: quality.max(previous.map_or(0, |i| i.quality)),
                rank: previous.map_or(1, |i| i.rank.saturating_add(1)),
                value: previous.map_or(0.0, |i| i.value) + increment,
            };
            choices.push(EquipmentChoice {
                id,
                quality,
                previous,
                increment,
                result,
            });
        }
        if choices.is_empty() {
            return Err(EquipmentError::NoChoices);
        }
        self.revision = self.revision.wrapping_add(1);
        self.offer = Some(EquipmentOffer {
            revision: self.revision,
            source,
            choices,
        });
        Ok(self.offer.as_ref().expect("created offer"))
    }
    pub fn choose(
        &mut self,
        index: usize,
        revision: u64,
    ) -> Result<EquipmentChoice, EquipmentError> {
        let offer = self.offer.as_ref().ok_or(EquipmentError::NoOffer)?;
        if offer.revision != revision {
            return Err(EquipmentError::StaleRevision);
        }
        let choice = offer
            .choices
            .get(index)
            .ok_or(EquipmentError::InvalidChoice)?
            .clone();
        let previous = if choice.id.amulet().is_some() {
            self.amulet()
        } else {
            self.item(choice.id)
        };
        if !self.eligible(choice.id) || previous != choice.previous {
            return Err(EquipmentError::Ineligible);
        }
        if choice.id.amulet().is_some() {
            self.items.retain(|i| i.id.amulet().is_none());
        }
        if let Some(item) = self.items.iter_mut().find(|i| i.id == choice.id) {
            *item = choice.result;
        } else {
            self.items.push(choice.result);
        }
        if choice.id.definition().effect == JewelryEffect::Revivals {
            self.revivals += choice.increment as u8;
        }
        self.offer = None;
        Ok(choice)
    }
}

/// Original VA145981eda..f76: shared paid rerolls multiply the price by three.
pub fn paid_reroll_cost(count: u32) -> u32 {
    100_u32.saturating_mul(3_u32.saturating_pow(count))
}
/// Original VA14597e5a4..b5: UI quote is a quarter of the current paid-cache cost.
pub fn skip_base_gold(cache_cost: u32) -> u32 {
    (cache_cost / 4).max(10)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(key: &str) -> JewelryId {
        JewelryId::from_key(key).unwrap()
    }
    fn equip(state: &mut EquipmentState, key: &str, quality: u8) {
        let revision = state
            .open_offer(EquipmentSource::Cache, &[(id(key), quality)])
            .unwrap()
            .revision;
        state.choose(0, revision).unwrap();
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.00001, "{a} != {b}");
    }
    #[test]
    fn source_damage_and_haste_are_different_accumulators() {
        let mut s = EquipmentState::default();
        equip(&mut s, "accuria", 0);
        equip(&mut s, "quick_strike", 0);
        near(s.bonuses().damage, 0.255);
        near(s.bonuses().cooldown_multiplier(), 1.0 / 1.135);
        equip(&mut s, "accuria", 1);
        near(
            s.item(id("accuria")).unwrap().value,
            0.255 + 0.17 * 1.4 / 1.08,
        );
    }
    #[test]
    fn source_health_curve_has_sixteen_substeps_and_no_hard_rank_cap() {
        let increment = jewelry_increment(id("dark_iron"), 0, None);
        let expected = 0.8 * (1.0 - (1.0_f32 - 0.75 * 0.3 / (16.0 * 0.6)).powi(16));
        near(increment, expected);
        assert!(increment < 0.3 && increment > 0.2);
        let mut s = EquipmentState::default();
        for _ in 0..20 {
            equip(&mut s, "dark_iron", 4);
        }
        assert_eq!(s.item(id("dark_iron")).unwrap().rank, 20);
        assert!(s.item(id("dark_iron")).unwrap().value > 0.6);
    }
    #[test]
    fn two_slots_per_kind_with_existing_upgrades_kept() {
        let mut s = EquipmentState::default();
        equip(&mut s, "accuria", 0);
        equip(&mut s, "quick_strike", 0);
        assert_eq!(
            s.open_offer(EquipmentSource::Elite, &[(id("dark_iron"), 0)]),
            Err(EquipmentError::NoChoices)
        );
        equip(&mut s, "accuria", 0);
        equip(&mut s, "earthstrike", 0);
        equip(&mut s, "tep", 0);
        assert_eq!(s.items().len(), 4);
        assert!(s
            .candidates(EquipmentContext::default())
            .iter()
            .all(|c| s.item(c.id).is_some()));
    }
    #[test]
    fn frozen_transaction_rejects_stale_invalid_double_and_restart_offers() {
        let mut s = EquipmentState::default();
        let offer = s
            .open_offer(EquipmentSource::Cache, &[(id("accuria"), 2)])
            .unwrap()
            .clone();
        let unchanged = s.clone();
        assert_eq!(
            s.choose(0, offer.revision + 1),
            Err(EquipmentError::StaleRevision)
        );
        assert_eq!(
            s.choose(9, offer.revision),
            Err(EquipmentError::InvalidChoice)
        );
        assert_eq!(s, unchanged);
        let chosen = s.choose(0, offer.revision).unwrap();
        assert_eq!(chosen, offer.choices[0]);
        assert_eq!(s.choose(0, offer.revision), Err(EquipmentError::NoOffer));
        s.reset();
        assert!(s.items().is_empty());
        assert_eq!(s.bonuses(), EquipmentBonuses::default());
        let next = s
            .open_offer(EquipmentSource::Elite, &[(id("accuria"), 2)])
            .unwrap()
            .revision;
        assert_ne!(next, offer.revision);
        assert_eq!(
            s.choose(0, offer.revision),
            Err(EquipmentError::StaleRevision)
        );
    }
    #[test]
    fn revival_capacity_refill_and_context_filters_match_source() {
        let mut s = EquipmentState::default();
        equip(&mut s, "soulstone", 4);
        assert_eq!(s.revivals(), 2);
        assert!(!s.eligible(id("soulstone")));
        assert!(s.consume_revival());
        equip(&mut s, "soulstone", 3);
        assert_eq!(s.revivals(), 2);
        let blank = EquipmentState::default();
        assert!(!blank
            .candidates(EquipmentContext::default())
            .iter()
            .any(|c| c.id == id("seal_damned") || c.id == id("war_horn")));
        assert_eq!(
            blank
                .candidates(EquipmentContext {
                    has_periodic_damage: true,
                    has_buffs: true
                })
                .len(),
            23
        );
    }
    #[test]
    fn capped_effects_diminish_and_paired_stats_recompute() {
        let mut s = EquipmentState::default();
        equip(&mut s, "archimtiros", 4);
        equip(&mut s, "remote", 4);
        let item = s.item(id("archimtiros")).unwrap();
        near(s.bonuses().max_health, item.value * 4.0);
        near(s.bonuses().damage_reduction, item.value.min(0.105));
        let remote = s.item(id("remote")).unwrap();
        near(s.bonuses().pickup_multiplier, 1.0 + remote.value);
        let delta = jewelry_increment(remote.id, 4, Some(remote));
        assert!(delta < remote.value);
    }
    #[test]
    fn all_sixteen_amulets_have_source_records_and_replace_one_neck_slot() {
        let mut state = EquipmentState::default();
        equip(&mut state, "accuria", 0);
        equip(&mut state, "quick_strike", 0);
        equip(&mut state, "earthstrike", 0);
        equip(&mut state, "tep", 0);
        for id in JewelryId::ALL.into_iter().skip(23).take(16) {
            let def = id.amulet().unwrap();
            equip(&mut state, id.key(), def.quality);
            assert_eq!(state.items().len(), 5);
            assert_eq!(state.amulet().unwrap().id, id);
            assert_eq!(state.amulet().unwrap().rank, 1);
            assert!(!amulet_description(state.amulet().unwrap()).is_empty());
        }
    }
    #[test]
    fn amulet_rank_scale_is_tier_specific_and_never_compounds_old_bonuses() {
        let mut state = EquipmentState::default();
        equip(&mut state, "mark_of_fordring", 0);
        near(state.bonuses().damage, 0.15);
        equip(&mut state, "mark_of_fordring", 0);
        near(state.bonuses().damage, 0.15 * 1.6);
        equip(&mut state, "steadfast_might", 2);
        near(state.bonuses().damage, 0.0);
        near(state.bonuses().melee_reflect, 1.0);
        near(state.bonuses().max_health, 0.15);
        equip(&mut state, "steadfast_might", 2);
        near(state.bonuses().melee_reflect, 1.35);
        near(state.bonuses().damage_reduction, 0.135);
        let bonus = state.bonuses();
        assert_eq!(bonus, state.bonuses());
        near(amulet_rank_scale(id("fire_lord"), 2), 1.25);
    }
    #[test]
    fn class_spell_necklaces_append_stable_ids_and_use_original_tier_four_curve() {
        assert_eq!(id("fire_lord").index(), 38);
        assert_eq!(id("legendary:fireball").index(), 39);
        assert_eq!(id("legendary:polymorph").index(), 51);
        assert_eq!(id("legendary:cleave").index(), 52);
        assert_eq!(id("legendary:bloodrage").index(), 62);
        let mut skills = Vec::new();
        for id in JewelryId::ALL.into_iter().skip(39) {
            let def = id.spell_amulet().unwrap();
            assert!(!skills.contains(&def.skill));
            skills.push(def.skill);
            assert_eq!(id.amulet().unwrap().quality, 4);
            assert_eq!(id.amulet().unwrap().scaling_tier, 4);
            near(amulet_rank_scale(id, 2), 1.2);
            assert_eq!(id.initial_item(0).quality, 4);
            assert_eq!(id.initial_item(4).value, 1.0);
            assert!(amulet_description(id.initial_item(4)).len() >= 3);
        }
        assert_eq!(skills.len(), crate::SkillId::ALL.len());
    }
    #[test]
    fn spell_modifiers_are_filtered_rank_scaled_capped_and_removed_when_replaced() {
        let mut s = EquipmentState::default();
        equip(&mut s, "legendary:ice_barrier", 4);
        let b = s.spell_bonuses(crate::SkillId::IceBarrier);
        near(b.damage, 0.6);
        near(b.cooldown_reduction, 0.35);
        near(b.buff_strength, 1.0);
        assert_eq!(
            s.spell_bonuses(crate::SkillId::Fireball),
            SpellAmuletBonuses::default()
        );
        assert_eq!(s.bonuses().damage, 0.0);
        for _ in 0..30 {
            equip(&mut s, "legendary:ice_barrier", 4);
        }
        near(
            s.spell_bonuses(crate::SkillId::IceBarrier)
                .cooldown_reduction,
            0.5,
        );
        equip(&mut s, "legendary:arcane_missiles", 4);
        assert_eq!(
            s.spell_bonuses(crate::SkillId::ArcaneMissiles)
                .extra_targets,
            4
        );
        equip(&mut s, "legendary:arcane_missiles", 4);
        assert_eq!(
            s.spell_bonuses(crate::SkillId::ArcaneMissiles)
                .extra_targets,
            4
        );
        equip(&mut s, "legendary:arcane_missiles", 4);
        assert_eq!(
            s.spell_bonuses(crate::SkillId::ArcaneMissiles)
                .extra_targets,
            5
        );
        equip(&mut s, "mark_of_fordring", 0);
        assert_eq!(
            s.spell_bonuses(crate::SkillId::ArcaneMissiles),
            SpellAmuletBonuses::default()
        );
    }
    #[test]
    fn read_only_initial_item_matches_real_offer_for_every_catalog_item_and_quality() {
        for id in JewelryId::ALL {
            for quality in 0..=4 {
                let mut s = EquipmentState::default();
                let offered = s
                    .open_offer(EquipmentSource::Cache, &[(id, quality)])
                    .unwrap()
                    .choices[0]
                    .result;
                assert_eq!(id.initial_item(quality), offered);
            }
        }
    }
    #[test]
    fn amulet_replacement_has_frozen_previous_and_stale_guard() {
        let mut state = EquipmentState::default();
        equip(&mut state, "talvash", 0);
        let old = state.amulet();
        let offer = state
            .open_offer(EquipmentSource::Guardian, &[(id("steadfast_might"), 2)])
            .unwrap()
            .clone();
        assert_eq!(offer.choices[0].previous, old);
        assert_eq!(
            state.choose(0, offer.revision + 1),
            Err(EquipmentError::StaleRevision)
        );
        assert_eq!(state.amulet(), old);
        state.choose(0, offer.revision).unwrap();
        assert_eq!(state.items().len(), 1);
        assert_eq!(state.bonuses().cooldown_haste, 0.0);
        assert_eq!(state.amulet().unwrap().id, id("steadfast_might"));
        assert_eq!(
            state.choose(0, offer.revision),
            Err(EquipmentError::NoOffer)
        );
    }
}
