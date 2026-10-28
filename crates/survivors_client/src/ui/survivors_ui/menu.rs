//! Content browser for the next run. Selection is always the core snapshot;
//! catalog entries without a supported identity can be previewed, never started.
use super::menu_catalog::{CLASSES, REGIONS};
use super::*;
use crate::ui::content_text::{
    boss_name, class_name, gear_name, region_name, skill_name as menu_skill_name,
};
use survivors_core::{ClassId, GearId, RegionId};
use survivors_i18n as i18n;

const BLUE: Color32 = Color32::from_rgb(110, 209, 242);
const GREEN: Color32 = Color32::from_rgb(50, 235, 91);

pub(super) struct MenuLayout {
    pub origin: Pos2,
    pub scale: f32,
    pub class: Rect,
    pub hero: Rect,
    pub zone: Rect,
    pub start: Rect,
}
impl MenuLayout {
    pub fn new(screen: Rect) -> Self {
        // A contained design canvas keeps both 16:9 and 16:10 usable, including
        // compact windows; scroll containers own overflow, never the text size.
        let scale = (screen.width() / 1600.).min(screen.height() / 900.);
        let origin = screen.center() - Vec2::new(800., 450.) * scale;
        let at = |x, y, w, h| {
            Rect::from_min_size(origin + Vec2::new(x, y) * scale, Vec2::new(w, h) * scale)
        };
        Self {
            origin,
            scale,
            class: at(48., 130., 460., 636.),
            hero: at(530., 130., 536., 636.),
            zone: at(1088., 130., 460., 636.),
            start: at(604., 789., 392., 77.),
        }
    }
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(
            self.origin + Vec2::new(x, y) * self.scale,
            Vec2::new(w, h) * self.scale,
        )
    }
}

impl SurvivorsUi {
    /// An opaque, non-interactive base for the menu and its options modal.
    /// Paint outside an Area so its first sizing pass cannot expose the staging
    /// actor, and do not redraw menu buttons beneath the modal's input.
    pub(super) fn menu_backdrop(&self, ctx: &egui::Context, screen: Rect) {
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::new("azeroth_backdrop"),
        ));
        p.rect_filled(screen, 0., Color32::BLACK);
        if let Some(texture) = self.menu_art.image(menu_catalog::BACKGROUND) {
            let uv = cover_uv(self.menu_art.size(menu_catalog::BACKGROUND), screen.size());
            // Keep the source logo above the visible crop, as on the menu.
            let uv = uv.translate(Vec2::new(0., 1. - uv.max.y));
            p.image(texture, screen, uv, Color32::from_gray(126));
        }
        gradient(
            &p,
            screen,
            Color32::from_rgba_unmultiplied(0, 14, 23, 145),
            Color32::from_rgba_unmultiplied(0, 3, 5, 227),
        );
    }

    pub(super) fn menu(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        screen: Rect,
        _scale: f32,
        intent: &mut UiIntents,
    ) {
        let layout = MenuLayout::new(screen);
        let s = layout.scale;
        let p = ui.painter().clone();
        title(
            &p,
            layout.origin + Vec2::new(800., 53.) * s,
            slice("game.title"),
            49. * s,
        );
        let tabs = [
            i18n::text("menu.tab.character").into(),
            i18n::text("menu.tab.collection").into(),
            i18n::text("menu.tab.drops").into(),
            i18n::text("menu.tab.codex").into(),
            menu_format(
                "menu.talent_tab",
                &[("points", state.talents.available_points.to_string())],
            ),
        ];
        for (index, label) in tabs.iter().enumerate() {
            if menu_button(
                ui,
                layout.at(568. + index as f32 * 94., 87., 86., 31.),
                label,
                15. * s,
                ("menu-tab", index),
            )
            .clicked()
            {
                intent.open_armory = Some(index);
            }
        }
        if menu_button(
            ui,
            layout.at(1396., 18., 87., 30.),
            i18n::text("menu.options"),
            15. * s,
            "menu-settings",
        )
        .clicked()
        {
            intent.open_settings = true;
        }
        if menu_button(
            ui,
            layout.at(1493., 18., 55., 30.),
            i18n::text("menu.quit"),
            15. * s,
            "menu-quit",
        )
        .clicked()
        {
            intent.quit = true;
        }
        for panel in [layout.class, layout.hero, layout.zone] {
            menu_panel(&p, panel, s);
        }
        self.menu_classes(ui, state, layout.class, s, intent);
        self.menu_hero(ui, state, layout.hero, s, intent);
        self.menu_regions(ui, state, layout.zone, s, intent);
        let start = menu_format(
            "menu.enter_region",
            &[("region", region_name(state.region_id).into())],
        );
        let response = menu_button(ui, layout.start, "", 26. * s, "azeroth_main");
        title(
            &p,
            layout.start.center() - Vec2::new(0., 11. * s),
            &start,
            29. * s,
        );
        let subtitle = state.bosses.last().map_or_else(
            || i18n::text("menu.begin_adventure").into(),
            |boss| {
                menu_format(
                    "menu.final_boss_time",
                    &[
                        ("boss", boss_name(boss.id).into()),
                        ("time", clock(boss.spawn_seconds as u32)),
                    ],
                )
            },
        );
        text(
            &p,
            layout.start.center() + Vec2::new(0., 22. * s),
            &subtitle,
            14. * s,
            MUTED,
        );
        // Enter activates the focused control first (including tabs). A parked
        // focus on a class/region must never also enter a battlefield.
        if self.region_unlocked(state, state.region_id)
            && (response.clicked()
                || (pressed(ui.ctx(), egui::Key::Enter)
                    && ui.ctx().memory(|m| m.focused().is_none())))
        {
            intent.command = Some(Command::Start);
        }
        text(
            &p,
            layout.origin + Vec2::new(800., 883.) * s,
            i18n::text("menu.navigation_hint"),
            13. * s,
            MUTED,
        );
        self.evidence = serde_json::json!({
            "phase":"Menu", "structure":"catalog / character equipment / scrollable regions",
            "screen":[screen.width(),screen.height()], "scale":s,
            "panels":([layout.class,layout.hero,layout.zone].map(rect_evidence)),
            "start":rect_evidence(layout.start), "class_id":state.class_id.raw(),
            "region_id":state.region_id.raw(), "character_preview":self.equipment.armory.preview.is_some(),
            "playable_classes":ClassId::ALL.map(ClassId::raw), "playable_regions":RegionId::ALL.map(RegionId::raw),
            "skill_pool":state.class_id.skills().iter().map(|id| skill_name(*id)).collect::<Vec<_>>(),
            "equipment":state.gear.equipped.map(|id|id.map(GearId::raw)), "collection":state.gear.owned.len(),
            "talent_points":state.talents.available_points
        });
    }

    fn menu_classes(
        &self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        panel: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        let p = ui.painter().clone();
        heading(&p, panel, 29., i18n::text("menu.classes"), s);
        for (index, entry) in CLASSES.iter().enumerate() {
            let id = ClassId::from_raw(entry.raw);
            let selected = id == Some(state.class_id);
            let color = Color32::from_rgb(entry.color[0], entry.color[1], entry.color[2]);
            let r = Rect::from_min_size(
                panel.min
                    + Vec2::new(
                        119. + (index % 3) as f32 * 82.,
                        62. + (index / 3) as f32 * 92.,
                    ) * s,
                Vec2::splat(55. * s),
            );
            let response = ui.interact(
                r.expand(6. * s),
                egui::Id::new(("menu-class", entry.raw)),
                if id.is_some() {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let hovered = response.hovered() || response.has_focus();
            let glow = ui.ctx().animate_bool_with_time(
                egui::Id::new(("menu-class-glow", entry.raw)),
                selected || hovered,
                0.15,
            );
            icon_glow(&p, r, color, glow, s);
            self.menu_icon(
                &p,
                entry.icon,
                r,
                if id.is_some() {
                    Color32::WHITE
                } else {
                    Color32::from_gray(85)
                },
                s,
            );
            if selected {
                p.rect_stroke(
                    r.expand(3. * s),
                    4. * s,
                    Stroke::new(1.5 * s, color),
                    egui::StrokeKind::Outside,
                );
            }
            text(
                &p,
                r.center_bottom() + Vec2::new(0., 17. * s),
                entry.name(),
                15. * s,
                if selected {
                    color
                } else if id.is_some() {
                    PAPER
                } else {
                    MUTED.gamma_multiply(0.65)
                },
            );
            if response.clicked() {
                if let Some(id) = id.filter(|id| *id != state.class_id) {
                    intent.select_class = Some(id);
                }
            }
            if id.is_none() {
                response.on_hover_text(menu_format(
                    "menu.not_integrated",
                    &[("name", entry.name().into())],
                ));
            }
        }
        menu_separator(&p, panel, 337., s);
        let entry = CLASSES
            .iter()
            .find(|c| c.raw == state.class_id.raw())
            .expect("supported class in menu catalog");
        let color = Color32::from_rgb(entry.color[0], entry.color[1], entry.color[2]);
        left_text(
            &p,
            panel.min + Vec2::new(20., 366.) * s,
            entry.name(),
            23. * s,
            color,
        );
        wrapped(
            &p,
            Rect::from_min_size(
                panel.min + Vec2::new(20., 390.) * s,
                Vec2::new(420., 61.) * s,
            ),
            entry.blurb(),
            16. * s,
            PAPER,
        );
        for (i, (label, value)) in [
            (
                i18n::text("menu.health"),
                format!("{:.0}", state.hero.max_hp),
            ),
            (
                i18n::text("menu.initial_skill"),
                menu_skill_name(state.class_id.initial_skill()).into(),
            ),
            (
                i18n::text("menu.available_regions"),
                menu_format(
                    "menu.count",
                    &[
                        (
                            "current",
                            self.menu_progress
                                .as_ref()
                                .filter(|p| p.class_id == state.class_id)
                                .map_or(RegionId::ALL.len(), |p| p.unlocked_count as usize)
                                .to_string(),
                        ),
                        ("total", REGIONS.len().to_string()),
                    ],
                ),
            ),
        ]
        .iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                panel.min + Vec2::new(20. + i as f32 * 143., 456.) * s,
                Vec2::new(134., 49.) * s,
            );
            p.rect_filled(r, 5. * s, Color32::from_black_alpha(95));
            p.rect_stroke(
                r,
                5. * s,
                Stroke::new(s, GOLD.gamma_multiply(0.25)),
                egui::StrokeKind::Inside,
            );
            left_text(&p, r.min + Vec2::new(9., 14.) * s, label, 12. * s, MUTED);
            left_text(&p, r.min + Vec2::new(9., 35.) * s, value, 16. * s, PAPER);
        }
        left_text(
            &p,
            panel.min + Vec2::new(20., 528.) * s,
            i18n::text("menu.skill_pool"),
            13. * s,
            MUTED,
        );
        for (i, skill) in state.class_id.skills().iter().enumerate() {
            let r = Rect::from_min_size(
                panel.min
                    + Vec2::new(23. + (i % 10) as f32 * 41., 550. + (i / 10) as f32 * 42.) * s,
                Vec2::splat(32. * s),
            );
            self.icon(&p, UpgradeKind::Skill(*skill), r, s * 0.5);
            ui.interact(r, egui::Id::new(("menu-skill", i)), Sense::hover())
                .on_hover_text(menu_skill_name(*skill));
        }
    }

    fn menu_hero(
        &self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        panel: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        let p = ui.painter().clone();
        let preview = Rect::from_min_size(
            panel.min + Vec2::new(20., 22.) * s,
            Vec2::new(148., 185.) * s,
        );
        icon_glow(&p, preview, BLUE, 0.4, s);
        p.rect_filled(preview, 9. * s, Color32::from_rgb(3, 4, 4));
        if let Some(texture) = self.equipment.armory.preview {
            let uv = Rect::from_min_max(
                Pos2::new(crate::presentation::character_preview::PORTRAIT_U_MIN, 0.),
                Pos2::new(crate::presentation::character_preview::PORTRAIT_U_MAX, 1.),
            );
            p.image(texture, preview, uv, Color32::WHITE);
        } else if let Some(texture) = self.portrait {
            p.image(texture, preview.shrink(12. * s), full_uv(), Color32::WHITE);
        }
        left_text(
            &p,
            preview.min + Vec2::new(8., 12.) * s,
            i18n::text(
                if survivors_core::RaceId::from_raw(self.equipment.armory.appearance.race_id)
                    .unwrap_or_default()
                    .faction()
                    == survivors_core::RaceFaction::Alliance
                {
                    "menu.faction.alliance"
                } else {
                    "appearance.faction.horde"
                },
            ),
            12. * s,
            BLUE,
        );
        left_text(
            &p,
            panel.min + Vec2::new(190., 73.) * s,
            "Myth",
            32. * s,
            GOLD,
        );
        left_text(
            &p,
            panel.min + Vec2::new(190., 110.) * s,
            &menu_format(
                "menu.race_class",
                &[
                    (
                        "race",
                        content_text::race_name(
                            survivors_core::RaceId::from_raw(
                                self.equipment.armory.appearance.race_id,
                            )
                            .unwrap_or_default(),
                        )
                        .into(),
                    ),
                    ("class", class_name(state.class_id).into()),
                ],
            ),
            20. * s,
            BLUE,
        );
        left_text(
            &p,
            panel.min + Vec2::new(190., 138.) * s,
            i18n::text(if self.equipment.armory.appearance.sex == 0 {
                "appearance.sex.male"
            } else {
                "menu.sex.female"
            }),
            15. * s,
            MUTED,
        );
        self.menu_icon(
            &p,
            state.class_id.initial_skill().definition().icon,
            Rect::from_min_size(panel.min + Vec2::new(190., 161.) * s, Vec2::splat(33. * s)),
            Color32::WHITE,
            s,
        );
        left_text(
            &p,
            panel.min + Vec2::new(234., 179.) * s,
            menu_skill_name(state.class_id.initial_skill()),
            15. * s,
            PAPER,
        );
        heading(&p, panel, 230., i18n::text("menu.equipment"), s);
        let slots = state.class_id.gear_slot_count();
        for (i, item) in state.gear.equipped.iter().take(slots).enumerate() {
            let r = Rect::from_min_size(
                panel.min + Vec2::new(25. + i as f32 * (486. / slots as f32), 258.) * s,
                Vec2::splat(43. * s),
            );
            p.rect_filled(r, 4. * s, Color32::from_rgb(5, 5, 4));
            p.rect_stroke(
                r,
                4. * s,
                Stroke::new(s, MUTED.gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
            if let Some(id) = item {
                self.equipment
                    .armory
                    .gear_icon_tinted(&p, *id, r.shrink(s), Color32::WHITE);
            }
            let label = item.map_or_else(
                || menu_format("menu.gear_empty", &[("slot", gear_slot_name(i).into())]),
                |id| {
                    menu_format(
                        "menu.gear_item",
                        &[("slot", gear_slot_name(i).into()), ("item", gear_name(id))],
                    )
                },
            );
            let response = ui
                .interact(r, egui::Id::new(("menu-gear", i)), Sense::click())
                .on_hover_text(label);
            if response.clicked() {
                intent.open_armory = Some(0);
            }
        }
        let total = GearId::for_class(state.class_id).len();
        left_text(
            &p,
            panel.min + Vec2::new(23., 324.) * s,
            i18n::text("menu.tab.collection"),
            13. * s,
            MUTED,
        );
        p.text(
            panel.min + Vec2::new(513., 324.) * s,
            Align2::RIGHT_CENTER,
            menu_format(
                "menu.count",
                &[
                    ("current", state.gear.owned.len().to_string()),
                    ("total", total.to_string()),
                ],
            ),
            FontId::proportional(14. * s),
            GOLD,
        );
        let progress = Rect::from_min_size(
            panel.min + Vec2::new(23., 338.) * s,
            Vec2::new(490., 5.) * s,
        );
        p.rect_filled(progress, 2. * s, Color32::from_rgb(31, 26, 17));
        p.rect_filled(
            Rect::from_min_size(
                progress.min,
                Vec2::new(
                    progress.width() * state.gear.owned.len() as f32 / total.max(1) as f32,
                    progress.height(),
                ),
            ),
            2. * s,
            GOLD.gamma_multiply(0.7),
        );
        let stats = crate::ui::armory_ui::gear_total_description(state);
        wrapped(
            &p,
            Rect::from_min_size(
                panel.min + Vec2::new(23., 354.) * s,
                Vec2::new(490., 60.) * s,
            ),
            if stats.is_empty() {
                i18n::text("menu.no_gear_bonus")
            } else {
                &stats
            },
            14. * s,
            if stats.is_empty() { MUTED } else { GREEN },
        );
        for (i, (title, detail, tab)) in [
            (
                i18n::text("menu.armory"),
                i18n::text("menu.armory_detail").into(),
                0,
            ),
            (
                i18n::text("menu.talents"),
                menu_format(
                    "menu.talent_points",
                    &[
                        ("available", state.talents.available_points.to_string()),
                        ("earned", state.talents.earned_points.to_string()),
                    ],
                ),
                4,
            ),
        ]
        .iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                panel.min + Vec2::new(20. + i as f32 * 254., 424.) * s,
                Vec2::new(242., 55.) * s,
            );
            if menu_button(ui, r, "", 20. * s, ("menu-hero-action", i)).clicked() {
                intent.open_armory = Some(*tab);
            }
            text(&p, r.center() - Vec2::new(0., 9. * s), title, 23. * s, GOLD);
            text(
                &p,
                r.center() + Vec2::new(0., 15. * s),
                detail,
                12. * s,
                MUTED,
            );
        }
        menu_separator(&p, panel, 492., s);
        let racial = state.racial.definition;
        self.menu_icon(
            &p,
            racial.icon,
            Rect::from_min_size(panel.min + Vec2::new(23., 510.) * s, Vec2::splat(43. * s)),
            Color32::WHITE,
            s,
        );
        left_text(
            &p,
            panel.min + Vec2::new(80., 522.) * s,
            content_text::race_name(
                survivors_core::RaceId::from_raw(self.equipment.armory.appearance.race_id)
                    .unwrap_or_default(),
            ),
            22. * s,
            GOLD,
        );
        wrapped(
            &p,
            Rect::from_min_size(
                panel.min + Vec2::new(80., 545.) * s,
                Vec2::new(430., 77.) * s,
            ),
            &content_text::race_description(
                survivors_core::RaceId::from_raw(self.equipment.armory.appearance.race_id)
                    .unwrap_or_default(),
            ),
            15. * s,
            MUTED,
        );
    }

    fn menu_regions(
        &self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        panel: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        heading(ui.painter(), panel, 29., i18n::text("menu.regions"), s);
        let viewport = Rect::from_min_max(
            panel.min + Vec2::new(18., 57.) * s,
            panel.max - Vec2::new(18., 18.) * s,
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(viewport), |ui| {
            ui.set_clip_rect(viewport);
            egui::ScrollArea::vertical()
                .id_salt("menu-regions")
                .max_height(viewport.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7. * s;
                    for entry in REGIONS {
                        let identity=RegionId::from_raw(entry.raw);
                        let playable=identity.filter(|region|self.region_unlocked(state,*region));
                        let selected = identity == Some(state.region_id);
                        let (r, response) = ui.allocate_exact_size(
                            Vec2::new(
                                ui.available_width(),
                                if selected { 211. * s } else { 47. * s },
                            ),
                            if playable.is_some() {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        let p = ui.painter();
                        p.rect_filled(r, 5. * s, Color32::from_rgb(12, 13, 12));
                        if let Some(art) = self.menu_art.image(entry.art) {
                            p.image(
                                art,
                                r,
                                cover_uv(self.menu_art.size(entry.art), r.size()),
                                Color32::from_gray(if selected {
                                    110
                                } else if playable.is_some() {
                                    65
                                } else {
                                    35
                                }),
                            );
                        }
                        gradient(
                            p,
                            r,
                            Color32::from_black_alpha(if selected { 90 } else { 150 }),
                            Color32::from_black_alpha(222),
                        );
                        let hover = response.hovered() || response.has_focus();
                        p.rect_stroke(
                            r,
                            5. * s,
                            Stroke::new(
                                if selected { 1.8 * s } else { s },
                                if selected {
                                    GOLD
                                } else if hover {
                                    MUTED
                                } else {
                                    GOLD.gamma_multiply(0.2)
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        left_text(
                            p,
                            r.min + Vec2::new(13., if selected { 25. } else { 16. }) * s,
                            entry.name(),
                            if selected { 23. * s } else { 18. * s },
                            if playable.is_some() {
                                GOLD
                            } else {
                                MUTED.gamma_multiply(0.7)
                            },
                        );
                        if selected {
                            left_text(
                                p,
                                r.min + Vec2::new(13., 52.) * s,
                                entry.subtitle(),
                                16. * s,
                                Color32::from_rgb(233, 161, 112),
                            );
                            wrapped(
                                p,
                                Rect::from_min_size(
                                    r.min + Vec2::new(13., 69.) * s,
                                    Vec2::new(r.width() - 26. * s, 59. * s),
                                ),
                                entry.blurb(),
                                14. * s,
                                PAPER,
                            );
                            for (i, boss) in state.bosses.iter().enumerate() {
                                let column = i % 2;
                                let position = r.min
                                    + Vec2::new(
                                        13. + column as f32 * (r.width() / s - 26.) * 0.5,
                                        140. + (i / 2) as f32 * 24.,
                                    ) * s;
                                left_text(
                                    p,
                                    position,
                                    &menu_format("menu.boss_time", &[("time", clock(boss.spawn_seconds as u32)), ("boss", boss_name(boss.id).into())]),
                                    13. * s,
                                    if i + 1 == state.bosses.len() {
                                        GOLD
                                    } else {
                                        Color32::from_rgb(217, 164, 114)
                                    },
                                );
                            }
                        } else {
                            left_text(
                                p,
                                r.min + Vec2::new(13., 35.) * s,
                                if playable.is_some() {
                                    i18n::text("menu.five_bosses")
                                } else {
                                    i18n::text("menu.region_locked")
                                },
                                11. * s,
                                if playable.is_some() {
                                    MUTED
                                } else {
                                    MUTED.gamma_multiply(0.6)
                                },
                            );
                        }
                        if playable.is_some() {
                            p.text(
                                r.right_top() + Vec2::new(-12., 18.) * s,
                                Align2::RIGHT_CENTER,
                                if selected { i18n::text("menu.selected") } else { i18n::text("menu.available") },
                                FontId::proportional(11. * s),
                                if selected { GREEN } else { MUTED },
                            );
                        }
                        if response.clicked() {
                            if let Some(region) = playable.filter(|id| *id != state.region_id) {
                                intent.select_region = Some(region);
                            }
                        }
                        if playable.is_none() {
                            let previous=RegionId::from_raw(entry.raw.saturating_sub(1));
                            if let Some(previous)=previous {
                                let rules=survivors_core::Config::for_content(state.class_id,previous);
                                if let Some(boss)=rules.bosses.last() {
                                    response.on_hover_text(menu_format("{zone} is locked: a {class} opens it by defeating {boss} in {prev}.", &[("zone",entry.name().into()),("class",class_name(state.class_id).into()),("prev",region_name(previous).into()),("boss",boss_name(boss.id).into())]));
                                }
                            }
                        }
                    }
                });
        });
    }

    fn menu_icon(&self, p: &egui::Painter, name: &str, r: Rect, tint: Color32, s: f32) {
        p.rect_filled(r.expand(2. * s), 4. * s, Color32::from_rgb(7, 8, 8));
        p.rect_stroke(
            r.expand(2. * s),
            4. * s,
            Stroke::new(
                2. * s,
                Color32::from_rgb(104, 110, 105).gamma_multiply(if tint == Color32::WHITE {
                    1.
                } else {
                    0.5
                }),
            ),
            egui::StrokeKind::Inside,
        );
        if let Some(texture) = self
            .menu_art
            .image(name)
            .or_else(|| self.icons.get(name).map(|t| t.id()))
        {
            p.image(texture, r, full_uv(), tint);
        }
    }
}

// Text lookup is independent of simulation state and of menu catalog artwork.
fn menu_format(key: &str, values: &[(&str, String)]) -> String {
    i18n::format(key, values).unwrap_or_else(|_| i18n::text("menu.text_unavailable").to_owned())
}
fn gear_slot_name(slot: usize) -> &'static str {
    i18n::text(&format!("menu.gear_slot.{slot}"))
}

fn rect_evidence(r: Rect) -> [f32; 4] {
    [r.min.x, r.min.y, r.max.x, r.max.y]
}
fn left_text(p: &egui::Painter, position: Pos2, label: &str, size: f32, color: Color32) {
    p.text(
        position,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(size),
        color,
    );
}
fn wrapped(p: &egui::Painter, r: Rect, label: &str, size: f32, color: Color32) {
    let galley = p.layout(
        label.to_owned(),
        FontId::proportional(size),
        color,
        r.width(),
    );
    p.with_clip_rect(p.clip_rect().intersect(r))
        .galley(r.min, galley, color);
}
fn heading(p: &egui::Painter, panel: Rect, y: f32, label: &str, s: f32) {
    let center = panel.center_top() + Vec2::new(0., y) * s;
    for sign in [-1., 1.] {
        p.line_segment(
            [
                center + Vec2::new(sign * 48. * s, 0.),
                center + Vec2::new(sign * (panel.width() * 0.5 - 20. * s), 0.),
            ],
            Stroke::new(s, GOLD.gamma_multiply(0.28)),
        );
    }
    text(p, center, label, 23. * s, GOLD);
}
fn icon_glow(p: &egui::Painter, r: Rect, color: Color32, amount: f32, s: f32) {
    for i in (1..=8).rev() {
        p.rect_filled(
            r.expand(i as f32 * 2.4 * s),
            8. * s,
            color.gamma_multiply(0.012 * amount),
        );
    }
}
fn cover_uv(size: Vec2, rect: Vec2) -> Rect {
    let ratio = (rect.x / rect.y) / (size.x / size.y).max(0.001);
    let visible = if ratio < 1. {
        Vec2::new(ratio, 1.)
    } else {
        Vec2::new(1., 1. / ratio)
    };
    Rect::from_center_size(Pos2::new(0.5, 0.5), visible)
}
fn menu_button(
    ui: &mut egui::Ui,
    r: Rect,
    label: &str,
    size: f32,
    id: impl std::hash::Hash,
) -> egui::Response {
    let id = egui::Id::new(id);
    let response = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let glow = ui.ctx().animate_bool_with_time(
        id.with("glow"),
        response.hovered() || response.has_focus(),
        0.14,
    );
    let p = ui.painter();
    p.rect_filled(r, 4., Color32::from_rgb((49. + glow * 20.) as u8, 14, 10));
    p.rect_stroke(
        r,
        4.,
        Stroke::new(1.2_f32, GOLD.gamma_multiply(0.55 + 0.4 * glow)),
        egui::StrokeKind::Inside,
    );
    // Only colour changes on hover. Neither glyph size nor layout moves.
    text(p, r.center(), label, size, GOLD);
    response
}

#[cfg(test)]
mod tests;
