//! Game-selected starter appearance and source weapon facts.
/// Select the Game's visible weapon, then use the shared source swing selector.
pub fn class_attack_animation(class_id: u8, display_id: u32) -> u16 {
    let weapon = (0..6)
        .filter_map(|q| super::model::class_outfits::class_weapon(class_id, 0, q))
        .find(|weapon| weapon.display_id == display_id)
        .or_else(|| super::model::class_outfits::class_weapon(class_id, 0, 0));
    menilla_assets::source_creature_animation::select::swing_anim_main(weapon.and_then(|weapon| {
        Some((
            u8::try_from(weapon.item_class).ok()?,
            u8::try_from(weapon.subclass).ok()?,
        ))
    }))
}
