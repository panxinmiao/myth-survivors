//! Original WoW paper doll. Host snapshots supply items; FrameXML owns the frame.
use super::*;
use benilla_ui::script::{InvSlotView, InventorySlots, ItemSpellLine, ItemTemplateView};

impl WowUi {
    pub fn take_panel_request(&mut self) -> Option<String> {
        match self.backend.script.eval::<Option<String>>("local request=MythSurvivorsPanelRequest; MythSurvivorsPanelRequest=nil; return request") {
            Ok(value)=>value,
            Err(error)=>{self.backend.errors.push(error.to_string());None}
        }
    }
    pub fn character_rect(&self) -> Option<egui::Rect> {
        self.backend.character_rect
    }
    pub fn character_facing(&self) -> f32 {
        self.backend.script.model_pane_facing("CharacterModelFrame")
    }
    pub fn toggle_character(&mut self) {
        if let Err(e) = self.backend.script.hosted(&mut self.backend.host, |s| {
            s.run("ToggleCharacter('PaperDollFrame')")
        }) {
            self.backend.errors.push(e.to_string());
        }
        self.backend.script.resolve();
        self.rebuild();
    }
    pub(super) fn sync_character(&mut self, state: &Snapshot) {
        let mut slots: InventorySlots = Default::default();
        for id in state.gear.equipped.iter().flatten() {
            let def = id.definition();
            let slot = def.inventory_slot as usize + 1;
            let name = id.display_name_zh();
            let warrior = id.class_id() == survivors_core::ClassId::Warrior;
            let weapon = id.slot_index().checked_sub(8).and_then(|hand| {
                crate::assets::content::class_weapon(id.class_id().raw(), hand, id.quality())
            });
            let inventory_type = if let Some(weapon) = weapon {
                weapon.inventory_type
            } else if !matches!(id.class_id().raw(), 5 | 8 | 9) && id.slot_index() == 2 {
                5
            } else {
                gear_inventory_type(id.slot_index())
            };
            let quality = gear_quality(id.quality());
            let icon = self.gear_icons.get(&id.raw()).cloned();
            self.backend.script.set_item_template(
                id.raw(),
                ItemTemplateView {
                    name: name.clone(),
                    quality,
                    inventory_type,
                    class: weapon.map_or(4, |weapon| weapon.item_class),
                    subclass: weapon.map_or(1, |weapon| weapon.subclass),
                    // The extracted Warrior gear rows carry displays and stats,
                    // not Item.dbc subclass IDs. Keep the actual slot/type line
                    // and omit an unproven cloth/staff classification.
                    hide_subclass: weapon.is_none()
                        && id.class_id() != survivors_core::ClassId::Mage,
                    bonding: 1,
                    stackable: 1,
                    icon: icon.clone(),
                    sub_class_display: (weapon.is_none() && !warrior).then(|| {
                        if id.slot_index() >= 8 {
                            "法杖"
                        } else {
                            "布甲"
                        }
                        .into()
                    }),
                    spell_lines: effect_lines(&gear_effect_description(*id)),
                    ..Default::default()
                },
            );
            slots[slot] = Some(InvSlotView {
                item_id: id.raw(),
                name: Some(name.clone()),
                icon,
                count: 1,
                quality: quality as i32,
                inventory_type: Some(inventory_type),
                bonding: 1,
                link: Some(menilla_world::ui::item_link::item_link(
                    id.raw(),
                    &name,
                    quality,
                )),
                equip_slots: vec![slot as u8],
                ..Default::default()
            });
        }
        let mut ring = 11;
        let mut trinket = 13;
        for item in &state.equipment.items {
            let def = item.id.definition();
            let slot = match def.kind {
                survivors_core::JewelryKind::Ring => {
                    let s = ring;
                    ring += 1;
                    s
                }
                survivors_core::JewelryKind::Trinket => {
                    let s = trinket;
                    trinket += 1;
                    s
                }
                _ => 2,
            };
            let item_id = 900000 + item.id.index() as u32;
            let inventory_type = match def.kind {
                survivors_core::JewelryKind::Ring => 11,
                survivors_core::JewelryKind::Trinket => 12,
                _ => 2,
            };
            let icon = Some(format!("Interface\\Icons\\{}", def.icon));
            let quality = u32::from(item.quality.min(4)) + 1;
            self.backend.script.set_item_template(
                item_id,
                ItemTemplateView {
                    name: def.name_zh.into(),
                    quality,
                    inventory_type,
                    class: 4,
                    hide_subclass: true,
                    bonding: 1,
                    stackable: 1,
                    icon: icon.clone(),
                    spell_lines: effect_lines(&crate::ui::equipment_ui::item_description(*item)),
                    ..Default::default()
                },
            );
            slots[slot] = Some(InvSlotView {
                item_id,
                name: Some(def.name_zh.into()),
                icon,
                count: 1,
                quality: quality as i32,
                inventory_type: Some(inventory_type),
                bonding: 1,
                link: Some(menilla_world::ui::item_link::item_link(
                    item_id,
                    def.name_zh,
                    quality,
                )),
                equip_slots: vec![slot as u8],
                ..Default::default()
            });
        }
        if self.inventory != slots {
            self.backend.script.hosted(&mut self.backend.host, |s| {
                s.set_inventory_slots(slots.clone());
                s.fire_event(
                    "UNIT_INVENTORY_CHANGED",
                    vec![ScriptValue::Str("player".into())],
                );
            });
            self.inventory = slots;
        }
        let bonus = state
            .equipment
            .bonuses
            .combined(
                survivors_core::GearProfile::from_snapshot(state.gear.clone())
                    .expect("validated core gear")
                    .bonuses()
                    .stats,
            )
            .combined(
                survivors_core::TalentProfile::from_snapshot(state.talents.profile.clone())
                    .expect("validated talents")
                    .bonuses()
                    .stats,
            )
            .combined(state.racial.stats);
        // Formatting is pure; keep both original Lua writers after every tick.
        // Stock PaperDoll events may overwrite the same widgets between frames.
        let text_key: CharacterStatsKey = (
            survivors_i18n::current_locale(),
            [
                bonus.damage.to_bits(),
                bonus.cooldown_haste.to_bits(),
                bonus.crit_chance.to_bits(),
                bonus.crit_damage.to_bits(),
                bonus.damage_reduction.to_bits(),
                bonus.area.to_bits(),
                bonus.extra_targets,
                bonus.double_cast.to_bits(),
                bonus.movement_speed.to_bits(),
                bonus.regeneration.to_bits(),
                bonus.pickup_multiplier.to_bits(),
                bonus.lifesteal.to_bits(),
                bonus.heal_on_kill.to_bits(),
                bonus.melee_reflect.to_bits(),
                bonus.experience.to_bits(),
                bonus.gold.to_bits(),
                bonus.luck.to_bits(),
                bonus.buff_strength.to_bits(),
                bonus.dot_haste.to_bits(),
                state.hero.level,
                state.hero.max_hp.to_bits(),
                u32::from(state.equipment.revivals),
            ],
        );
        if self
            .character_stats_commands
            .as_ref()
            .is_none_or(|(key, _)| *key != text_key)
        {
            let stats = [
                ("生命值", format!("{:.0}", state.hero.max_hp)),
                (
                    "伤害",
                    format!(
                        "+{:.0}%",
                        (0.03 * state.hero.level.saturating_sub(1) as f32 + bonus.damage) * 100.
                    ),
                ),
                ("急速", format!("+{:.0}%", bonus.cooldown_haste * 100.)),
                ("暴击", format!("{:.1}%", (0.05 + bonus.crit_chance) * 100.)),
                (
                    "暴击伤害",
                    format!("{:.0}%", (2. + bonus.crit_damage) * 100.),
                ),
                (
                    "护甲",
                    format!("{:.0}%", bonus.damage_reduction.min(0.6) * 100.),
                ),
                ("范围", format!("+{:.0}%", bonus.area * 100.)),
                ("目标数", format!("+{}", bonus.extra_targets)),
                ("回响", format!("{:.0}%", bonus.double_cast * 100.)),
                ("速度", format!("+{:.0}%", bonus.movement_speed * 100.)),
                (
                    "回复",
                    format!(
                        "{:.1}",
                        0.8 + 0.08 * state.hero.level.saturating_sub(1) as f32 + bonus.regeneration
                    ),
                ),
                ("拾取", format!("{:.0}码", 9. * bonus.pickup_multiplier)),
            ];
            let args = stats
                .iter()
                .flat_map(|(name, value)| {
                    [
                        serde_json::to_string(name).unwrap(),
                        serde_json::to_string(value).unwrap(),
                    ]
                })
                .collect::<Vec<_>>()
                .join(",");
            let character_command = format!("MythSurvivorsCharacterStats({args})");
            let adventure = [
                ("生命偷取", format!("{:.1}%", bonus.lifesteal * 100.)),
                ("击杀治疗", format!("{:.1}", bonus.heal_on_kill)),
                ("荆棘", format!("{:.0}%", bonus.melee_reflect * 100.)),
                ("生命数", state.equipment.revivals.to_string()),
                ("经验值", format!("+{:.0}%", bonus.experience * 100.)),
                ("金币", format!("+{:.0}%", bonus.gold * 100.)),
                ("幸运", format!("+{:.0}%", bonus.luck * 100.)),
                ("增益强度", format!("+{:.0}%", bonus.buff_strength * 100.)),
                ("持续伤害急速", format!("+{:.0}%", bonus.dot_haste * 100.)),
            ];
            let args = adventure
                .iter()
                .flat_map(|(name, value)| {
                    [
                        serde_json::to_string(name).unwrap(),
                        serde_json::to_string(value).unwrap(),
                    ]
                })
                .collect::<Vec<_>>()
                .join(",");
            let adventure_command = format!("MythSurvivorsAdventureStats({args})");
            self.character_stats_commands =
                Some((text_key, [character_command, adventure_command]));
        }
        let commands = &self
            .character_stats_commands
            .as_ref()
            .expect("character text prepared")
            .1;
        for command in commands {
            if let Err(e) = self
                .backend
                .script
                .hosted(&mut self.backend.host, |script| script.run(command))
            {
                self.backend.errors.push(e.to_string());
            }
        }
    }
}

// WoW inventory type values are not paper-doll slot numbers (e.g. 16 is cloak,
// while the main-hand paper-doll slot is 16 and a two-hand staff has type 17).
fn gear_inventory_type(slot: usize) -> u32 {
    [1, 3, 20, 6, 7, 8, 9, 10, 17][slot]
}
fn gear_quality(tier: u8) -> u32 {
    if tier == 5 {
        4
    } else {
        u32::from(tier.min(4)) + 1
    }
}
fn effect_lines(description: &str) -> Vec<ItemSpellLine> {
    description
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| ItemSpellLine {
            trigger: 1,
            text: line.into(),
            ..Default::default()
        })
        .collect()
}
fn gear_effect_description(id: survivors_core::GearId) -> String {
    id.modifiers()
        .iter()
        .map(|m| {
            let names = [
                "伤害",
                "急速",
                "最大生命值",
                "暴击几率",
                "暴击伤害",
                "移动速度",
                "伤害减免",
                "每秒生命回复",
                "拾取范围",
                "金币获取",
                "法术范围",
                "目标数",
                "回响几率",
            ];
            let value = m.value
                * if matches!(m.tag, 2 | 7 | 11) {
                    1.
                } else {
                    100.
                };
            let value = if (value - value.round()).abs() < 0.0001 {
                format!("{value:.0}")
            } else {
                format!("{value:.2}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            };
            format!(
                "+{value}{} {}",
                if matches!(m.tag, 2 | 7 | 11) { "" } else { "%" },
                names[m.tag as usize]
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the standalone MPQ FrameXML and source UI textures"]
    fn source_character_stat_hover_and_dialog_dismissal() {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs/myth-survivors.mpq")
            });
        let mut ui = WowUi::new(&data, (1600, 900)).unwrap();
        let mut simulation = survivors_core::Simulation::new(42);
        simulation.command(survivors_core::Command::Start).unwrap();
        let state = simulation.snapshot();
        ui.update(&state, 0., (1600, 900));
        for _ in 0..2 {
            ui.toggle_character();
            assert!(ui.backend.script.frame_visible("CharacterFrame"));
            for name in [
                "CharacterStatFrame1",
                "CharacterStatFrame2",
                "CharacterAttackPowerFrame",
            ] {
                let (x, y): (f32, f32) = ui
                    .backend
                    .script
                    .eval(&format!("return {name}:GetCenter()"))
                    .unwrap();
                ui.backend
                    .script
                    .hosted(&mut ui.backend.host, |s| s.mouse_move(x, y));
                ui.update(&state, 0., (1600, 900));
                assert!(
                    !ui.backend.script.frame_visible("ScriptErrors"),
                    "{name}: {:?}",
                    ui.backend.errors
                );
                assert!(ui.backend.script.frame_visible("GameTooltip"), "{name}");
                assert!(ui.backend.script.eval::<bool>(&format!(
                    "return GameTooltipTextLeft1:GetText()=={name}Label:GetText()..' '..{name}StatText:GetText()"
                )).unwrap(), "tooltip must describe its hovered row: {name}");
            }
            ui.toggle_character();
            assert!(!ui.backend.script.frame_visible("CharacterFrame"));
        }
        // Exercise the real stock dialog's pointer route; errors stay visible
        // until dismissed, and dismissal must not generate another hover error.
        ui.backend
            .script
            .run("message('Character panel dialog input probe')")
            .unwrap();
        ui.backend.script.resolve();
        ui.rebuild();
        assert!(ui.backend.script.frame_visible("ScriptErrors"));
        let (x, y): (f32, f32) = ui
            .backend
            .script
            .eval("return ScriptErrorsButton:GetCenter()")
            .unwrap();
        let seam = 900. / 768.;
        let pixel = [x * seam, (768. - y) * seam];
        assert!(
            ui.hit_test_pixel(pixel),
            "stock dialogs must own their clicks"
        );
        let device_id = winit::event::DeviceId::dummy();
        ui.on_event(
            &WindowEvent::CursorMoved {
                device_id,
                position: winit::dpi::PhysicalPosition::new(pixel[0] as f64, pixel[1] as f64),
            },
            1.,
        );
        for state in [ElementState::Pressed, ElementState::Released] {
            assert!(ui.on_event(
                &WindowEvent::MouseInput {
                    device_id,
                    state,
                    button: winit::event::MouseButton::Left,
                },
                1.
            ));
        }
        ui.update(&state, 0., (1600, 900));
        assert!(!ui.backend.script.frame_visible("ScriptErrors"));
        assert!(ui.backend.errors.is_empty(), "{:?}", ui.backend.errors);
    }
}
