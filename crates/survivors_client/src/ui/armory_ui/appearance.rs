//! Identity controls use source DBC ranges and emit one post-layout intent.
use super::*;
use crate::profile::AppearanceProfile;
use survivors_core::{Phase, RaceId};
use survivors_i18n as i18n;

pub(super) const RACE_PORTRAIT_ATLAS: &str =
    r"Interface\Glues\CharacterCreate\UI-CharacterCreate-Races";

/// Original GlueXML/CharacterCreate.lua RACE_ICON_TCOORDS (lines 17-37).
/// The atlas is 256x256 with sixteen 64x64 portraits, not racial ability icons.
/// Lua GetSelectedSex is one-based; our persisted DBC sex is 0 male / 1 female.
/// Source Lua SHA256: 11e39be1eb652596fc860f6a0f15065d07e64ceb54688d57b1479803813a890d.
fn race_portrait_uv(race: RaceId, sex: u8) -> Option<Rect> {
    if sex > 1 {
        return None;
    }
    let (column, male_row) = match race {
        RaceId::Human => (0, 0),
        RaceId::Orc => (3, 1),
        RaceId::Dwarf => (1, 0),
        RaceId::NightElf => (3, 0),
        RaceId::Undead => (1, 1),
        RaceId::Tauren => (0, 1),
        RaceId::Gnome => (2, 0),
        RaceId::Troll => (2, 1),
    };
    Some(Rect::from_min_size(
        Pos2::new(column as f32 * 0.25, (male_row + sex * 2) as f32 * 0.25),
        Vec2::splat(0.25),
    ))
}

impl ArmoryUi {
    pub fn set_appearance(&mut self, appearance: &AppearanceProfile) {
        self.appearance = appearance.clone();
    }

    pub fn validate_appearance(
        &self,
        class: ClassId,
        appearance: &AppearanceProfile,
    ) -> Result<(), String> {
        let race = RaceId::from_raw(appearance.race_id)
            .ok_or_else(|| i18n::text("appearance.invalid_race").to_owned())?;
        if !race.allows_class(class) {
            return Err(i18n::text("appearance.class_unavailable").to_owned());
        }
        let catalog = self
            .appearance_catalog
            .as_ref()
            .ok_or_else(|| i18n::text("appearance.catalog_unavailable").to_owned())?;
        appearance
            .native_request(&[None; 10], false, true)
            .validate(catalog)
            .map_err(|e| e.to_string())
    }

    pub(super) fn identity_selector(
        &self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        let p = ui.painter().clone();
        let editable = state.phase == Phase::Menu && self.appearance_catalog.is_some();
        for (i, race) in [
            RaceId::Human,
            RaceId::Dwarf,
            RaceId::NightElf,
            RaceId::Gnome,
            RaceId::Orc,
            RaceId::Undead,
            RaceId::Tauren,
            RaceId::Troll,
        ]
        .into_iter()
        .enumerate()
        {
            let rect = box_at(o, s, 54. + i as f32 * 40., 176., 34., 36.);
            let selected = self.appearance.race_id == race.raw();
            let legal = race.allows_class(state.class_id);
            let response = button(ui, rect, "", s, selected, editable && legal, 7000 + i);
            if let Some((texture, uv)) = self
                .icons
                .get(RACE_PORTRAIT_ATLAS)
                .zip(race_portrait_uv(race, self.appearance.sex))
            {
                p.image(
                    texture.id(),
                    rect.shrink(2. * s),
                    uv,
                    if legal {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(55)
                    },
                );
            }
            response.clone().on_hover_text(if !legal {
                i18n::text("appearance.class_unavailable")
            } else if !editable {
                i18n::text("appearance.menu_only")
            } else {
                content_text::race_name(race)
            });
            if response.clicked() && editable && legal && !selected {
                let mut next = self.appearance.clone();
                next.race_id = race.raw();
                next.reset_customizations();
                intent.select_appearance = Some(next);
            }
        }
        let name = RaceId::from_raw(self.appearance.race_id)
            .map(content_text::race_name)
            .unwrap_or_else(|| i18n::text("appearance.invalid_race"));
        label(
            &p,
            o + Vec2::new(56., 236.) * s,
            name,
            19. * s,
            GOLD,
            Align2::LEFT_CENTER,
        );
        for (sex, x, key) in [
            (0, 248., "appearance.sex.male"),
            (1, 315., "menu.sex.female"),
        ] {
            if button(
                ui,
                box_at(o, s, x, 220., 58., 30.),
                i18n::text(key),
                s,
                self.appearance.sex == sex,
                editable,
                7020 + usize::from(sex),
            )
            .clicked()
                && editable
                && self.appearance.sex != sex
            {
                let mut next = self.appearance.clone();
                next.sex = sex;
                next.reset_customizations();
                intent.select_appearance = Some(next);
            }
        }
    }

    pub(super) fn customization_controls(
        &self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        let p = ui.painter().clone();
        section_title(
            &p,
            o,
            s,
            1392.5,
            138.,
            i18n::text("appearance.features"),
            285.,
        );
        let a = &self.appearance;
        let counts = self
            .appearance_catalog
            .as_ref()
            .and_then(|catalog| {
                catalog.ranges(a.race_id, a.sex).map(|r| {
                    [
                        r.skin,
                        r.face,
                        r.hair_style,
                        catalog.hair_colors(a.race_id, a.sex, a.hair_style),
                        r.facial_hair,
                    ]
                })
            })
            .unwrap_or([0; 5]);
        let values = [a.skin, a.face, a.hair_style, a.hair_color, a.facial_hair];
        let editable = state.phase == Phase::Menu;
        for (i, key) in [
            "appearance.skin",
            "appearance.face",
            "appearance.hair_style",
            "appearance.hair_color",
            "appearance.facial_hair",
        ]
        .into_iter()
        .enumerate()
        {
            let y = 152. + i as f32 * 63.;
            let rect = box_at(o, s, 1242., y, 301., 59.);
            p.rect_filled(rect, 6. * s, Color32::from_rgb(8, 7, 4));
            p.rect_stroke(
                rect,
                6. * s,
                Stroke::new(s, DIM.gamma_multiply(0.25)),
                egui::StrokeKind::Inside,
            );
            label(
                &p,
                rect.center_top() + Vec2::new(0., 13. * s),
                i18n::text(key),
                11. * s,
                DIM,
                Align2::CENTER_CENTER,
            );
            label(
                &p,
                rect.center_top() + Vec2::new(0., 36. * s),
                &format!("{} / {}", values[i] as u16 + 1, counts[i]),
                19. * s,
                GOLD,
                Align2::CENTER_CENTER,
            );
            for (dir, x, delta) in [("Left", 1253., -1i16), ("Right", 1507., 1)] {
                let r = box_at(o, s, x, y + 20., 25., 25.);
                let enabled = editable && counts[i] > 1;
                let response = button(
                    ui,
                    r,
                    "",
                    s,
                    false,
                    enabled,
                    7100 + i * 2 + usize::from(delta > 0),
                );
                self.icon(
                    &p,
                    &format!("Interface\\Buttons\\UI-Rotation{dir}-Button-Up"),
                    r,
                    if enabled {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(70)
                    },
                );
                if response.clicked() && enabled {
                    let mut next = a.clone();
                    let v = (i16::from(values[i]) + delta).rem_euclid(i16::from(counts[i])) as u8;
                    match i {
                        0 => next.skin = v,
                        1 => next.face = v,
                        2 => {
                            next.hair_style = v;
                            let n = self
                                .appearance_catalog
                                .as_ref()
                                .unwrap()
                                .hair_colors(a.race_id, a.sex, v);
                            if next.hair_color >= n {
                                next.hair_color = 0;
                            }
                        }
                        3 => next.hair_color = v,
                        _ => next.facial_hair = v,
                    }
                    intent.select_appearance = Some(next);
                }
            }
        }
        paragraph(
            &p,
            box_at(o, s, 1243., 799., 298., 48.),
            i18n::text(if editable {
                "appearance.customize_hint"
            } else {
                "appearance.menu_only"
            }),
            13. * s,
            DIM,
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires independent MPQ bundle; checks actual GlueXML and all decoded atlas cells"]
    fn installed_race_portrait_atlas_matches_source_uvs_and_both_sexes() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set independent bundle path");
        let chain = Chain::open(Path::new(&data)).unwrap();
        let lua = String::from_utf8(
            chain
                .read(r"Interface\GlueXML\CharacterCreate.lua")
                .unwrap(),
        )
        .unwrap();
        let xml = String::from_utf8(
            chain
                .read(r"Interface\GlueXML\CharacterCreate.xml")
                .unwrap(),
        )
        .unwrap();
        assert!(xml.contains(RACE_PORTRAIT_ATLAS));
        let atlas =
            benilla_blp::decode(&chain.read(&format!("{RACE_PORTRAIT_ATLAS}.blp")).unwrap())
                .unwrap();
        let mip = atlas.mips.first().unwrap();
        assert_eq!((mip.width, mip.height), (256, 256));
        let mut used_cells = std::collections::BTreeSet::new();
        for race in RaceId::ALL {
            assert!(race_portrait_uv(race, 2).is_none());
            for (sex, suffix) in [(0, "MALE"), (1, "FEMALE")] {
                let key = format!("[\"{}_{}\"]", race.key().to_uppercase(), suffix);
                let row = lua.lines().find(|line| line.contains(&key)).unwrap();
                let coords: Vec<f32> = row
                    .split_once('{')
                    .unwrap()
                    .1
                    .split_once('}')
                    .unwrap()
                    .0
                    .split(',')
                    .map(|value| value.trim().parse().unwrap())
                    .collect();
                let uv = race_portrait_uv(race, sex).unwrap();
                assert_eq!(
                    [uv.min.x, uv.max.x, uv.min.y, uv.max.y],
                    coords.as_slice(),
                    "source UV mismatch for {key}"
                );
                let x = (uv.min.x * mip.width as f32) as usize;
                let y = (uv.min.y * mip.height as f32) as usize;
                assert!(
                    used_cells.insert((x, y)),
                    "duplicate portrait cell for {key}"
                );
                assert!(x + 64 <= mip.width as usize && y + 64 <= mip.height as usize);
                let visible = (y..y + 64)
                    .flat_map(|py| (x..x + 64).map(move |px| (py * 256 + px) * 4 + 3))
                    .filter(|index| mip.rgba[*index] > 0)
                    .count();
                assert!(
                    visible > 64 * 32,
                    "empty or mostly missing portrait for {key}"
                );
            }
        }
        assert_eq!(used_cells.len(), 16);
    }
    use std::path::PathBuf;

    fn frame(
        ctx: &egui::Context,
        ui: &mut ArmoryUi,
        state: &Snapshot,
        events: Vec<egui::Event>,
    ) -> crate::ui::Intent {
        let mut result = crate::ui::Intent::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |frame_root| {
            egui::CentralPanel::default().show_inside(frame_root, |root| {
                result = ui.draw(root, state);
            });
        });
        result
    }
    fn click(
        ctx: &egui::Context,
        ui: &mut ArmoryUi,
        state: &Snapshot,
        at: Pos2,
    ) -> crate::ui::Intent {
        frame(ctx, ui, state, vec![egui::Event::PointerMoved(at)]);
        frame(
            ctx,
            ui,
            state,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        frame(
            ctx,
            ui,
            state,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        )
    }

    #[test]
    #[ignore = "requires independent MPQ bundle; CPU egui input, no GPU/player saves"]
    fn installed_armory_emits_complete_identity_intents_and_rejects_illegal_or_in_run_changes() {
        let data =
            PathBuf::from(std::env::var_os("MYTH_WOW_DATA").expect("set independent bundle path"));
        let data = if data.is_dir() {
            data.join("myth-survivors.mpq")
        } else {
            data
        };
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::new(&ctx, &data).unwrap();
        ui.open_tab(0);
        let mut sim = survivors_core::Simulation::with_config(
            42,
            survivors_core::Config::for_content(ClassId::Warrior, RegionId::Elwynn),
        );
        let state = sim.snapshot();
        frame(&ctx, &mut ui, &state, vec![]);
        let mut cases = Vec::new();
        for (i, race) in [
            RaceId::Human,
            RaceId::Dwarf,
            RaceId::NightElf,
            RaceId::Gnome,
            RaceId::Orc,
            RaceId::Undead,
            RaceId::Tauren,
            RaceId::Troll,
        ]
        .into_iter()
        .enumerate()
        {
            let before = ui.appearance.clone();
            let choice = click(&ctx, &mut ui, &state, Pos2::new(71. + i as f32 * 40., 194.))
                .select_appearance;
            if before.race_id == race.raw() {
                assert!(choice.is_none(), "same race must preserve customization");
            }
            let next = choice.unwrap_or_else(|| before.clone());
            assert_eq!(next.race_id, race.raw());
            assert_eq!(ui.appearance, before, "layout must not commit the profile");
            ui.validate_appearance(ClassId::Warrior, &next).unwrap();
            ui.set_appearance(&next);
            for (sex, x) in [(0, 277.), (1, 344.)] {
                let choice = click(&ctx, &mut ui, &state, Pos2::new(x, 235.)).select_appearance;
                if ui.appearance.sex == sex {
                    assert!(choice.is_none(), "same sex must preserve customization");
                }
                let next = choice.unwrap_or_else(|| ui.appearance.clone());
                assert_eq!(next.sex, sex);
                ui.validate_appearance(ClassId::Warrior, &next).unwrap();
                ui.set_appearance(&next);
                for i in 0..5 {
                    if let Some(next) = click(
                        &ctx,
                        &mut ui,
                        &state,
                        Pos2::new(1519., 184.5 + i as f32 * 63.),
                    )
                    .select_appearance
                    {
                        ui.validate_appearance(ClassId::Warrior, &next).unwrap();
                        ui.set_appearance(&next);
                    }
                }
                cases.push(serde_json::json!({"race":race.raw(),"sex":sex,"dbc_validation":true}));
                let customized = ui.appearance.clone();
                assert!(
                    click(&ctx, &mut ui, &state, Pos2::new(71. + i as f32 * 40., 194.))
                        .select_appearance
                        .is_none()
                );
                assert!(
                    click(&ctx, &mut ui, &state, Pos2::new(x, 235.))
                        .select_appearance
                        .is_none()
                );
                assert_eq!(ui.appearance, customized);
            }
        }
        let mage = survivors_core::Simulation::new(42).snapshot();
        assert!(
            click(&ctx, &mut ui, &mage, Pos2::new(111., 194.))
                .select_appearance
                .is_none(),
            "Dwarf Mage is not playable"
        );
        sim.command(Command::Start).unwrap();
        sim.command(Command::TogglePause).unwrap();
        assert!(
            click(&ctx, &mut ui, &sim.snapshot(), Pos2::new(71., 194.))
                .select_appearance
                .is_none()
        );
        assert!(
            click(&ctx, &mut ui, &sim.snapshot(), Pos2::new(277., 235.))
                .select_appearance
                .is_none()
        );
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/race-contract");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("armory-identity-ui.json"), serde_json::to_vec_pretty(&serde_json::json!({"coverage":"source DBC + CPU egui injected pointer; not GPU or native OS input","cases":cases,"illegal_class_rejected":true,"run_changes_rejected":true,"profile_writes":0})).unwrap()).unwrap();
    }
}
