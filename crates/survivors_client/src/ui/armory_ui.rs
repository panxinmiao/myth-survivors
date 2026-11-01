//! Source-data armory and per-class talent trees. All mutations are core commands.
use crate::ui::content_text;
use benilla_formats::Chain;
use myth::egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use myth_ui_native::{Easing, Tween};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    path::Path,
    sync::OnceLock,
};
use survivors_core::{
    talents_for_class, ClassId, Command, GearId, RegionId, Snapshot, TalentProfile,
};
mod appearance;

const GOLD: Color32 = Color32::from_rgb(239, 199, 92);
const DIM: Color32 = Color32::from_rgb(162, 148, 108);
const GREEN: Color32 = Color32::from_rgb(45, 255, 80);
const BLUE: Color32 = Color32::from_rgb(111, 208, 241);

pub struct ArmoryUi {
    pub(crate) appearance: crate::profile::AppearanceProfile,
    appearance_catalog: Option<benilla_formats::CharCreateCatalog>,
    talent_catalog: Option<benilla_formats::TalentCatalog>,
    bound_content: Option<(ClassId, RegionId)>,
    open: bool,
    tab: usize,
    selected_slot: usize,
    selected_gear: Option<GearId>,
    selected_zone: usize,
    selected_codex: Option<String>,
    discoveries: BTreeSet<String>,
    selected_talent: usize,
    talent_hover: Vec<Tween>,
    resume_on_close: bool,
    icons: BTreeMap<String, egui::TextureHandle>,
    gear_icons: BTreeMap<GearId, String>,
    pub preview: Option<egui::TextureId>,
    pub rotation: f32,
    rotation_input_frame: u64,
}
impl ArmoryUi {
    pub fn content_changed(&mut self) {
        self.selected_gear = None;
        self.selected_talent = 0;
        self.selected_codex = None;
        self.selected_slot = 0;
        self.selected_zone = 0;
        self.talent_hover
            .fill(Tween::new(0., 0., 0., 0., Easing::EaseOutCubic));
        self.resume_on_close = false;
    }

    pub fn empty() -> Self {
        Self {
            appearance: Default::default(),
            appearance_catalog: None,
            talent_catalog: None,
            bound_content: None,
            open: false,
            tab: 0,
            selected_slot: 0,
            selected_gear: None,
            selected_zone: 0,
            selected_codex: None,
            discoveries: BTreeSet::new(),
            selected_talent: 0,
            talent_hover: vec![
                Tween::new(0., 0., 0., 0., Easing::EaseOutCubic);
                survivors_core::TALENT_COUNT
            ],
            icons: BTreeMap::new(),
            gear_icons: BTreeMap::new(),
            preview: None,
            rotation: 0.4,
            rotation_input_frame: u64::MAX,
            resume_on_close: false,
        }
    }
    pub fn new(ctx: &egui::Context, data: &Path) -> Result<Self, Box<dyn Error>> {
        let mut out = Self::empty();
        let mut chain = Chain::open(data)?;
        out.appearance_catalog = Some(benilla_formats::CharCreateCatalog::load(&mut chain)?);
        out.load(ctx, &chain, appearance::RACE_PORTRAIT_ATLAS)?;
        let displays = benilla_formats::load_item_display_catalog(&mut chain)?;
        for class_id in ClassId::ALL {
            for slot in 0..class_id.gear_slot_count() {
                for quality in 0..survivors_core::MAGE_GEAR_QUALITY_COUNT {
                    let id = GearId::from_parts_for_class(class_id, slot, quality).unwrap();
                    // The original Apprentice shoulders have no model display (0),
                    // but their card still uses the red-and-gold shoulder icon. Use
                    // the next tier's icon only; leave the gear/model data intact.
                    let icon_display = if id.definition().display_id == 0 {
                        GearId::from_parts_for_class(class_id, slot, 1)
                            .unwrap()
                            .definition()
                            .display_id
                    } else {
                        id.definition().display_id
                    };
                    if let Some(icon) = displays.get(icon_display).and_then(|d| d.icon.clone()) {
                        out.gear_icons.insert(id, icon.clone());
                        out.load(ctx, &chain, &icon)?;
                    }
                }
            }
        }
        for id in survivors_core::JewelryId::ALL {
            out.load(ctx, &chain, id.definition().icon)?;
        }
        for entry in spell_amulet_catalog() {
            for field in ["icon", "skill_icon"] {
                if let Some(icon) = entry[field].as_str() {
                    out.load(ctx, &chain, icon)?;
                }
            }
        }
        for node in ClassId::ALL.into_iter().flat_map(talents_for_class) {
            out.load(ctx, &chain, node.icon)?;
        }
        // Stock PaperDollFrame.xml uses these textures, not Unicode arrows.
        for direction in ["Left", "Right"] {
            for state in ["Up", "Down"] {
                out.load(
                    ctx,
                    &chain,
                    &format!("Interface\\Buttons\\UI-Rotation{direction}-Button-{state}"),
                )?;
            }
        }
        let talent_catalog = benilla_formats::load_talent_catalog(&mut chain)?;
        for class in ClassId::ALL {
            for race in survivors_core::RaceId::ALL {
                for page in talent_catalog.tabs_for_class(race.raw(), class.raw()) {
                    for corner in ["TopLeft", "TopRight", "BottomLeft", "BottomRight"] {
                        out.load(
                            ctx,
                            &chain,
                            &format!("Interface\\TalentFrame\\{}-{corner}", page.background),
                        )?;
                    }
                }
            }
        }
        out.talent_catalog = Some(talent_catalog);
        Ok(out)
    }
    fn load(
        &mut self,
        ctx: &egui::Context,
        chain: &Chain,
        name: &str,
    ) -> Result<(), Box<dyn Error>> {
        if self.icons.contains_key(name) {
            return Ok(());
        }
        let path = if name.contains('\\') {
            format!("{name}.blp")
        } else {
            format!("Interface\\Icons\\{name}.blp")
        };
        let bytes = chain.read(&path)?;
        let texture = benilla_blp::decode(&bytes)?;
        let mip = texture.mips.first().ok_or("empty armory texture")?;
        self.icons.insert(
            name.into(),
            ctx.load_texture(
                format!("armory:{name}"),
                egui::ColorImage::from_rgba_unmultiplied(
                    [mip.width as usize, mip.height as usize],
                    &mip.rgba,
                ),
                egui::TextureOptions::LINEAR,
            ),
        );
        Ok(())
    }
    /// Discoveries come from the real persisted profile; viewing a catalog
    /// entry is never itself a discovery or an ownership grant.
    pub fn set_discoveries(&mut self, ids: &[survivors_core::JewelryId]) {
        self.discoveries = ids.iter().map(|id| id.key().to_owned()).collect();
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn open_tab(&mut self, tab: usize) {
        self.open = true;
        self.tab = tab.min(4);
    }
    pub fn open_run_talents(&mut self) {
        self.open_tab(4);
        self.resume_on_close = true;
    }
    pub fn talent_preview_index(&self) -> Option<usize> {
        (self.open && self.tab == 4).then_some(self.selected_talent)
    }
    pub fn talent_preview_name(&self) -> Option<&'static str> {
        let index = self.talent_preview_index()?;
        let class_id = self
            .bound_content
            .map_or(ClassId::Mage, |(class_id, _)| class_id);
        talents_for_class(class_id)
            .get(index)
            .map(|node| content_text::talent_name(class_id, node))
    }
    /// Uses the same logical canvas as the displayed tree, including letterboxing.
    #[cfg(test)]
    pub fn talent_node_bounds(screen: Rect, index: usize) -> Option<Rect> {
        Self::talent_node_bounds_for_class(screen, ClassId::Mage, index)
    }
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub fn talent_node_bounds_for_class(
        screen: Rect,
        class_id: ClassId,
        index: usize,
    ) -> Option<Rect> {
        let s = (screen.width() / 1600.).min(screen.height() / 900.);
        let origin = screen.center() - Vec2::new(800., 450.) * s;
        talent_node_rect_for(class_id, origin, s, index)
    }
    pub fn draw(&mut self, root: &mut egui::Ui, state: &Snapshot) -> crate::ui::Intent {
        let content = (state.class_id, state.region_id);
        if self.bound_content.is_some_and(|old| old != content) {
            self.content_changed();
        }
        self.bound_content = Some(content);
        let mut intent = crate::ui::Intent::default();
        let ctx = root.ctx().clone();
        let screen = ctx.content_rect();
        if !self.open {
            return intent;
        }
        intent.pointer_regions.push(screen);
        let s = (screen.width() / 1600.).min(screen.height() / 900.);
        let origin = screen.center() - Vec2::new(800., 450.) * s;
        // This base survives Area's sizing pass even on a host with one layout
        // pass. The whole page must never fade in over the staging actor.
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::new("armory-backdrop"),
        ))
        .rect_filled(screen, 0., Color32::from_rgb(6, 5, 3));
        crate::ui::fullscreen_area(
            &ctx,
            egui::Id::new(("source-armory", state.class_id.raw(), state.region_id.raw())),
            screen,
        )
        .show(&ctx, |ui| {
            ui.set_min_size(screen.size());
            let p = ui.painter().clone();
            p.rect_filled(screen, 0., Color32::from_rgb(6, 5, 3));
            label(
                &p,
                origin + Vec2::new(40., 47.) * s,
                "军械库",
                42. * s,
                GOLD,
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                origin + Vec2::new(40., 86.) * s,
                &format!(
                    "{} · 已收集 {}/{} 件 · 装备和天赋按职业分别保存",
                    content_text::class_name(state.class_id),
                    state.gear.owned.len(),
                    GearId::for_class(state.class_id).len()
                ),
                15. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
            for (index, name) in [
                "角色".to_owned(),
                "收藏".into(),
                "掉落表".into(),
                "图鉴".into(),
                format!("天赋 ({})", state.talents.available_points),
            ]
            .iter()
            .enumerate()
            {
                let r = box_at(origin, s, 800. + index as f32 * 125., 40., 110., 34.);
                if button(ui, r, name, s, self.tab == index, true, 100 + index).clicked() {
                    self.tab = index;
                }
            }
            if button(
                ui,
                box_at(origin, s, 1485., 40., 75., 34.),
                "完成",
                s,
                false,
                true,
                199,
            )
            .clicked()
                || (ui.is_visible() && ui.input(|i| i.key_pressed(egui::Key::Escape)))
            {
                self.open = false;
                if self.resume_on_close && state.phase == survivors_core::Phase::Paused {
                    intent.command = Some(Command::TogglePause);
                }
                self.resume_on_close = false;
            }
            match self.tab {
                0 => self.character(ui, state, origin, s, &mut intent),
                1 => self.collection(ui, state, origin, s, &mut intent),
                2 => self.drops(ui, state, origin, s, &mut intent),
                3 => self.codex(ui, state, origin, s),
                _ => self.talents(ui, state, origin, s, &mut intent),
            }
        });
        intent
    }
    /// The same equipment rail stays in place throughout the three armory
    /// screens, so collection/drop navigation never changes the player's loadout.
    fn equipment_rail(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        let p = ui.painter().clone();
        panel(&p, box_at(o, s, 40., 110., 350., 770.), s);
        section_title(&p, o, s, 215., 135., "外观", 300.);
        label(
            &p,
            o + Vec2::new(122., 164.) * s,
            "联盟",
            10. * s,
            Color32::from_rgb(80, 130, 220),
            Align2::CENTER_CENTER,
        );
        label(
            &p,
            o + Vec2::new(286., 164.) * s,
            "部落",
            10. * s,
            Color32::from_rgb(196, 65, 45),
            Align2::CENTER_CENTER,
        );
        self.identity_selector(ui, state, o, s, intent);
        section_title(&p, o, s, 215., 273., "装备", 300.);
        // Source visual order differs from the stable core inventory slot order.
        for (row, slot) in [0, 1, 2, 7, 6, 3, 4, 5, 8, 9]
            .into_iter()
            .filter(|slot| *slot < state.class_id.gear_slot_count())
            .enumerate()
        {
            let r = box_at(o, s, 55., 296. + row as f32 * 48., 320., 41.);
            let worn = state.gear.equipped[slot];
            if button(
                ui,
                r,
                "",
                s,
                self.selected_gear.is_some() && self.selected_slot == slot,
                true,
                300 + slot,
            )
            .clicked()
            {
                self.selected_slot = slot;
                self.selected_gear = worn.or_else(|| {
                    state
                        .gear
                        .owned
                        .iter()
                        .find(|id| id.slot_index() == slot)
                        .copied()
                });
            }
            let icon = Rect::from_min_size(r.min + Vec2::splat(4. * s), Vec2::splat(33. * s));
            if let Some(id) = worn {
                self.gear_icon(&p, id, icon);
            } else {
                p.rect_stroke(
                    icon,
                    3. * s,
                    Stroke::new(s, DIM.gamma_multiply(0.4)),
                    egui::StrokeKind::Inside,
                );
            }
            label(
                &p,
                r.min + Vec2::new(48., 10.) * s,
                content_text::gear_slot_name(
                    GearId::from_parts_for_class(state.class_id, slot, 0).unwrap(),
                ),
                10. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                r.min + Vec2::new(48., 28.) * s,
                &worn.map(item_name).unwrap_or_else(|| "空".into()),
                14. * s,
                worn.map_or(DIM, |id| quality(id.quality())),
                Align2::LEFT_CENTER,
            );
        }
        let bonus = gear_total_description(state);
        paragraph(
            &p,
            box_at(o, s, 55., 812., 320., 56.),
            &bonus,
            11. * s,
            GREEN,
        );
    }
    fn character(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        self.equipment_rail(ui, state, o, s, intent);
        let p = ui.painter().clone();
        let center = box_at(o, s, 410., 110., 795., 770.);
        panel(&p, center, s);
        panel(&p, box_at(o, s, 1225., 110., 335., 770.), s);
        label(
            &p,
            o + Vec2::new(807.5, 144.) * s,
            "Myth",
            35. * s,
            GOLD,
            Align2::CENTER_CENTER,
        );
        label(
            &p,
            o + Vec2::new(807.5, 178.) * s,
            &crate::ui::messages::format(
                "appearance.identity",
                &[
                    (
                        "sex",
                        survivors_i18n::text(if self.appearance.sex == 0 {
                            "appearance.sex.male"
                        } else {
                            "menu.sex.female"
                        })
                        .into(),
                    ),
                    (
                        "race",
                        survivors_core::RaceId::from_raw(self.appearance.race_id)
                            .map(content_text::race_name)
                            .unwrap_or("")
                            .into(),
                    ),
                    ("class", content_text::class_name(state.class_id).into()),
                ],
            ),
            17. * s,
            BLUE,
            Align2::CENTER_CENTER,
        );
        let preview = box_at(o, s, 427.25, 220., 760.5, 585.);
        if let Some(texture) = self.preview {
            p.image(
                texture,
                preview,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
        }
        let response = ui.interact(preview, egui::Id::new("armory-rotate"), Sense::drag());
        let mut rotation_delta = 0.;
        if response.dragged() {
            rotation_delta += response.drag_delta().x * 0.012 / s;
        }
        for (x, direction, delta, id) in [(706., "Left", -0.3f32, 285), (884., "Right", 0.3, 286)] {
            let rect = box_at(o, s, x, 818., 25., 25.);
            // A click-only response loses pointer capture after egui's maximum
            // click duration (0.8 s). Rotation is a held gesture, so retain drag
            // capture until release even when the pointer stays still.
            let response = ui.interact(
                rect,
                ui.id().with(("armory-rotation", id)),
                Sense::click_and_drag(),
            );
            let state = if response.is_pointer_button_down_on() {
                "Down"
            } else {
                "Up"
            };
            self.icon(
                &p,
                &format!("Interface\\Buttons\\UI-Rotation{direction}-Button-{state}"),
                rect,
                Color32::WHITE,
            );
            if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
                // Held input uses elapsed time even when the host drives the
                // next frame without consuming egui's repaint request.
                let dt = ui.input(|i| i.unstable_dt).clamp(0., 0.1);
                rotation_delta += delta.signum() * 1.8 * dt;
                ui.ctx().request_repaint();
            } else if response.clicked()
                && (!response.clicked_by(egui::PointerButton::Primary)
                    || ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary)))
            {
                // Keyboard activation still makes one discrete turn; releasing
                // a held pointer must not add an extra click-sized jump.
                rotation_delta += delta;
            }
        }
        let frame = ui.ctx().cumulative_frame_nr();
        if rotation_delta != 0. && self.rotation_input_frame != frame {
            self.rotation = (self.rotation + rotation_delta).rem_euclid(std::f32::consts::TAU);
            self.rotation_input_frame = frame;
        }
        label(
            &p,
            o + Vec2::new(807.5, 831.) * s,
            "拖动英雄以旋转",
            13. * s,
            DIM,
            Align2::CENTER_CENTER,
        );
        if self.selected_gear.is_some() {
            self.gear_details(ui, state, o, s, intent);
            let mut y = 460.;
            label(
                &p,
                o + Vec2::new(1244., y) * s,
                "已收藏的同部位装备",
                15. * s,
                GOLD,
                Align2::LEFT_CENTER,
            );
            y += 20.;
            for id in state
                .gear
                .owned
                .iter()
                .filter(|id| id.slot_index() == self.selected_slot)
            {
                let r = box_at(o, s, 1244., y, 296., 48.);
                y += 56.;
                if button(
                    ui,
                    r,
                    "",
                    s,
                    self.selected_gear == Some(*id),
                    true,
                    6000 + id.raw() as usize,
                )
                .clicked()
                {
                    self.selected_gear = Some(*id);
                }
                self.gear_icon(
                    &p,
                    *id,
                    Rect::from_min_size(r.min + Vec2::splat(5. * s), Vec2::splat(37. * s)),
                );
                label(
                    &p,
                    r.min + Vec2::new(49., 23.) * s,
                    &item_name(*id),
                    13. * s,
                    quality(id.quality()),
                    Align2::LEFT_CENTER,
                );
            }
        } else {
            self.customization_controls(ui, state, o, s, intent);
        }
    }
    fn collection(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        self.equipment_rail(ui, state, o, s, intent);
        let p = ui.painter().clone();
        panel(&p, box_at(o, s, 410., 110., 795., 770.), s);
        section_title(&p, o, s, 807.5, 138., "收藏记录", 748.);
        for slot in 0..state.class_id.gear_slot_count() {
            label(
                &p,
                o + Vec2::new(638. + slot as f32 * 59., 157.) * s,
                content_text::gear_slot_name(
                    GearId::from_parts_for_class(state.class_id, slot, 0).unwrap(),
                ),
                10. * s,
                DIM,
                Align2::CENTER_CENTER,
            );
        }
        for (row, q) in [0, 1, 2, 3, 5, 4].into_iter().enumerate() {
            let y = 174. + row as f32 * 64.;
            let owned = state
                .gear
                .owned
                .iter()
                .filter(|id| id.quality() == q)
                .count();
            label(
                &p,
                o + Vec2::new(460., y + 23.) * s,
                quality_name(q),
                20. * s,
                quality(q),
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                o + Vec2::new(521., y + 23.) * s,
                &format!("{owned}/{}", state.class_id.gear_slot_count()),
                12. * s,
                if owned == state.class_id.gear_slot_count() {
                    GREEN
                } else {
                    DIM
                },
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                o + Vec2::new(460., y + 42.) * s,
                &quality_zones(q),
                10. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
            for slot in 0..state.class_id.gear_slot_count() {
                let id = GearId::from_parts_for_class(state.class_id, slot, q).unwrap();
                let owned = state.gear.owned.contains(&id);
                let r = box_at(o, s, 611. + slot as f32 * 59., y, 53., 53.);
                if button(
                    ui,
                    r,
                    "",
                    s,
                    self.selected_gear == Some(id),
                    true,
                    800 + id.raw() as usize,
                )
                .clicked()
                {
                    self.selected_gear = Some(id);
                    self.selected_slot = slot;
                }
                self.gear_icon(&p, id, r.shrink(3. * s));
                if !owned {
                    p.rect_filled(r.shrink(2. * s), 3. * s, Color32::from_black_alpha(192));
                    label(
                        &p,
                        r.center(),
                        "?",
                        23. * s,
                        DIM.gamma_multiply(0.7),
                        Align2::CENTER_CENTER,
                    );
                }
                if state.gear.equipped[slot] == Some(id) {
                    let at = r.right_top() + Vec2::new(-2., 2.) * s;
                    p.circle_filled(at, 8. * s, GOLD);
                    label(&p, at, "穿", 10. * s, Color32::BLACK, Align2::CENTER_CENTER);
                }
            }
        }
        p.line_segment(
            [
                o + Vec2::new(427., 565.) * s,
                o + Vec2::new(1188., 565.) * s,
            ],
            Stroke::new(s, DIM.gamma_multiply(0.3)),
        );
        let drops = source_gear_drops(state.class_id, state.region_id);
        let missing: Vec<_> = GearId::for_class(state.class_id)
            .into_iter()
            .filter(|id| {
                id.quality() == state.region_id.gear_quality() && !state.gear.owned.contains(id)
            })
            .collect();
        label(
            &p,
            o + Vec2::new(427., 580.) * s,
            &format!(
                "{}中尚未找到 · {}",
                content_text::region_name(state.region_id),
                missing
                    .iter()
                    .filter(|id| drops.iter().any(|drop| drop.gear == **id))
                    .count()
            ),
            12. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        for (i, id) in missing
            .iter()
            .filter(|id| drops.iter().any(|drop| drop.gear == **id))
            .enumerate()
        {
            let x = 427. + (i % 2) as f32 * 377.;
            let y = 594. + (i / 2) as f32 * 46.;
            let r = box_at(o, s, x, y, 355., 42.);
            if ui
                .interact(r, egui::Id::new(("missing-gear", id.raw())), Sense::click())
                .clicked()
            {
                self.selected_gear = Some(*id);
                self.selected_slot = id.slot_index();
            }
            self.gear_icon(&p, *id, box_at(o, s, x, y + 2., 34., 34.));
            label(
                &p,
                o + Vec2::new(x + 42., y + 11.) * s,
                &item_name(*id),
                13. * s,
                quality(id.quality()),
                Align2::LEFT_CENTER,
            );
            let drop = drops
                .iter()
                .find(|drop| drop.gear == *id)
                .expect("listed source drop");
            label(
                &p,
                o + Vec2::new(x + 42., y + 29.) * s,
                &format!(
                    "{} · {:.0}%",
                    content_text::boss_name(drop.boss),
                    drop.chance * 100.
                ),
                10. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
        }
        paragraph(
            &p,
            box_at(o, s, 427., 788., 730., 32.),
            "点击一件装备查看其加成和掉落它的首领。 · 穿：已穿戴",
            12. * s,
            DIM,
        );
        collection_progress(
            &p,
            box_at(o, s, 427., 826., 760., 7.),
            state.gear.owned.len(),
            GearId::for_class(state.class_id).len(),
            s,
        );
        self.gear_details(ui, state, o, s, intent);
    }
    fn drops(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        self.equipment_rail(ui, state, o, s, intent);
        let p = ui.painter().clone();
        panel(&p, box_at(o, s, 410., 110., 795., 770.), s);
        for (i, (key, q)) in DROP_ZONES.iter().enumerate() {
            let r = box_at(o, s, 425., 123. + i as f32 * 52., 230., 46.);
            if button(ui, r, "", s, self.selected_zone == i, true, 7200 + i).clicked() {
                self.selected_zone = i;
            }
            let name = crate::ui::survivors_ui::texts::detail(&format!("zone.{key}.name"));
            label(
                &p,
                r.min + Vec2::new(12., 17.) * s,
                name,
                18. * s,
                GOLD,
                Align2::LEFT_CENTER,
            );
            let region = RegionId::from_raw(i as u8).expect("source region order");
            let drops = source_gear_drops(state.class_id, region);
            let owned = drops
                .iter()
                .filter(|row| state.gear.owned.contains(&row.gear))
                .count();
            label(
                &p,
                r.min + Vec2::new(12., 36.) * s,
                &format!("{} · {owned}/{}", quality_name(*q), drops.len()),
                11. * s,
                quality(*q),
                Align2::LEFT_CENTER,
            );
        }
        let (key, q) = DROP_ZONES[self.selected_zone];
        let name = crate::ui::survivors_ui::texts::detail(&format!("zone.{key}.name"));
        label(
            &p,
            o + Vec2::new(680., 141.) * s,
            name,
            28. * s,
            GOLD,
            Align2::LEFT_CENTER,
        );
        let region = RegionId::from_raw(self.selected_zone as u8).expect("selected source region");
        paragraph(
            &p,
            box_at(o, s, 680., 168., 508., 46.),
            &format!(
                "{}为{}掉落{}品质的装备。每件装备单独掷骰，重复获得没有效果。",
                name,
                content_text::class_name(state.class_id),
                quality_name(q)
            ),
            13. * s,
            DIM,
        );
        for (i, row) in source_gear_drops(state.class_id, region)
            .into_iter()
            .enumerate()
        {
            let id = row.gear;
            let r = box_at(o, s, 680., 214. + i as f32 * 66., 508., 57.);
            if button(ui, r, "", s, self.selected_gear == Some(id), true, 7300 + i).clicked() {
                self.selected_gear = Some(id);
                self.selected_slot = id.slot_index();
            }
            label(
                &p,
                r.min + Vec2::new(12., 22.) * s,
                content_text::boss_name(row.boss),
                18. * s,
                Color32::from_rgb(226, 144, 99),
                Align2::LEFT_CENTER,
            );
            let seconds = row.time.round() as u32;
            label(
                &p,
                r.min + Vec2::new(12., 42.) * s,
                &format!(
                    "{}:{:02}{}",
                    seconds / 60,
                    seconds % 60,
                    if row.boss.stage() == 4 {
                        " · 最终首领"
                    } else {
                        ""
                    }
                ),
                11. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
            self.gear_icon(
                &p,
                id,
                Rect::from_min_size(r.min + Vec2::new(212., 8.) * s, Vec2::splat(41. * s)),
            );
            label(
                &p,
                r.min + Vec2::new(262., 17.) * s,
                &item_name(id),
                13. * s,
                quality(q),
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                r.min + Vec2::new(262., 33.) * s,
                &format!(
                    "{:.0}% · {}",
                    row.chance * 100.,
                    content_text::gear_slot_name(id)
                ),
                11. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
            let owned = state.gear.owned.contains(&id);
            label(
                &p,
                r.min + Vec2::new(262., 48.) * s,
                if owned { "已收集" } else { "尚未获得" },
                11. * s,
                if owned { GREEN } else { DIM },
                Align2::LEFT_CENTER,
            );
        }
        self.gear_details(ui, state, o, s, intent);
    }
    fn gear_details(
        &self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        let p = ui.painter().clone();
        panel(&p, box_at(o, s, 1225., 110., 335., 770.), s);
        section_title(&p, o, s, 1392.5, 138., "详情", 285.);
        let Some(id) = self
            .selected_gear
            .filter(|id| id.class_id() == state.class_id)
        else {
            paragraph(
                &p,
                box_at(o, s, 1243., 164., 299., 110.),
                crate::ui::survivors_ui::texts::detail("armory.details_hint"),
                15. * s,
                DIM,
            );
            return;
        };
        self.gear_icon(&p, id, box_at(o, s, 1243., 164., 48., 48.));
        paragraph(
            &p,
            box_at(o, s, 1300., 166., 242., 50.),
            &item_name(id),
            18. * s,
            quality(id.quality()),
        );
        label(
            &p,
            o + Vec2::new(1243., 235.) * s,
            content_text::gear_slot_name(id),
            13. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        paragraph(
            &p,
            box_at(o, s, 1243., 257., 299., 80.),
            &gear_description(id),
            15. * s,
            GREEN,
        );
        let owned = state.gear.owned.contains(&id);
        label(
            &p,
            o + Vec2::new(1243., 348.) * s,
            if owned {
                "已在收藏中"
            } else {
                "尚未收集"
            },
            14. * s,
            if owned { GREEN } else { DIM },
            Align2::LEFT_CENTER,
        );
        let worn = state.gear.equipped[id.slot_index()] == Some(id);
        if button(
            ui,
            box_at(o, s, 1243., 374., 112., 34.),
            if worn { "卸下" } else { "装备" },
            s,
            false,
            owned && state.phase == survivors_core::Phase::Menu,
            7400,
        )
        .clicked()
        {
            intent.command = Some(if worn {
                Command::UnequipGear {
                    slot: id.slot_index(),
                }
            } else {
                Command::EquipGear { id }
            });
        }
        let descriptions = RegionId::ALL
            .into_iter()
            .filter(|region| region.gear_quality() == id.quality())
            .flat_map(|region| {
                source_gear_drops(state.class_id, region)
                    .into_iter()
                    .filter(move |row| row.gear == id)
                    .map(move |row| {
                        format!(
                            "掉落自 {} · {} · {:.0}%",
                            content_text::boss_name(row.boss),
                            content_text::region_name(region),
                            row.chance * 100.
                        )
                    })
            })
            .collect::<Vec<_>>();
        if !descriptions.is_empty() {
            paragraph(
                &p,
                box_at(o, s, 1243., 421., 299., 126.),
                &descriptions.join("\n"),
                12. * s,
                DIM,
            );
        }
    }

    fn codex(&mut self, ui: &mut egui::Ui, state: &Snapshot, o: Pos2, s: f32) {
        use survivors_core::{JewelryId, JewelryKind};
        let p = ui.painter().clone();
        panel(&p, box_at(o, s, 40., 110., 1170., 770.), s);
        panel(&p, box_at(o, s, 1230., 110., 330., 770.), s);
        section_title(&p, o, s, 625., 138., "图鉴", 1110.);
        label(
            &p,
            o + Vec2::new(56., 157.) * s,
            "传说项链 · 每个职业各有一套，每个法术一条",
            11. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        let classes = [
            (ClassId::Warrior, Color32::from_rgb(199, 156, 110)),
            (ClassId::Paladin, Color32::from_rgb(245, 140, 186)),
            (ClassId::Hunter, Color32::from_rgb(171, 212, 115)),
            (ClassId::Rogue, Color32::from_rgb(255, 245, 105)),
            (ClassId::Priest, Color32::WHITE),
            (ClassId::Shaman, Color32::from_rgb(0, 112, 222)),
            (ClassId::Mage, BLUE),
            (ClassId::Warlock, Color32::from_rgb(148, 130, 201)),
            (ClassId::Druid, Color32::from_rgb(255, 125, 10)),
        ];
        for (row, (class, color)) in classes.into_iter().enumerate() {
            let key = class.key();
            let name = content_text::class_name(class);
            let y = 168. + row as f32 * 48.;
            let entries: Vec<_> = spell_amulet_catalog()
                .iter()
                .filter(|e| e["class_key"].as_str() == Some(key))
                .collect();
            let count = entries
                .iter()
                .filter(|e| self.discoveries.contains(e["key"].as_str().unwrap()))
                .count();
            label(
                &p,
                o + Vec2::new(180., y + 12.) * s,
                name,
                16. * s,
                color,
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                o + Vec2::new(180., y + 31.) * s,
                &format!(
                    "{count}/{}{}",
                    entries.len(),
                    if key == state.class_id.key() {
                        " · 你的英雄"
                    } else {
                        ""
                    }
                ),
                11. * s,
                DIM,
                Align2::LEFT_CENTER,
            );
            for (i, entry) in entries.into_iter().enumerate() {
                self.codex_cell(
                    ui,
                    box_at(o, s, 309. + i as f32 * 48., y, 42., 42.),
                    entry["key"].as_str().unwrap(),
                    content_text::codex_item_name(entry),
                    entry["icon"].as_str().unwrap(),
                    entry["skill_icon"].as_str(),
                    s,
                );
            }
        }
        p.line_segment(
            [o + Vec2::new(56., 608.) * s, o + Vec2::new(1193., 608.) * s],
            Stroke::new(s, DIM.gamma_multiply(0.24)),
        );
        label(
            &p,
            o + Vec2::new(56., 623.) * s,
            "所有职业 · 对每位英雄提供",
            11. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        for (row, (kind, name)) in [
            (JewelryKind::Ring, "戒指"),
            (JewelryKind::Trinket, "饰品"),
            (JewelryKind::Amulet, "项链"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 636. + row as f32 * 49.;
            let items: Vec<_> = JewelryId::ALL
                .into_iter()
                .filter(|id| id.index() < 39 && id.definition().kind == kind)
                .collect();
            let count = items
                .iter()
                .filter(|id| self.discoveries.contains(id.key()))
                .count();
            label(
                &p,
                o + Vec2::new(180., y + 12.) * s,
                name,
                16. * s,
                GOLD,
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                o + Vec2::new(180., y + 31.) * s,
                &format!("{count}/{}", items.len()),
                11. * s,
                if count == items.len() { GREEN } else { DIM },
                Align2::LEFT_CENTER,
            );
            for (i, id) in items.into_iter().enumerate() {
                self.codex_cell(
                    ui,
                    box_at(o, s, 309. + i as f32 * 48., y, 42., 42.),
                    id.key(),
                    content_text::jewelry_name(id),
                    id.definition().icon,
                    None,
                    s,
                );
            }
        }
        paragraph(
            &p,
            box_at(o, s, 56., 800., 1120., 28.),
            "记录英雄在冒险中遇到的物品。宝箱、精英和守护者会提供它们。点击一件查看。",
            12. * s,
            DIM,
        );
        collection_progress(
            &p,
            box_at(o, s, 56., 830., 1137., 7.),
            self.discoveries.len(),
            spell_amulet_catalog().len() + 39,
            s,
        );
        section_title(&p, o, s, 1395., 138., "详情", 282.);
        let Some(key) = self.selected_codex.as_deref() else {
            paragraph(
                &p,
                box_at(o, s, 1248., 165., 292., 100.),
                "选择图鉴中的一件物品，查看它的效果和发现状态。",
                15. * s,
                DIM,
            );
            return;
        };
        let legendary = spell_amulet_catalog()
            .iter()
            .find(|entry| entry["key"].as_str() == Some(key));
        let id = JewelryId::from_key(key);
        let (name, icon, subtitle, description, playable) = if let Some(entry) = legendary {
            let text = if let Some(id) = id {
                codex_item_description(id)
            } else {
                entry["description_zh"]
                    .as_array()
                    .map(|v| {
                        v.iter()
                            .filter_map(|v| v.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .expect("every extracted necklace has a readable description")
            };
            (
                content_text::codex_item_name(entry)
                    .split(':')
                    .next()
                    .unwrap()
                    .to_owned(),
                entry["icon"].as_str().unwrap(),
                format!("传说项链 · 重塑{}", content_text::codex_skill_name(entry)),
                text,
                entry["playable"].as_bool().unwrap_or(false),
            )
        } else if let Some(id) = id {
            (
                content_text::jewelry_name(id).to_owned(),
                id.definition().icon,
                format!(
                    "首次获得 · {}品质",
                    quality_name(id.initial_item(0).quality)
                ),
                codex_item_description(id),
                true,
            )
        } else {
            return;
        };
        let icon_rect = box_at(o, s, 1248., 163., 48., 48.);
        self.icon(&p, icon, icon_rect, Color32::WHITE);
        paragraph(
            &p,
            box_at(o, s, 1308., 169., 233., 50.),
            &name,
            18. * s,
            if legendary.is_some() {
                quality(4)
            } else {
                GOLD
            },
        );
        paragraph(
            &p,
            box_at(o, s, 1248., 223., 292., 42.),
            &subtitle,
            12. * s,
            DIM,
        );
        paragraph(
            &p,
            box_at(o, s, 1248., 276., 292., 240.),
            &description,
            15. * s,
            GREEN,
        );
        if legendary.is_some() {
            paragraph(
                &p,
                box_at(o, s, 1248., 530., 292., 74.),
                "只有英雄掌握该法术后才会出现。佩戴时再次出现会被强化。",
                13. * s,
                DIM,
            );
        }
        label(
            &p,
            o + Vec2::new(1248., 629.) * s,
            if self.discoveries.contains(key) {
                "已在冒险中发现"
            } else {
                "尚未发现"
            },
            14. * s,
            if self.discoveries.contains(key) {
                GREEN
            } else {
                DIM
            },
            Align2::LEFT_CENTER,
        );
        if !playable {
            paragraph(
                &p,
                box_at(o, s, 1248., 666., 292., 70.),
                "其他职业的物品资料。只有当前职业已掌握的法术会提供对应项链。",
                13. * s,
                DIM,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn codex_cell(
        &mut self,
        ui: &mut egui::Ui,
        r: Rect,
        key: &str,
        name: &str,
        icon: &str,
        skill_icon: Option<&str>,
        s: f32,
    ) {
        let response = ui.interact(r, egui::Id::new(("codex-item", key)), Sense::click());
        if response.clicked() {
            self.selected_codex = Some(key.to_owned());
        }
        response.on_hover_text(name);
        let p = ui.painter();
        p.rect_filled(r, 3. * s, Color32::BLACK);
        self.icon(p, icon, r.shrink(2. * s), Color32::WHITE);
        if !self.discoveries.contains(key) {
            p.rect_filled(r.shrink(s), 3. * s, Color32::from_black_alpha(175));
            label(
                p,
                r.center(),
                "?",
                20. * s,
                DIM.gamma_multiply(0.7),
                Align2::CENTER_CENTER,
            );
        }
        p.rect_stroke(
            r,
            3. * s,
            Stroke::new(
                if self.selected_codex.as_deref() == Some(key) {
                    2. * s
                } else {
                    s
                },
                if self.selected_codex.as_deref() == Some(key) {
                    GOLD
                } else {
                    DIM.gamma_multiply(0.4)
                },
            ),
            egui::StrokeKind::Inside,
        );
        if let Some(skill_icon) = skill_icon {
            let small = Rect::from_min_size(
                r.right_bottom() - Vec2::splat(15. * s),
                Vec2::splat(16. * s),
            );
            self.icon(p, skill_icon, small, Color32::WHITE);
            p.rect_stroke(small, 2. * s, Stroke::new(s, DIM), egui::StrokeKind::Inside);
        }
    }
    fn talents(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        o: Pos2,
        s: f32,
        intent: &mut crate::ui::Intent,
    ) {
        let p = ui.painter().clone();
        let nodes = talents_for_class(state.class_id);
        self.selected_talent = self.selected_talent.min(nodes.len().saturating_sub(1));
        self.talent_hover.resize_with(nodes.len(), || {
            Tween::new(0., 0., 0., 0., Easing::EaseOutCubic)
        });
        // Stock tab names, art and file order come from TalentTab.dbc. The
        // Survivors nodes and their tree indices remain Core-owned.
        let pages = self
            .talent_catalog
            .as_ref()
            .map(|catalog| catalog.tabs_for_class(state.race_id.raw(), state.class_id.raw()))
            .unwrap_or_default();
        let profile = TalentProfile::from_snapshot(state.talents.profile.clone())
            .expect("validated core talents");
        let now = ui.input(|input| input.time);
        let mut hover_amounts = vec![0.; nodes.len()];
        // Resolve preview before painting any node, so its highlight and the
        // details pane both follow the pointer in this frame. Leaving the tree
        // keeps the last preview available for the Learn / Forget buttons.
        for node in nodes {
            let response = ui.interact(
                talent_node_rect_for(state.class_id, o, s, node.index).expect("known talent node"),
                egui::Id::new((
                    "talent",
                    state.class_id.raw(),
                    state.talents.profile.active_loadout,
                    node.key,
                )),
                Sense::click(),
            );
            if response.hovered() || response.clicked() || response.secondary_clicked() {
                self.selected_talent = node.index;
            }
            let hover = &mut self.talent_hover[node.index];
            let target = if response.hovered() { 1. } else { 0. };
            if hover.to != target {
                // Screenshot-matched Myth timings; these are presentation
                // tuning values, not recovered original-client constants.
                hover.retarget(
                    target,
                    now,
                    if response.hovered() { 0.16 } else { 0.20 },
                    Easing::EaseOutCubic,
                );
            }
            hover_amounts[node.index] = hover.sample(now);
            if !hover.finished(now) {
                ui.ctx().request_repaint();
            }
            // Hover only changes presentation. Mutations remain explicit
            // click intents, committed by Simulation after the final UI pass.
            if state.phase == survivors_core::Phase::Menu {
                if response.clicked() && profile.can_learn(node.index).is_ok() {
                    intent.command = Some(Command::LearnTalent { index: node.index });
                } else if response.secondary_clicked() && profile.can_unlearn(node.index).is_ok() {
                    intent.command = Some(Command::UnlearnTalent { index: node.index });
                }
            }
        }
        for tree in 0..state.talents.tree_points.len() {
            let page = pages.get(tree).copied();
            let name = page.map_or("", |page| page.name.as_str());
            let x = 40. + tree as f32 * 402.;
            panel(&p, box_at(o, s, x, 110., 383., 770.), s);
            label(
                &p,
                o + Vec2::new(x + 24., 140.) * s,
                name,
                27. * s,
                GOLD,
                Align2::LEFT_CENTER,
            );
            label(
                &p,
                o + Vec2::new(x + 361., 140.) * s,
                &format!("{}点", state.talents.tree_points[tree]),
                15. * s,
                DIM,
                Align2::RIGHT_CENTER,
            );
            let bg = box_at(o, s, x + 12., 160., 359., 520.);
            let base = page.map_or("", |page| page.background.as_str());
            // Original 300 x 331 image stored in four power-of-two BLPs.
            // The right 44 columns and bottom 75 rows exclude transparent padding.
            for (corner, x, y, w, h, u, v) in [
                ("TopLeft", 0., 0., 256., 256., 1., 1.),
                ("TopRight", 256., 0., 44., 256., 44. / 64., 1.),
                ("BottomLeft", 0., 256., 256., 75., 1., 75. / 128.),
                ("BottomRight", 256., 256., 44., 75., 44. / 64., 75. / 128.),
            ] {
                let unit = bg.size() / Vec2::new(300., 331.);
                let r =
                    Rect::from_min_size(bg.min + Vec2::new(x, y) * unit, Vec2::new(w, h) * unit);
                if let Some(icon) = self
                    .icons
                    .get(&format!("Interface\\TalentFrame\\{base}-{corner}"))
                {
                    p.image(
                        icon.id(),
                        r,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(u, v)),
                        Color32::from_gray(155),
                    );
                }
            }
            let position = |index: usize| {
                let n = nodes[index];
                o + Vec2::new(x + 57. + n.column as f32 * 88., 198. + n.row as f32 * 74.) * s
            };
            for node in nodes.iter().filter(|n| n.tree == tree) {
                if let Some(prereq) = node.prerequisite {
                    p.line_segment(
                        [position(prereq), position(node.index)],
                        Stroke::new(
                            3. * s,
                            if profile.ranks()[prereq] > 0 {
                                GOLD
                            } else {
                                DIM.gamma_multiply(0.4)
                            },
                        ),
                    );
                }
            }
            for node in nodes.iter().filter(|n| n.tree == tree) {
                let rank = profile.ranks()[node.index];
                let can = profile.can_learn(node.index).is_ok();
                let amount = hover_amounts[node.index];
                // Hover only fades a subtle halo. Icon, frame, rank badge and
                // hit geometry all remain stationary, with unchanged sizes.
                let r = talent_node_rect_for(state.class_id, o, s, node.index)
                    .expect("known talent node");
                if amount > 0. {
                    for layer in (1..=6).rev() {
                        p.rect_filled(
                            r.expand(layer as f32 * 1.3 * s),
                            (3. + layer as f32 * 1.1) * s,
                            Color32::from_rgba_unmultiplied(
                                255,
                                204,
                                87,
                                ((10. - layer as f32) * 0.7 * amount).round() as u8,
                            ),
                        );
                    }
                }
                self.icon(
                    &p,
                    node.icon,
                    r,
                    if rank > 0 || can {
                        Color32::WHITE
                    } else {
                        Color32::from_gray(55)
                    },
                );
                p.rect_stroke(
                    r,
                    3. * s,
                    Stroke::new(
                        1.5 * s,
                        if rank == node.max_rank {
                            GOLD
                        } else if can {
                            GREEN
                        } else {
                            DIM
                        },
                    ),
                    egui::StrokeKind::Outside,
                );
                if amount > 0. {
                    p.rect_stroke(
                        r.expand(s),
                        3. * s,
                        Stroke::new(s, GOLD.gamma_multiply(amount)),
                        egui::StrokeKind::Outside,
                    );
                }
                let text_rect = Rect::from_center_size(r.right_bottom(), Vec2::new(35., 16.) * s);
                p.rect_filled(text_rect, 2. * s, Color32::BLACK);
                label(
                    &p,
                    text_rect.center(),
                    &format!("{rank}/{}", node.max_rank),
                    12. * s,
                    if can { GREEN } else { GOLD },
                    Align2::CENTER_CENTER,
                );
            }
            for (i, node) in nodes
                .iter()
                .filter(|n| n.tree == tree && n.max_rank == 1)
                .enumerate()
            {
                label(
                    &p,
                    o + Vec2::new(x + 25., 710. + i as f32 * 32.) * s,
                    &format!(
                        "{}点 · {}",
                        node.row as u32 * 5,
                        content_text::talent_name(state.class_id, node)
                    ),
                    14. * s,
                    if profile.ranks()[node.index] > 0 {
                        BLUE
                    } else {
                        DIM
                    },
                    Align2::LEFT_CENTER,
                );
            }
        }
        if state.phase != survivors_core::Phase::Menu {
            label(
                &p,
                o + Vec2::new(800., 96.) * s,
                "冒险已暂停 · 本局天赋只读，完成后可继续战斗",
                14. * s,
                BLUE,
                Align2::LEFT_CENTER,
            );
        }
        let side = box_at(o, s, 1246., 110., 314., 770.);
        panel(&p, side, s);
        for i in 0..3 {
            let r = box_at(o, s, 1263. + i as f32 * 95., 124., 87., 42.);
            if button(
                ui,
                r,
                &format!("天赋方案{}", i + 1),
                s,
                state.talents.profile.active_loadout as usize == i,
                state.phase == survivors_core::Phase::Menu,
                600 + i,
            )
            .clicked()
            {
                intent.command = Some(Command::SelectTalentLoadout { index: i as u8 });
            }
        }
        label(
            &p,
            side.center_top() + Vec2::new(0., 83. * s),
            "天赋点数",
            25. * s,
            GOLD,
            Align2::CENTER_CENTER,
        );
        label(
            &p,
            o + Vec2::new(1263., 236.) * s,
            &format!("可分配 {}", state.talents.available_points),
            31. * s,
            GREEN,
            Align2::LEFT_CENTER,
        );
        label(
            &p,
            o + Vec2::new(1263., 275.) * s,
            &format!(
                "已花费 {}/{} · 最多 51",
                state.talents.spent_points, state.talents.earned_points
            ),
            14. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        label(
            &p,
            o + Vec2::new(1263., 302.) * s,
            &format!(
                "天赋经验 {} / {}",
                state.talents.xp_into_point, state.talents.xp_for_next_point
            ),
            14. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        let bar = box_at(o, s, 1263., 321., 280., 7.);
        p.rect_filled(bar, 2. * s, Color32::from_rgb(40, 32, 15));
        p.rect_filled(
            Rect::from_min_size(
                bar.min,
                Vec2::new(
                    bar.width() * state.talents.xp_into_point as f32
                        / state.talents.xp_for_next_point.max(1) as f32,
                    bar.height(),
                ),
            ),
            2. * s,
            BLUE,
        );
        paragraph(
            &p,
            box_at(o, s, 1263., 343., 280., 64.),
            "每次冒险都会给予当前职业天赋经验：存活时间、击杀、首领和胜利。重置天赋免费。",
            14. * s,
            DIM,
        );
        if button(
            ui,
            box_at(o, s, 1263., 410., 70., 34.),
            "重置",
            s,
            false,
            state.phase == survivors_core::Phase::Menu,
            610,
        )
        .clicked()
        {
            intent.command = Some(Command::ResetTalents);
        }
        let node = nodes[self.selected_talent];
        let rank = profile.ranks()[node.index];
        self.icon(
            &p,
            node.icon,
            box_at(o, s, 1263., 472., 48., 48.),
            Color32::WHITE,
        );
        label(
            &p,
            o + Vec2::new(1323., 485.) * s,
            content_text::talent_name(state.class_id, &node),
            20. * s,
            Color32::from_rgb(231, 224, 197),
            Align2::LEFT_CENTER,
        );
        label(
            &p,
            o + Vec2::new(1323., 511.) * s,
            &format!("等级 {rank}/{}", node.max_rank),
            15. * s,
            DIM,
            Align2::LEFT_CENTER,
        );
        if let Err(error) = profile.can_learn(node.index) {
            let hint = if state.talents.available_points == 0 {
                "没有可用天赋点".to_owned()
            } else if let Some(required) = node
                .prerequisite
                .filter(|&i| profile.ranks()[i] < nodes[i].max_rank)
            {
                format!(
                    "需要学满 {}",
                    content_text::talent_name(state.class_id, &nodes[required])
                )
            } else {
                format!(
                    "需要在{}前置层投入 {} 点",
                    pages.get(node.tree).map_or("", |page| page.name.as_str()),
                    node.row as u32 * 5
                )
            };
            if rank < node.max_rank {
                label(
                    &p,
                    o + Vec2::new(1263., 550.) * s,
                    &hint,
                    14. * s,
                    Color32::from_rgb(245, 91, 47),
                    Align2::LEFT_CENTER,
                );
            }
            let _ = error;
        }
        paragraph(
            &p,
            box_at(o, s, 1263., 575., 280., 145.),
            &if rank == 0 {
                content_text::talent_description(state.class_id, &node, 1)
            } else if rank < node.max_rank && state.phase == survivors_core::Phase::Menu {
                format!(
                    "当前：{}\n下一等级：{}",
                    content_text::talent_description(state.class_id, &node, rank),
                    content_text::talent_description(state.class_id, &node, rank + 1)
                )
            } else {
                content_text::talent_description(state.class_id, &node, rank)
            },
            17. * s,
            GOLD,
        );
        if button(
            ui,
            box_at(o, s, 1263., 735., 75., 34.),
            "学习",
            s,
            false,
            profile.can_learn(node.index).is_ok() && state.phase == survivors_core::Phase::Menu,
            620,
        )
        .clicked()
        {
            intent.command = Some(Command::LearnTalent { index: node.index });
        }
        let can_unlearn = profile.can_unlearn(node.index).is_ok();
        if button(
            ui,
            box_at(o, s, 1350., 735., 75., 34.),
            "遗忘",
            s,
            false,
            can_unlearn && state.phase == survivors_core::Phase::Menu,
            621,
        )
        .clicked()
        {
            intent.command = Some(Command::UnlearnTalent { index: node.index });
        }
        if state.phase == survivors_core::Phase::Menu && rank > 0 && !can_unlearn {
            paragraph(
                &p,
                box_at(o, s, 1263., 793., 280., 46.),
                "其它已学天赋依赖此点，无法遗忘。请先遗忘依赖它的天赋。",
                14. * s,
                Color32::from_rgb(245, 91, 47),
            );
        }
    }
    fn gear_icon(&self, p: &egui::Painter, id: GearId, r: Rect) {
        self.gear_icon_tinted(p, id, r, Color32::WHITE);
    }
    pub(crate) fn gear_icon_tinted(&self, p: &egui::Painter, id: GearId, r: Rect, tint: Color32) {
        if let Some(icon) = self.gear_icons.get(&id) {
            self.icon(p, icon, r, tint);
        }
    }
    fn icon(&self, p: &egui::Painter, name: &str, r: Rect, tint: Color32) {
        if let Some(icon) = self.icons.get(name) {
            p.image(
                icon.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                tint,
            );
        }
    }
}
fn spell_amulet_catalog() -> &'static [serde_json::Value] {
    static CATALOG: OnceLock<Vec<serde_json::Value>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("survivors_ui/original-spell-amulets.json"))
            .expect("original spell necklace catalog")
    })
}
fn codex_item_description(id: survivors_core::JewelryId) -> String {
    // The read-only core preview owns initial value and fixed necklace quality.
    crate::ui::equipment_ui::item_description(id.initial_item(if id.index() >= 39 { 4 } else { 0 }))
}
const DROP_ZONES: [(&str, u8); 12] = [
    ("elwynn", 0),
    ("duskwood", 0),
    ("wsg", 1),
    ("ungoro", 1),
    ("ab", 2),
    ("feralas", 2),
    ("arena", 3),
    ("sm", 3),
    ("av", 5),
    ("brm", 5),
    ("aq", 4),
    ("naxx", 4),
];
fn quality_name(q: u8) -> &'static str {
    content_text::quality_name(q)
}
fn quality_zones(q: u8) -> String {
    let [first, second] = [
        [RegionId::Elwynn, RegionId::Duskwood],
        [RegionId::WarsongGulch, RegionId::Ungoro],
        [RegionId::ArathiBasin, RegionId::Feralas],
        [RegionId::GurubashiArena, RegionId::ScarletMonastery],
        [RegionId::AhnQiraj, RegionId::Naxxramas],
        [RegionId::AlteracValley, RegionId::BlackrockMountain],
    ][q as usize];
    format!(
        "{} · {}",
        content_text::region_name(first),
        content_text::region_name(second)
    )
}
fn section_title(p: &egui::Painter, o: Pos2, s: f32, x: f32, y: f32, title: &str, width: f32) {
    let color = GOLD.gamma_multiply(0.24);
    for (a, b) in [(x - width * 0.5, x - 54.), (x + 54., x + width * 0.5)] {
        p.line_segment(
            [o + Vec2::new(a, y) * s, o + Vec2::new(b, y) * s],
            Stroke::new(s, color),
        );
    }
    label(
        p,
        o + Vec2::new(x, y) * s,
        title,
        23. * s,
        GOLD,
        Align2::CENTER_CENTER,
    );
}
fn collection_progress(p: &egui::Painter, r: Rect, value: usize, max: usize, s: f32) {
    p.rect_filled(r, 3. * s, Color32::BLACK);
    p.rect_stroke(
        r,
        3. * s,
        Stroke::new(s, DIM.gamma_multiply(0.4)),
        egui::StrokeKind::Inside,
    );
    p.rect_filled(
        Rect::from_min_size(
            r.min,
            Vec2::new(r.width() * value as f32 / max.max(1) as f32, r.height()),
        ),
        2. * s,
        GOLD,
    );
    label(
        p,
        r.right_top() - Vec2::new(0., 12. * s),
        &format!("{value} / {max}"),
        13. * s,
        GOLD,
        Align2::RIGHT_CENTER,
    );
}
pub(crate) fn gear_total_description(state: &Snapshot) -> String {
    let mut totals = [0f32; 13];
    for id in state.gear.equipped.iter().flatten() {
        for modifier in id.modifiers() {
            totals[modifier.tag as usize] += modifier.value;
        }
    }
    let labels = [
        "伤害",
        "急速",
        "最大生命值",
        "暴击几率",
        "暴击伤害",
        "移动速度",
        "伤害减免",
        "每秒生命值",
        "拾取范围",
        "金币",
        "效果范围",
        "目标数",
        "回响",
    ];
    totals
        .into_iter()
        .enumerate()
        .filter(|(_, v)| *v != 0.)
        .map(|(i, value)| {
            if i == 7 {
                format!("+{value:.1} {}", labels[i])
            } else if matches!(i, 2 | 11) {
                format!("+{value:.0} {}", labels[i])
            } else {
                format!("+{:.0}% {}", value * 100., labels[i])
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}
pub fn quality(q: u8) -> Color32 {
    match q {
        0 => Color32::from_rgb(224, 224, 224),
        1 => Color32::from_rgb(30, 255, 0),
        2 => Color32::from_rgb(0, 143, 255),
        3 | 5 => Color32::from_rgb(175, 75, 239),
        _ => Color32::from_rgb(255, 146, 22),
    }
}
fn item_name(id: GearId) -> String {
    content_text::gear_name(id)
}
fn gear_description(id: GearId) -> String {
    content_text::note_untranslated(&format!("gear.{}.description", id.raw()));
    id.modifiers()
        .iter()
        .map(|m| {
            let value = m.value
                * if matches!(m.tag, 2 | 7 | 11) {
                    1.
                } else {
                    100.
                };
            format!(
                "{} +{}{}",
                [
                    "伤害",
                    "急速",
                    "生命",
                    "暴击",
                    "暴击伤害",
                    "速度",
                    "减伤",
                    "回复",
                    "拾取",
                    "金币",
                    "范围",
                    "目标数",
                    "回响"
                ][m.tag as usize],
                if m.tag == 7 {
                    format!("{value:.2}")
                } else {
                    format!("{value:.0}")
                },
                if m.tag == 7 {
                    "/秒"
                } else if matches!(m.tag, 2 | 11) {
                    ""
                } else {
                    "%"
                }
            )
        })
        .collect::<Vec<_>>()
        .join("  ")
}

struct SourceGearDrop {
    boss: survivors_core::BossId,
    time: f32,
    gear: GearId,
    chance: f32,
}
fn source_gear_drops(class: ClassId, region: RegionId) -> Vec<SourceGearDrop> {
    survivors_core::Config::for_content(class, region)
        .bosses
        .into_iter()
        .flat_map(|boss| {
            region
                .gear_drops_for_boss(class, boss.id)
                .into_iter()
                .map(move |(gear, chance)| SourceGearDrop {
                    boss: boss.id,
                    time: boss.spawn_seconds,
                    gear,
                    chance,
                })
        })
        .collect()
}

fn talent_node_rect_for(class: ClassId, o: Pos2, s: f32, index: usize) -> Option<Rect> {
    let node = talents_for_class(class).get(index)?;
    let center = o + Vec2::new(
        97. + node.tree as f32 * 402. + node.column as f32 * 88.,
        198. + node.row as f32 * 74.,
    ) * s;
    Some(Rect::from_center_size(center, Vec2::splat(43. * s)))
}

fn box_at(o: Pos2, s: f32, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(o + Vec2::new(x, y) * s, Vec2::new(w, h) * s)
}
fn panel(p: &egui::Painter, r: Rect, s: f32) {
    p.rect_filled(r, 10. * s, Color32::from_rgb(14, 11, 6));
    p.rect_stroke(
        r,
        10. * s,
        Stroke::new(s, Color32::from_rgb(109, 83, 28)),
        egui::StrokeKind::Inside,
    );
}
fn label(p: &egui::Painter, at: Pos2, text: &str, size: f32, color: Color32, align: Align2) {
    p.text(at, align, text, FontId::proportional(size), color);
}
fn paragraph(p: &egui::Painter, r: Rect, text: &str, size: f32, color: Color32) {
    let galley = p.layout(text.into(), FontId::proportional(size), color, r.width());
    p.with_clip_rect(r).galley(r.min, galley, Color32::WHITE);
}
fn button(
    ui: &mut egui::Ui,
    r: Rect,
    text: &str,
    s: f32,
    selected: bool,
    enabled: bool,
    id: usize,
) -> egui::Response {
    let response = ui.interact(
        r,
        ui.id().with(("armory-button", id)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    p.rect_filled(
        r,
        4. * s,
        if selected {
            Color32::from_rgb(48, 12, 9)
        } else {
            Color32::from_rgb(9, 7, 4)
        },
    );
    p.rect_stroke(
        r,
        4. * s,
        Stroke::new(
            s,
            if selected || response.hovered() {
                GOLD
            } else {
                Color32::from_rgb(91, 68, 23)
            },
        ),
        egui::StrokeKind::Inside,
    );
    label(
        p,
        r.center(),
        text,
        16. * s,
        if enabled {
            GOLD
        } else {
            DIM.gamma_multiply(0.35)
        },
        Align2::CENTER_CENTER,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::MAGE_TALENTS;

    fn warrior_sim() -> survivors_core::Simulation {
        let mut sim = survivors_core::Simulation::with_config(
            19,
            survivors_core::Config::for_content(ClassId::Warrior, RegionId::Duskwood),
        );
        let mut talents = survivors_core::TalentProfileSnapshot::for_class(ClassId::Warrior);
        talents.total_xp = 10_000;
        sim.restore_talents(talents).unwrap();
        sim
    }

    #[test]
    fn rotation_buttons_turn_while_held_and_stop_on_release_at_both_frame_rates() {
        for hz in [30, 60] {
            for (x, sign) in [(718.5, -1.), (896.5, 1.)] {
                let ctx = egui::Context::default();
                let mut armory = ArmoryUi::empty();
                armory.open_tab(0);
                armory.rotation = 3.;
                let sim = warrior_sim();
                let at = Pos2::new(x, 830.5);
                let dt = 1. / hz as f64;
                frame_output_at(&ctx, &mut armory, &sim, vec![], Some(0.));
                frame_output_at(
                    &ctx,
                    &mut armory,
                    &sim,
                    vec![egui::Event::PointerMoved(at)],
                    Some(dt),
                );
                frame_output_at(
                    &ctx,
                    &mut armory,
                    &sim,
                    vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    Some(dt * 2.),
                );
                let after_press = armory.rotation;
                for frame in 3..=hz + 2 {
                    frame_output_at(&ctx, &mut armory, &sim, vec![], Some(dt * frame as f64));
                }
                assert!(
                    ((armory.rotation - after_press) * sign - 1.8).abs() < 0.02,
                    "held turn must advance by elapsed UI time at {hz} Hz: {} -> {}",
                    after_press,
                    armory.rotation
                );
                let before_release = armory.rotation;
                frame_output_at(
                    &ctx,
                    &mut armory,
                    &sim,
                    vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    Some(dt * (hz + 3) as f64),
                );
                frame_output_at(&ctx, &mut armory, &sim, vec![], Some(dt * (hz + 4) as f64));
                assert_eq!(
                    armory.rotation, before_release,
                    "release must not add a click jump"
                );
                assert_eq!(sim.snapshot().phase, survivors_core::Phase::Menu);
            }
        }
    }

    #[test]
    fn armory_pages_present_without_a_transparent_first_frame_or_reopen_fade() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let mut ui = ArmoryUi::empty();
        let sim = warrior_sim();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.));
        for (index, time) in [(0, 0.), (4, 0.01), (0, 0.02), (4, 0.03)] {
            ui.open_tab(index);
            let (_, output) = frame_output_at(&ctx, &mut ui, &sim, vec![], Some(time));
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Rect(rect) if rect.rect == screen && rect.fill == Color32::from_rgb(6, 5, 3))));
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.job.text == "军械库" && text.opacity_factor == 1.)));
            // Actually omit the page for a frame, as returning to the menu does.
            ui.open = false;
            let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        }
    }
    fn class_talent_position(class: ClassId, index: usize) -> Pos2 {
        ArmoryUi::talent_node_bounds_for_class(
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.)),
            class,
            index,
        )
        .unwrap()
        .center()
    }

    #[test]
    fn warrior_all_forty_talents_hover_immediately_and_use_distinct_bounds() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let sim = warrior_sim();
        let before = sim.snapshot().talents;
        frame(&ctx, &mut ui, &sim, vec![]);
        frame(&ctx, &mut ui, &sim, vec![]);
        let nodes = talents_for_class(ClassId::Warrior);
        assert_eq!(nodes.len(), 40);
        let mut centers = Vec::new();
        for node in nodes {
            let at = class_talent_position(ClassId::Warrior, node.index);
            assert!(!centers.contains(&at), "overlapping talent nodes");
            centers.push(at);
            let (command, output) =
                frame_output(&ctx, &mut ui, &sim, vec![egui::Event::PointerMoved(at)]);
            assert!(command.is_none());
            assert_eq!(ui.talent_preview_index(), Some(node.index));
            assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,
                egui::epaint::Shape::Text(text) if text.pos.x>=1260. && text.galley.job.text==node.name_zh)));
        }
        assert_eq!(ui.talent_hover.len(), 40);
        assert_eq!(ui.selected_talent, 39);
        assert_eq!(sim.snapshot().talents, before);
        assert!(
            ArmoryUi::talent_node_bounds_for_class(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.)),
                ClassId::Mage,
                39
            )
            .is_none()
        );
    }

    #[test]
    fn warrior_clicks_obey_own_prerequisites_and_keep_three_loadouts_separate() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let mut sim = warrior_sim();
        assert!(
            click(
                &ctx,
                &mut ui,
                &sim,
                class_talent_position(ClassId::Warrior, 39)
            )
            .is_none()
        );
        for _ in 0..5 {
            let cmd = click(
                &ctx,
                &mut ui,
                &sim,
                class_talent_position(ClassId::Warrior, 0),
            )
            .unwrap();
            assert_eq!(cmd, Command::LearnTalent { index: 0 });
            sim.command(cmd).unwrap();
        }
        let cmd = click(
            &ctx,
            &mut ui,
            &sim,
            class_talent_position(ClassId::Warrior, 2),
        )
        .unwrap();
        sim.command(cmd).unwrap();
        assert!(
            click_button(
                &ctx,
                &mut ui,
                &sim,
                class_talent_position(ClassId::Warrior, 0),
                egui::PointerButton::Secondary
            )
            .is_none()
        );
        let cmd = click(&ctx, &mut ui, &sim, Pos2::new(1393., 145.)).unwrap();
        assert_eq!(cmd, Command::SelectTalentLoadout { index: 1 });
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.spent_points, 0);
        assert_eq!(sim.snapshot().talents.profile.loadouts[0][2], 1);
        let cmd = click(
            &ctx,
            &mut ui,
            &sim,
            class_talent_position(ClassId::Warrior, 26),
        )
        .unwrap();
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.profile.loadouts[1][26], 1);
        assert_eq!(sim.snapshot().talents.profile.loadouts[2][26], 0);
        let cmd = click_button(
            &ctx,
            &mut ui,
            &sim,
            class_talent_position(ClassId::Warrior, 26),
            egui::PointerButton::Secondary,
        )
        .unwrap();
        assert_eq!(cmd, Command::UnlearnTalent { index: 26 });
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.spent_points, 0);
    }

    #[test]
    fn switching_class_discards_selection_glow_and_pressed_talent_binding() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let warrior = warrior_sim();
        frame(&ctx, &mut ui, &warrior, vec![]);
        frame(&ctx, &mut ui, &warrior, vec![]);
        ui.selected_gear = GearId::from_parts_for_class(ClassId::Warrior, 0, 1);
        ui.selected_zone = 1;
        ui.selected_codex = Some("legendary:cleave".into());
        let at = class_talent_position(ClassId::Warrior, 0);
        frame(
            &ctx,
            &mut ui,
            &warrior,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let mut mage = survivors_core::Simulation::new(20);
        mage.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 175,
            ..Default::default()
        })
        .unwrap();
        let before = mage.snapshot().talents;
        assert!(
            frame(
                &ctx,
                &mut ui,
                &mage,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE
                }]
            )
            .is_none()
        );
        assert_eq!(ui.bound_content, Some((ClassId::Mage, RegionId::Elwynn)));
        assert_eq!(ui.selected_gear, None);
        assert_eq!(ui.selected_codex, None);
        assert_eq!(ui.selected_zone, 0);
        assert_eq!(mage.snapshot().talents, before);
        let cmd = click(
            &ctx,
            &mut ui,
            &mage,
            class_talent_position(ClassId::Mage, 0),
        )
        .unwrap();
        assert_eq!(cmd, Command::LearnTalent { index: 0 });
    }

    #[test]
    fn codex_is_complete_and_browsing_does_not_discover_or_grant_items() {
        assert_eq!(spell_amulet_catalog().len(), 103);
        assert_eq!(
            spell_amulet_catalog()
                .iter()
                .filter(|row| row["class_key"] == "mage")
                .count(),
            13
        );
        let mut ui = ArmoryUi::empty();
        let ring = survivors_core::JewelryId::from_key("accuria").unwrap();
        ui.set_discoveries(&[ring]);
        let discovered = ui.discoveries.clone();
        let sim = survivors_core::Simulation::new(1);
        let before = sim.snapshot();
        let ctx = egui::Context::default();
        ui.open_tab(3);
        assert!(click(&ctx, &mut ui, &sim, Pos2::new(330., 188.)).is_none());
        assert_eq!(ui.selected_codex.as_deref(), Some("legendary:cleave"));
        assert_eq!(ui.discoveries, discovered);
        assert_eq!(sim.snapshot().equipment, before.equipment);
        assert_eq!(sim.snapshot().gear, before.gear);
    }
    fn frame(
        ctx: &egui::Context,
        ui_state: &mut ArmoryUi,
        sim: &survivors_core::Simulation,
        events: Vec<egui::Event>,
    ) -> Option<Command> {
        frame_output(ctx, ui_state, sim, events).0
    }
    fn frame_output(
        ctx: &egui::Context,
        ui_state: &mut ArmoryUi,
        sim: &survivors_core::Simulation,
        events: Vec<egui::Event>,
    ) -> (Option<Command>, egui::FullOutput) {
        frame_output_at(ctx, ui_state, sim, events, None)
    }
    fn frame_output_at(
        ctx: &egui::Context,
        ui_state: &mut ArmoryUi,
        sim: &survivors_core::Simulation,
        events: Vec<egui::Event>,
        time: Option<f64>,
    ) -> (Option<Command>, egui::FullOutput) {
        let mut command = None;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
                events,
                time,
                ..Default::default()
            },
            |ui| {
                let intent = ui_state.draw(ui, &sim.snapshot());
                if command.is_none() {
                    command = intent.command;
                }
            },
        );
        (command, output)
    }
    fn click(
        ctx: &egui::Context,
        ui: &mut ArmoryUi,
        sim: &survivors_core::Simulation,
        p: Pos2,
    ) -> Option<Command> {
        click_button(ctx, ui, sim, p, egui::PointerButton::Primary)
    }
    fn click_button(
        ctx: &egui::Context,
        ui: &mut ArmoryUi,
        sim: &survivors_core::Simulation,
        p: Pos2,
        button: egui::PointerButton,
    ) -> Option<Command> {
        frame(ctx, ui, sim, vec![]);
        frame(ctx, ui, sim, vec![egui::Event::PointerMoved(p)]);
        frame(
            ctx,
            ui,
            sim,
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            ctx,
            ui,
            sim,
            vec![egui::Event::PointerButton {
                pos: p,
                button,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    }
    fn talent_position(index: usize) -> Pos2 {
        let n = MAGE_TALENTS[index];
        Pos2::new(
            40. + n.tree as f32 * 402. + 57. + n.column as f32 * 88.,
            198. + n.row as f32 * 74.,
        )
    }
    #[test]
    fn talent_hover_immediately_previews_details_without_commands_or_delay() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let mut sim = survivors_core::Simulation::new(7);
        sim.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 175,
            ..Default::default()
        })
        .unwrap();
        let before = sim.snapshot().talents;
        // Finish the egui Area's initial size/visibility pass. This is layout
        // warmup, not a hover timer; each subsequent move previews immediately.
        frame(&ctx, &mut ui, &sim, vec![]);
        frame(&ctx, &mut ui, &sim, vec![]);
        // One PointerMoved frame, with no button event or tooltip-delay wait.
        // Include a locked node: its explanation must still be previewable.
        for index in [13, 2, 26] {
            let (command, output) = frame_output(
                &ctx,
                &mut ui,
                &sim,
                vec![egui::Event::PointerMoved(talent_position(index))],
            );
            assert!(command.is_none());
            assert_eq!(ui.talent_preview_index(), Some(index));
            let details: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) if text.pos.x >= 1260. => {
                        Some(text.galley.job.text.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert!(details.contains(&MAGE_TALENTS[index].name_zh));
            assert!(details.contains(&MAGE_TALENTS[index].description(1).as_str()));
            assert!(!details.iter().any(|text| text.contains("左键学习")));
            assert_eq!(sim.snapshot().talents, before);
        }
        assert!(
            frame(
                &ctx,
                &mut ui,
                &sim,
                vec![egui::Event::PointerMoved(Pos2::new(1500., 850.))]
            )
            .is_none()
        );
        assert_eq!(ui.talent_preview_index(), Some(26));
        assert!(frame(&ctx, &mut ui, &sim, vec![egui::Event::PointerGone]).is_none());
        assert_eq!(ui.talent_preview_index(), Some(26));
        assert_eq!(sim.snapshot().talents, before);
    }
    #[test]
    fn talent_hover_on_open_does_not_require_a_second_pointer_move() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let sim = survivors_core::Simulation::new(7);
        assert!(
            frame(
                &ctx,
                &mut ui,
                &sim,
                vec![egui::Event::PointerMoved(talent_position(26))]
            )
            .is_none()
        );
        // The new Area resolves its first layout, then the parked pointer is
        // recognized automatically, with no new movement or click required.
        assert!(frame(&ctx, &mut ui, &sim, vec![]).is_none());
        assert!(frame(&ctx, &mut ui, &sim, vec![]).is_none());
        assert_eq!(ui.talent_preview_index(), Some(26));
    }
    #[test]
    fn talent_hover_eases_and_fades_for_locked_and_max_rank_nodes() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let mut sim = survivors_core::Simulation::new(7);
        sim.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 10_000,
            ..Default::default()
        })
        .unwrap();
        for _ in 0..MAGE_TALENTS[13].max_rank {
            sim.command(Command::LearnTalent { index: 13 }).unwrap();
        }
        let before = sim.snapshot().talents;
        frame_output_at(&ctx, &mut ui, &sim, vec![], Some(0.));
        frame_output_at(&ctx, &mut ui, &sim, vec![], Some(0.01));
        for (i, index) in [2, 13].into_iter().enumerate() {
            let start = 1. + i as f64;
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.));
            let bounds = ArmoryUi::talent_node_bounds(screen, index).unwrap();
            assert!(
                frame_output_at(
                    &ctx,
                    &mut ui,
                    &sim,
                    vec![egui::Event::PointerMoved(bounds.center())],
                    Some(start)
                )
                .0
                .is_none()
            );
            assert_eq!(ui.talent_hover[index].sample(start), 0.);
            assert!(ui.talent_hover[index].sample(start + 0.08) > 0.5);
            frame_output_at(&ctx, &mut ui, &sim, vec![], Some(start + 0.2));
            assert_eq!(ui.talent_hover[index].sample(start + 0.2), 1.);
            assert_eq!(ArmoryUi::talent_node_bounds(screen, index), Some(bounds));
            frame_output_at(
                &ctx,
                &mut ui,
                &sim,
                vec![egui::Event::PointerMoved(Pos2::new(1500., 850.))],
                Some(start + 0.21),
            );
            assert_eq!(ui.talent_hover[index].to, 0.);
            assert!(ui.talent_hover[index].sample(start + 0.31) > 0.);
            assert!(ui.talent_hover[index].sample(start + 0.31) < 0.5);
            frame_output_at(&ctx, &mut ui, &sim, vec![], Some(start + 0.5));
            assert_eq!(ui.talent_hover[index].sample(start + 0.5), 0.);
            assert_eq!(ui.talent_preview_index(), Some(index));
            assert_eq!(sim.snapshot().talents, before);
        }
    }
    #[test]
    fn talent_icons_learn_on_left_and_forget_on_right_through_core() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let mut sim = survivors_core::Simulation::new(7);
        sim.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 175,
            ..Default::default()
        })
        .unwrap();
        let pos = talent_position(13);
        let cmd = click(&ctx, &mut ui, &sim, pos).unwrap();
        assert_eq!(cmd, Command::LearnTalent { index: 13 });
        assert_eq!(ui.selected_talent, 13);
        assert_eq!(sim.snapshot().talents.spent_points, 0);
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.spent_points, 1);
        assert!(frame(&ctx, &mut ui, &sim, vec![]).is_none());
        let cmd = click_button(&ctx, &mut ui, &sim, pos, egui::PointerButton::Secondary).unwrap();
        assert_eq!(cmd, Command::UnlearnTalent { index: 13 });
        assert_eq!(sim.snapshot().talents.spent_points, 1);
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.available_points, 2);
        assert!(click_button(&ctx, &mut ui, &sim, pos, egui::PointerButton::Secondary).is_none());
    }
    #[test]
    fn talent_icon_shortcuts_block_locked_learning_and_dependency_removal() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let mut sim = survivors_core::Simulation::new(7);
        sim.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 10_000,
            ..Default::default()
        })
        .unwrap();
        assert!(click(&ctx, &mut ui, &sim, talent_position(2)).is_none());
        for _ in 0..5 {
            sim.command(Command::LearnTalent { index: 0 }).unwrap();
        }
        sim.command(Command::LearnTalent { index: 2 }).unwrap();
        let before = sim.snapshot().talents;
        assert!(
            click_button(
                &ctx,
                &mut ui,
                &sim,
                talent_position(0),
                egui::PointerButton::Secondary
            )
            .is_none()
        );
        assert_eq!(sim.snapshot().talents, before);
        // The same rule remains authoritative if a caller bypasses the UI.
        assert_eq!(
            sim.command(Command::UnlearnTalent { index: 0 }),
            Err(survivors_core::CommandError::InvalidChoice)
        );
        assert_eq!(sim.snapshot().talents, before);
        let cmd = click_button(
            &ctx,
            &mut ui,
            &sim,
            talent_position(2),
            egui::PointerButton::Secondary,
        )
        .unwrap();
        sim.command(cmd).unwrap();
        let cmd = click_button(
            &ctx,
            &mut ui,
            &sim,
            talent_position(0),
            egui::PointerButton::Secondary,
        )
        .unwrap();
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.spent_points, 4);
    }
    #[test]
    fn talent_pointer_learn_switch_and_unlearn_commit_through_core() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(4);
        let mut sim = survivors_core::Simulation::new(7);
        sim.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 175,
            ..Default::default()
        })
        .unwrap();
        let cmd = click(&ctx, &mut ui, &sim, Pos2::new(1298., 750.)).unwrap();
        assert_eq!(cmd, Command::LearnTalent { index: 0 });
        assert_eq!(sim.snapshot().talents.spent_points, 0);
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.spent_points, 1);
        let cmd = click(&ctx, &mut ui, &sim, Pos2::new(1393., 145.)).unwrap();
        assert_eq!(cmd, Command::SelectTalentLoadout { index: 1 });
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.spent_points, 0);
        assert_eq!(sim.snapshot().talents.profile.loadouts[0][0], 1);
        sim.command(Command::SelectTalentLoadout { index: 0 })
            .unwrap();
        let cmd = click(&ctx, &mut ui, &sim, Pos2::new(1380., 750.)).unwrap();
        assert_eq!(cmd, Command::UnlearnTalent { index: 0 });
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().talents.available_points, 2);
    }
    #[test]
    fn collection_allows_owned_gear_but_never_grants_locked_items() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        ui.open_tab(1);
        let mut sim = survivors_core::Simulation::new(8);
        let owned = GearId::from_parts(0, 1).unwrap();
        sim.restore_gear(survivors_core::GearProfileSnapshot {
            owned: vec![owned],
            equipped: [None; 10],
        })
        .unwrap();
        // Browsing a locked item is allowed; it cannot grant or equip the item.
        assert!(click(&ctx, &mut ui, &sim, Pos2::new(637., 200.)).is_none());
        assert!(click(&ctx, &mut ui, &sim, Pos2::new(1299., 391.)).is_none());
        // Selection is presentation state. Only the explicit details action
        // produces one core-owned equipment mutation.
        assert!(click(&ctx, &mut ui, &sim, Pos2::new(637., 264.)).is_none());
        let cmd = click(&ctx, &mut ui, &sim, Pos2::new(1299., 391.)).unwrap();
        assert_eq!(cmd, Command::EquipGear { id: owned });
        assert_eq!(sim.snapshot().gear.equipped[0], None);
        sim.command(cmd).unwrap();
        assert_eq!(sim.snapshot().gear.equipped[0], Some(owned));
    }
    #[test]
    fn in_run_talents_are_read_only_and_close_resumes_the_same_run() {
        let ctx = egui::Context::default();
        let mut ui = ArmoryUi::empty();
        let mut sim = survivors_core::Simulation::new(9);
        sim.restore_talents(survivors_core::TalentProfileSnapshot {
            total_xp: 175,
            ..Default::default()
        })
        .unwrap();
        sim.command(Command::LearnTalent { index: 0 }).unwrap();
        sim.command(Command::Start).unwrap();
        sim.command(Command::TogglePause).unwrap();
        ui.open_run_talents();
        let before = sim.snapshot();
        assert!(click(&ctx, &mut ui, &sim, Pos2::new(1298., 750.)).is_none());
        assert!(click(&ctx, &mut ui, &sim, talent_position(0)).is_none());
        assert!(
            click_button(
                &ctx,
                &mut ui,
                &sim,
                talent_position(0),
                egui::PointerButton::Secondary
            )
            .is_none()
        );
        let command = frame(
            &ctx,
            &mut ui,
            &sim,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .unwrap();
        assert_eq!(command, Command::TogglePause);
        assert!(!ui.is_open());
        sim.command(command).unwrap();
        let after = sim.snapshot();
        assert_eq!(after.phase, survivors_core::Phase::Playing);
        assert_eq!(after.run_id, before.run_id);
        assert_eq!(after.talents, before.talents);
        assert_eq!(after.elapsed, before.elapsed);
    }
}
