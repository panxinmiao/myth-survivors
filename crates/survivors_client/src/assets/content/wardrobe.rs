//! Game-selected starter appearance and source weapon facts.
/// Pinned benilla creature_anim/select.rs swing_anim_main, applied to the
/// original Survivors weapon subclass for the requested visible display.
pub fn class_attack_animation(class_id: u8, display_id: u32) -> u16 {
    let weapon = (0..6)
        .filter_map(|q| super::model::class_outfits::class_weapon(class_id, 0, q))
        .find(|weapon| weapon.display_id == display_id)
        .or_else(|| super::model::class_outfits::class_weapon(class_id, 0, 0));
    match weapon
        .filter(|weapon| weapon.item_class == 2)
        .map(|weapon| weapon.subclass)
    {
        Some(0 | 4 | 7 | 11 | 14) => 17,
        Some(1 | 5 | 8 | 12) => 18,
        Some(6 | 10 | 17 | 20) => 19,
        Some(15) => 85,
        _ => 16,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MageAppearanceRequest {
    /// Head, shoulder, chest, waist, legs, feet, wrist, hands, mainhand, offhand.
    /// Zero remains unequipped in core; source tier-zero art supplies the
    /// character's cosmetic starting outfit without granting gameplay items.
    pub display_ids: [u32; 10],
    /// A mage casts with the staff stowed at source attachment30. A character
    /// preview may explicitly request the drawn staff at attachment1.
    pub weapon_sheathed: bool,
    /// Cosmetic visibility only. Hidden head gear neither attaches its model nor
    /// applies HelmetGeosetVisData masks; the equipped display remains recorded.
    pub show_helmet: bool,
}

impl MageAppearanceRequest {
    /// The historical neutral Human female fixture, without an independent identity type.
    pub fn canonical(self) -> menilla_assets::CharacterAppearanceRequest {
        menilla_assets::CharacterAppearanceRequest {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            display_ids: self.display_ids,
            weapon_sheathed: self.weapon_sheathed,
            show_helmet: self.show_helmet,
        }
    }
}
