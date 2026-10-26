//! Snapshot-only Azeroth Survivors overlay. Reference: the user's level-up screen;
//! quality and upgrade descriptions are supplied by survivors_core, never inferred
//! from a visual colour. Original WoW icons are read from the user's MPQ install.

use benilla_formats::Chain;
use myth::egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::{collections::BTreeMap, error::Error, path::Path};
use survivors_core::{
    Command, Phase, SkillId, Snapshot, UpgradeAction, UpgradeChoice, UpgradeKind, UpgradeRarity,
};

mod battlefield_hud;
pub(crate) mod choice_motion;
pub(crate) mod native_cards;
pub(crate) mod texts;
use choice_motion::{Action as ChoiceAction, ChoiceMotion};
use texts::{original as tr, slice, substitute};

pub type UiIntents = crate::ui::Intent;
const GOLD: Color32 = Color32::from_rgb(246, 207, 111);
const MUTED: Color32 = Color32::from_rgb(166, 151, 108);
const PAPER: Color32 = Color32::from_rgb(224, 218, 192);

pub struct SurvivorsUi {
    battlefield_hud: battlefield_hud::BattlefieldHud,
    equipment: crate::equipment_ui::EquipmentUi,
    icons: BTreeMap<&'static str, egui::TextureHandle>,
    portrait: Option<egui::TextureId>,
    focus: usize,
    keyboard_focus: bool,
    motion: ChoiceMotion,
    revision: Option<u64>,
    input_frame: u64,
    evidence: serde_json::Value,
    character_rect: Option<Rect>,
    control_hint: String,
}

impl SurvivorsUi {
    pub fn content_changed(&mut self) {
        self.focus = 0;
        self.revision = None;
        self.motion = ChoiceMotion::default();
        self.equipment.armory.content_changed();
    }

    pub fn configure_hud_profile(&mut self, profile: &Path) -> Result<(), String> {
        self.battlefield_hud.configure_profile(profile)
    }
    pub fn persist_hud_layout(&mut self) -> Result<(), String> {
        self.battlefield_hud.persist()
    }
    /// Feed drained core events once outside layout, including duplicate loot.
    pub fn observe_events(&mut self, state: &Snapshot, events: &[survivors_core::Event], dt: f32) {
        self.battlefield_hud.observe(state, events, dt);
    }
    pub fn set_control_hint(&mut self, text: String) {
        self.control_hint = text;
    }
    pub fn set_discoveries(&mut self, ids: &[survivors_core::JewelryId]) {
        self.equipment.armory.set_discoveries(ids);
    }
    pub fn set_preview(&mut self, id: egui::TextureId) {
        self.equipment.armory.preview = Some(id);
    }
    pub fn set_character_rect(&mut self, rect: Option<Rect>) {
        self.character_rect = rect;
    }
    pub fn preview_visible(&self) -> bool {
        self.character_rect.is_some() || self.equipment.armory_open()
    }
    pub fn preview_rotation(&self) -> f32 {
        self.equipment.armory.rotation
    }
    pub fn open_armory(&mut self, tab: usize) {
        self.equipment.armory.open_tab(tab);
    }
    pub fn open_run_talents(&mut self) {
        self.equipment.armory.open_run_talents();
    }
    pub fn new(ctx: &egui::Context, data: &Path) -> Result<Self, Box<dyn Error>> {
        let chain = Chain::open(data)?;
        let mut icons = BTreeMap::new();
        let names = SkillId::ALL
            .into_iter()
            .map(|id| id.definition().icon)
            .chain(["Spell_Holy_Heal02"]);
        for name in names
            .into_iter()
            .chain(["Spell_Fire_FlameBolt", "INV_Misc_Map_01"])
        {
            let path = format!("Interface\\Icons\\{name}.blp");
            let bytes = chain.read(&path)?;
            let decoded = benilla_blp::decode(&bytes)?;
            let mip = decoded.mips.first().ok_or("empty icon mip chain")?;
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [mip.width as usize, mip.height as usize],
                &mip.rgba,
            );
            icons.insert(
                name,
                ctx.load_texture(
                    format!("azeroth:{name}"),
                    image,
                    egui::TextureOptions::LINEAR,
                ),
            );
        }
        Ok(Self {
            battlefield_hud: battlefield_hud::BattlefieldHud::default(),
            equipment: crate::equipment_ui::EquipmentUi::new(ctx, data)?,
            icons,
            portrait: None,
            focus: 0,
            keyboard_focus: false,
            motion: ChoiceMotion::default(),
            revision: None,
            input_frame: u64::MAX,
            evidence: serde_json::Value::Null,
            character_rect: None,
            control_hint: slice("controls.movement").into(),
        })
    }

    /// Use the same Myth-rendered character portrait as the in-game unit frame.
    pub fn set_portrait(&mut self, texture: egui::TextureId) {
        self.portrait = Some(texture);
    }

    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"backend":"Azeroth Survivors egui overlay","icons":self.icons.keys().collect::<Vec<_>>(),
            "authority":"survivors_core snapshot; commands returned after layout","portrait_loaded":self.portrait.is_some(),"localization":texts::provenance(),"layout":self.evidence,"battlefield_hud":self.battlefield_hud.evidence(),
            "talent_preview":self.equipment.armory.talent_preview_index().map(|index|serde_json::json!({"index":index,"name":self.equipment.armory.talent_preview_name().unwrap_or("")}))})
    }

    /// Repeated egui layout is harmless: the returned intent is committed once by
    /// the caller. No simulation, offer or RNG is mutated here.
    pub fn draw(&mut self, root: &mut egui::Ui, state: &Snapshot) -> UiIntents {
        if !self.equipment.armory_open() {
            self.battlefield_hud
                .draw_toasts(root.ctx(), state, &self.equipment.armory);
        }
        if state.phase != Phase::LevelUp {
            self.motion.reset();
        }
        if state.phase == Phase::EquipmentChoice || self.equipment.armory_open() {
            let result = self.equipment.draw(root, state);
            self.evidence = serde_json::json!({"phase":format!("{:?}",state.phase),
                "motion":self.equipment.motion_stats(root.input(|i| i.time))});
            return result;
        }
        let ctx = root.ctx().clone();
        let screen = ctx.content_rect();
        let mut intent = UiIntents::default();
        let scale = (screen.width() / 1600.)
            .min(screen.height() / 900.)
            .clamp(0.55, 2.5);
        if state.phase == Phase::Playing {
            self.playing(root, state, scale, &mut intent);
            let equipment = self.equipment.draw(root, state);
            if equipment.command.is_some() {
                intent.command = equipment.command;
            }
            intent.pointer_regions.extend(equipment.pointer_regions);
            return intent;
        }
        let new_revision = state.offer.as_ref().map(|o| o.revision);
        if self.revision != new_revision {
            self.revision = new_revision;
            self.focus = 0;
            self.keyboard_focus = false;
        }
        if state.phase == Phase::LevelUp && self.input_frame != ctx.cumulative_frame_nr() {
            let count = state.offer.as_ref().map_or(0, |o| o.choices.len());
            if count > 0 {
                if pressed(&ctx, egui::Key::ArrowLeft) {
                    self.focus = (self.focus + count - 1) % count;
                    self.keyboard_focus = true;
                }
                if pressed(&ctx, egui::Key::ArrowRight) {
                    self.focus = (self.focus + 1) % count;
                    self.keyboard_focus = true;
                }
            }
            self.input_frame = ctx.cumulative_frame_nr();
        }
        backdrop(
            &ctx,
            screen,
            state.phase == Phase::LevelUp,
            state.phase == Phase::Menu,
        );
        intent.pointer_regions.push(screen);
        egui::Area::new(egui::Id::new("azeroth_modal_canvas"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(&ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_clip_rect(screen);
                if state.phase == Phase::LevelUp {
                    self.upgrade(ui, state, screen, scale, &mut intent);
                } else if state.phase == Phase::Menu {
                    self.menu(ui, state, screen, scale, &mut intent);
                } else {
                    self.modal(ui, state, screen, scale, &mut intent);
                }
            });
        if state.phase == Phase::Menu {
            let equipment = self.equipment.draw(root, state);
            if equipment.command.is_some() {
                intent.command = equipment.command;
            }
            intent.pointer_regions.extend(equipment.pointer_regions);
        }
        intent
    }

    fn menu(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        screen: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        let p = ui.painter().clone();
        let layout = MenuLayout::new(screen, s);
        let c = screen.center().x;
        title(
            &p,
            Pos2::new(c, layout.top + 89. * s),
            slice("game.title"),
            48. * s,
        );
        text(
            &p,
            Pos2::new(c, layout.top + 140. * s),
            tr("menu.character_select"),
            17. * s,
            MUTED,
        );
        for (panel, label) in [
            (layout.class, tr("picker.class")),
            (layout.hero, slice("menu.hero_heading")),
            (layout.zone, tr("picker.zone")),
        ] {
            menu_panel(&p, panel, s);
            text(
                &p,
                panel.center_top() + Vec2::new(0., 29.) * s,
                label,
                16. * s,
                MUTED,
            );
        }
        let class = layout.class;
        for (index, id) in [
            survivors_core::ClassId::Mage,
            survivors_core::ClassId::Warrior,
        ]
        .into_iter()
        .enumerate()
        {
            let selected = state.class_id == id;
            let row = Rect::from_min_size(
                class.min + Vec2::new(22., 68. + index as f32 * 80.) * s,
                Vec2::new(236., 66.) * s,
            );
            let response = gold_button(
                ui,
                row,
                crate::content_selection::class_name(id),
                s,
                true,
                if index == 0 {
                    "class-mage"
                } else {
                    "class-warrior"
                },
            );
            if selected {
                p.rect_stroke(
                    row,
                    5. * s,
                    Stroke::new(2. * s, GOLD),
                    egui::StrokeKind::Inside,
                );
            }
            if response.clicked() && !selected {
                intent.select_class = Some(id);
            }
        }
        paragraph(
            &p,
            Rect::from_min_size(
                class.min + Vec2::new(24., 245.) * s,
                Vec2::new(232., 90.) * s,
            ),
            if state.class_id == survivors_core::ClassId::Mage {
                "驾驭火焰、冰霜与奥术。保持距离，用法术控制敌群。"
            } else {
                "挥舞近战武器，以顺劈斩起手。冲入敌阵，用旋风与雷霆击溃敌群。"
            },
            17. * s,
            PAPER,
        );
        menu_separator(&p, class, 344., s);
        text(
            &p,
            class.center_top() + Vec2::new(0., 379.) * s,
            &format!("{}  {:.0}", tr("picker.health"), state.hero.max_hp),
            21. * s,
            Color32::from_rgb(125, 201, 100),
        );
        let initial = state.class_id.initial_skill();
        self.icon(
            &p,
            UpgradeKind::Skill(initial),
            Rect::from_center_size(
                class.center_top() + Vec2::new(0., 437.) * s,
                Vec2::splat(48. * s),
            ),
            s,
        );
        text(
            &p,
            class.center_top() + Vec2::new(0., 482.) * s,
            skill_name(initial),
            16. * s,
            PAPER,
        );

        let hero = layout.hero;
        let portrait = Rect::from_center_size(
            hero.center_top() + Vec2::new(0., 151.) * s,
            Vec2::splat(174. * s),
        );
        p.rect_filled(portrait.expand(6. * s), 7. * s, Color32::from_rgb(3, 5, 7));
        p.rect_stroke(
            portrait.expand(5. * s),
            7. * s,
            Stroke::new(2. * s, GOLD.gamma_multiply(0.62)),
            egui::StrokeKind::Inside,
        );
        if let Some(texture) = &self.portrait {
            p.image(*texture, portrait, full_uv(), Color32::WHITE);
        } else {
            self.named_icon(&p, "Spell_Fire_FlameBolt", portrait.shrink(40. * s), s);
        }
        text(
            &p,
            hero.center_top() + Vec2::new(0., 276.) * s,
            "Myth",
            28. * s,
            GOLD,
        );
        text(
            &p,
            hero.center_top() + Vec2::new(0., 312.) * s,
            &format!(
                "{} · {} · {}",
                tr("race.human.name"),
                tr("common.female"),
                crate::content_selection::class_name(state.class_id)
            ),
            17. * s,
            PAPER,
        );
        menu_separator(&p, hero, 344., s);
        text(
            &p,
            hero.center_top() + Vec2::new(0., 377.) * s,
            tr("picker.starts_with"),
            15. * s,
            MUTED,
        );
        for (i, skill) in state
            .skills
            .iter()
            .filter(|skill| skill.level > 0)
            .enumerate()
        {
            let x =
                hero.center().x + (i as f32 - (state.skills.len() as f32 - 1.) * 0.5) * 111. * s;
            let icon =
                Rect::from_center_size(Pos2::new(x, hero.top() + 426. * s), Vec2::splat(48. * s));
            self.icon(&p, UpgradeKind::Skill(skill.id), icon, s);
            text(
                &p,
                Pos2::new(x, hero.top() + 473. * s),
                skill_name(skill.id),
                16. * s,
                PAPER,
            );
        }

        let zone = layout.zone;
        for (index, id) in [
            survivors_core::RegionId::Elwynn,
            survivors_core::RegionId::Duskwood,
        ]
        .into_iter()
        .enumerate()
        {
            let row = Rect::from_min_size(
                zone.min + Vec2::new(24., 68. + index as f32 * 77.) * s,
                Vec2::new(392., 62.) * s,
            );
            let selected = id == state.region_id;
            let response = gold_button(
                ui,
                row,
                crate::content_selection::region_name(id),
                s,
                true,
                if index == 0 {
                    "region-elwynn"
                } else {
                    "region-duskwood"
                },
            );
            if selected {
                p.rect_stroke(
                    row,
                    5. * s,
                    Stroke::new(2. * s, GOLD),
                    egui::StrokeKind::Inside,
                );
            }
            if response.clicked() && !selected {
                intent.select_region = Some(id);
            }
        }
        let zone_key = crate::content_selection::region_key(state.region_id);
        paragraph(
            &p,
            Rect::from_min_size(
                zone.min + Vec2::new(33., 241.) * s,
                Vec2::new(374., 78.) * s,
            ),
            texts::detail(&format!("zone.{zone_key}.blurb")),
            18. * s,
            PAPER,
        );
        menu_separator(&p, zone, 344., s);
        text(
            &p,
            zone.center_top() + Vec2::new(0., 379.) * s,
            &format!(
                "{}  {}",
                tr("picker.the_final_boss"),
                clock(state.victory_seconds.ceil() as u32)
            ),
            23. * s,
            GOLD,
        );
        for (index, boss) in state.bosses.iter().enumerate() {
            text(
                &p,
                zone.center_top() + Vec2::new(0., 410. + index as f32 * 21.) * s,
                &format!(
                    "{}   {}",
                    clock(boss.spawn_seconds as u32),
                    boss.id.name_zh()
                ),
                15. * s,
                if index + 1 == state.bosses.len() {
                    GOLD
                } else {
                    MUTED
                },
            );
        }
        let start = substitute(
            tr("picker.enter"),
            &[(
                "zone",
                crate::content_selection::region_name(state.region_id).into(),
            )],
        );
        if gold_button(ui, layout.start, &start, s, true, "azeroth_main").clicked()
            || pressed(ui.ctx(), egui::Key::Enter)
        {
            intent.command = Some(Command::Start);
        }
        if gold_button(
            ui,
            layout.quit,
            tr("menu.quit"),
            s * 0.8,
            true,
            "azeroth_quit",
        )
        .clicked()
        {
            intent.quit = true;
        }
        if gold_button(
            ui,
            layout.quit.translate(Vec2::new(-138. * s, 0.)),
            "选项",
            s * 0.8,
            true,
            "azeroth_options",
        )
        .clicked()
        {
            intent.open_settings = true;
        }
        text(
            &p,
            Pos2::new(c, layout.top + 853. * s),
            &self.control_hint,
            14. * s,
            MUTED,
        );
        self.evidence = serde_json::json!({
            "phase":"Menu", "structure":"class / hero / zone", "screen":[screen.width(),screen.height()],
            "panels":([layout.class,layout.hero,layout.zone].map(|r|[r.min.x,r.min.y,r.max.x,r.max.y])),
            "start":[layout.start.min.x,layout.start.min.y,layout.start.max.x,layout.start.max.y],
            "hero":format!("Human Female {}",crate::content_selection::class_name(state.class_id)),"class_id":state.class_id.raw(), "portrait_loaded":self.portrait.is_some(),
            "zone":crate::content_selection::region_name(state.region_id), "victory_seconds":state.victory_seconds,
            "skills":state.skills.iter().filter(|skill|skill.level>0).map(|skill|skill_name(skill.id)).collect::<Vec<_>>()
        });
    }

    fn upgrade(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        screen: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        let Some(offer) = &state.offer else { return };
        let p = ui.painter().clone();
        let layout = UpgradeLayout::new(screen, s, offer.choices.len());
        let now = ui.input(|i| i.time);
        self.motion.sync(state.run_id, offer.revision, now);
        self.motion.animate(ui.ctx(), offer.choices.len(), now);
        let input_ready = self.motion.input_ready(now);
        let card_input = self.motion.interact(
            ui,
            &layout.cards,
            s,
            now,
            self.keyboard_focus.then_some(self.focus),
        );
        // Only new pointer activity transfers keyboard focus. A parked cursor
        // cannot leave two cards highlighted after arrow navigation.
        if choice_motion::pointer_took_focus(ui.ctx()) {
            if let Some(index) = card_input.hovered {
                self.focus = index;
                self.keyboard_focus = false;
            }
        }
        let center = screen.center().x;
        let at = |y: f32| Pos2::new(center, layout.top + y * s);
        badge(
            &p,
            Rect::from_center_size(at(120.), Vec2::new(88., 25.) * s),
            &substitute(tr("LEVEL {n}"), &[("n", state.hero.level.to_string())]),
            s,
        );
        title(&p, at(181.), tr("Level Up!"), 66. * s);
        text(
            &p,
            at(235.),
            tr("Choose a spell. Its rarity decides how strong it is."),
            19. * s,
            MUTED,
        );
        let mut picked = card_input.clicked;
        for (index, (choice, rect)) in offer.choices.iter().zip(layout.cards.iter()).enumerate() {
            let response = ui
                .interact(
                    *rect,
                    egui::Id::new(("azeroth_choice", offer.revision, index)),
                    if !input_ready {
                        Sense::hover()
                    } else {
                        Sense::click()
                    },
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let focused = if self.keyboard_focus {
                self.focus == index
            } else {
                card_input.hovered == Some(index)
            };
            let motion = self.motion.prepared_card(index);
            choice_motion::paint_card(
                &p,
                egui::Id::new(("spell-motion", index)),
                motion,
                quality(choice.rarity),
                |p, base| {
                    self.card(
                        p,
                        base,
                        choice,
                        (index, state.skills.len(), state.hero.max_hp),
                        s,
                        focused,
                    )
                },
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, choice_title(choice))
            });
        }
        let reroll = self.spells(ui, state, layout.spells, s, true);
        for (index, key) in [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3]
            .iter()
            .enumerate()
        {
            if input_ready
                && picked.is_none()
                && index < offer.choices.len()
                && pressed(ui.ctx(), *key)
            {
                picked = Some(index);
            }
        }
        if input_ready
            && picked.is_none()
            && pressed(ui.ctx(), egui::Key::Enter)
            && self.focus < offer.choices.len()
        {
            picked = Some(self.focus);
        }
        // Exactly one intent even if a click and a shortcut arrive together.
        if (state.reroll_cost == 0 || state.loot.gold >= state.reroll_cost)
            && (reroll || pressed(ui.ctx(), egui::Key::R))
        {
            intent.command = Some(Command::RerollUpgrade {
                offer_revision: offer.revision,
            });
        } else if let Some(index) = picked {
            intent.command = Some(Command::ChooseUpgrade {
                index,
                offer_revision: offer.revision,
            });
        }
        if let Some(gold) = state.skip_gold {
            let rect = Rect::from_center_size(
                Pos2::new(layout.spells.right() + 90. * s, layout.spells.center().y),
                Vec2::new(160., 46.) * s,
            );
            if gold_button(
                ui,
                rect,
                &format!("跳过 +{gold} 金币"),
                s,
                true,
                "upgrade-skip",
            )
            .clicked()
                && intent.command.is_none()
            {
                intent.command = Some(Command::SkipUpgrade {
                    offer_revision: offer.revision,
                });
            }
        }
        if let Some(command) = intent.command.take() {
            let action = match command {
                Command::ChooseUpgrade { index, .. } => ChoiceAction::Choose(index),
                Command::RerollUpgrade { .. } => ChoiceAction::Reroll,
                _ => ChoiceAction::Skip,
            };
            self.motion.request(action, command, now);
            ui.ctx().request_repaint();
        }
        intent.choice_acknowledgement = self.motion.acknowledgement(now);
        intent.command = self.motion.intent(now);
        self.evidence = serde_json::json!({"phase":"LevelUp","screen":[screen.width(),screen.height()],"scale":s,
            "offer_revision":offer.revision,"rerolls_remaining":state.rerolls_remaining,"motion":self.motion.evidence(now),
            "cards":layout.cards.iter().map(|r|[r.min.x,r.min.y,r.max.x,r.max.y]).collect::<Vec<_>>(),
            "choices":offer.choices.iter().map(|c|serde_json::json!({"title":choice_title(c),"description":card_description(c,state.hero.max_hp),
                "rarity":rarity_label(c.rarity),"damage_bonus":c.damage_bonus,"action":action_label(c),"footer":card_footer(c,state.skills.len()),"level":[c.current_level,c.next_level,c.max_level]})).collect::<Vec<_>>(),
            "spellbar":[layout.spells.min.x,layout.spells.min.y,layout.spells.max.x,layout.spells.max.y]});
    }

    fn card(
        &self,
        p: &egui::Painter,
        r: Rect,
        c: &UpgradeChoice,
        slot: (usize, usize, f32),
        s: f32,
        hovered: bool,
    ) {
        let (index, known_count, max_hp) = slot;
        let description = card_description(c, max_hp);
        let content = card_text_layout(p, r, &description, s);
        let tint = quality(c.rarity);
        p.rect_filled(r, 14. * s, Color32::from_rgb(7, 7, 6));
        gradient(
            p,
            r.shrink(2. * s),
            tint.gamma_multiply(0.11),
            Color32::from_rgb(7, 7, 6),
        );
        p.rect_stroke(
            r,
            14. * s,
            Stroke::new(
                if hovered { 2.4 * s } else { 1.7 * s },
                tint.gamma_multiply(if hovered { 1.0 } else { 0.72 }),
            ),
            egui::StrokeKind::Inside,
        );
        let index_at = r.min + Vec2::new(29., 28.) * s;
        p.circle_filled(index_at, 15. * s, Color32::from_black_alpha(190));
        p.circle_stroke(
            index_at,
            15. * s,
            Stroke::new(1. * s, Color32::from_white_alpha(40)),
        );
        text(p, index_at, &(index + 1).to_string(), 16. * s, MUTED);
        let tag = match c.action {
            UpgradeAction::EnhanceSkill => format!("等级 {}", c.next_level),
            UpgradeAction::LearnSkill => tr("NEW").into(),
            UpgradeAction::Recover => slice("card.recover").into(),
        };
        let tagr = Rect::from_min_size(
            r.right_top() + Vec2::new(-58., 15.) * s,
            Vec2::new(43., 22.) * s,
        );
        p.rect_filled(
            tagr,
            2. * s,
            if c.action == UpgradeAction::LearnSkill {
                tint
            } else {
                Color32::from_black_alpha(120)
            },
        );
        p.rect_stroke(
            tagr,
            2. * s,
            Stroke::new(s, tint.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        text(
            p,
            tagr.center(),
            &tag,
            13. * s,
            if c.action == UpgradeAction::LearnSkill {
                Color32::BLACK
            } else {
                tint
            },
        );
        let icon = Rect::from_center_size(
            Pos2::new(
                r.center().x,
                r.top() + (113. - content.header_shift * 0.5) * s,
            ),
            Vec2::splat((96. - content.header_shift * 0.6) * s),
        );
        for n in (1..=9).rev() {
            p.rect_filled(
                icon.expand(n as f32 * 3. * s),
                12. * s,
                Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 5),
            );
        }
        self.icon(p, c.kind, icon, s);
        let at = |y: f32| Pos2::new(r.center().x, r.top() + (y - content.header_shift) * s);
        let spaced = rarity_label(c.rarity)
            .chars()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        text(p, at(199.), &spaced, 14. * s, tint);
        text(p, at(226.), choice_title(c), 25. * s, tint);
        text(p, at(252.), &action_label(c), 16. * s, MUTED);
        p.line_segment(
            [
                r.min + Vec2::new(24., 272. - content.header_shift) * s,
                r.right_top() + Vec2::new(-24., 272. - content.header_shift) * s,
            ],
            Stroke::new(1. * s, Color32::from_white_alpha(17)),
        );
        texts::paint_card_text(
            p,
            content.description,
            &description,
            18. * s,
            c.action == UpgradeAction::EnhanceSkill,
        );
        let footer_y = r.bottom() - 41. * s;
        p.line_segment(
            [
                Pos2::new(r.left(), footer_y),
                Pos2::new(r.right(), footer_y),
            ],
            Stroke::new(1. * s, Color32::from_white_alpha(25)),
        );
        text(
            p,
            Pos2::new(r.center().x, r.bottom() - 20. * s),
            &card_footer(c, known_count),
            15. * s,
            MUTED,
        );
    }

    fn icon(&self, p: &egui::Painter, kind: UpgradeKind, r: Rect, s: f32) {
        self.named_icon(p, icon_name(kind), r, s);
    }

    fn named_icon(&self, p: &egui::Painter, name: &str, r: Rect, s: f32) {
        p.rect_filled(r.expand(4. * s), 9. * s, Color32::from_rgb(3, 6, 7));
        p.rect_stroke(
            r.expand(3. * s),
            9. * s,
            Stroke::new(3. * s, Color32::from_rgb(74, 96, 97)),
            egui::StrokeKind::Inside,
        );
        p.rect_stroke(
            r.expand(1. * s),
            6. * s,
            Stroke::new(1. * s, Color32::from_rgb(157, 163, 143)),
            egui::StrokeKind::Inside,
        );
        p.image(
            self.icons[name].id(),
            r.shrink(2. * s),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
        p.rect_stroke(
            r.shrink(1. * s),
            3. * s,
            Stroke::new(2. * s, Color32::from_black_alpha(210)),
            egui::StrokeKind::Inside,
        );
    }

    fn spells(&self, ui: &mut egui::Ui, state: &Snapshot, r: Rect, s: f32, reroll: bool) -> bool {
        let p = ui.painter();
        let label = Pos2::new(r.left() + 32. * s, r.center().y);
        text(p, label, "S P E L L S", 13. * s, MUTED);
        let known: Vec<_> = state.skills.iter().filter(|v| v.level > 0).collect();
        for i in 0..6 {
            let slot = Rect::from_min_size(
                Pos2::new(
                    r.left() + (80. + i as f32 * 45.) * s,
                    r.center().y - 19. * s,
                ),
                Vec2::splat(38. * s),
            );
            p.rect_filled(slot, 4. * s, Color32::from_black_alpha(170));
            p.rect_stroke(
                slot,
                4. * s,
                Stroke::new(1.2 * s, Color32::from_rgb(91, 70, 31)),
                egui::StrokeKind::Inside,
            );
            if let Some(skill) = known.get(i) {
                p.image(
                    self.icons[icon_name(UpgradeKind::Skill(skill.id))].id(),
                    slot.shrink(2. * s),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
                text(
                    p,
                    slot.right_bottom() + Vec2::new(-5., -6.) * s,
                    &skill.level.to_string(),
                    11. * s,
                    GOLD,
                );
            }
        }
        if !reroll {
            return false;
        }
        let button = Rect::from_min_size(
            Pos2::new(r.left() + 366. * s, r.center().y - 23. * s),
            Vec2::new(136., 46.) * s,
        );
        let label = if state.reroll_cost == 0 {
            format!("{} {}", tr("Reroll"), state.rerolls_remaining)
        } else {
            format!("重抽 {} 金币", state.reroll_cost)
        };
        let response = gold_button(
            ui,
            button,
            &label,
            s,
            state.reroll_cost == 0 || state.loot.gold >= state.reroll_cost,
            "azeroth_reroll",
        );
        let keycap = Rect::from_center_size(
            button.right_center() - Vec2::new(19. * s, 0.),
            Vec2::new(17., 19.) * s,
        );
        ui.painter().rect_stroke(
            keycap,
            2. * s,
            Stroke::new(1. * s, MUTED.gamma_multiply(0.7)),
            egui::StrokeKind::Inside,
        );
        text(ui.painter(), keycap.center(), "R", 12. * s, MUTED);
        source_button_pressed(ui, &response)
    }

    fn playing(&mut self, root: &mut egui::Ui, state: &Snapshot, s: f32, intent: &mut UiIntents) {
        let screen = root.ctx().content_rect();
        let painter = root.painter().clone();
        let p = &painter;
        let seconds = state.elapsed.max(0.) as u32;
        shadow_text(
            p,
            Pos2::new(screen.center().x, screen.top() + 28. * s),
            &clock(seconds),
            29. * s,
            GOLD,
        );
        let remaining = (state.victory_seconds - state.elapsed).ceil().max(0.) as u32;
        shadow_text(
            p,
            Pos2::new(screen.center().x, screen.top() + 53. * s),
            &encounter_status(state),
            13. * s,
            MUTED,
        );
        // Multiple overdue bosses can coexist. Display their actual core HP,
        // never a UI timer or a second copy of encounter state.
        for (index, enemy) in state
            .enemies
            .iter()
            .filter(|enemy| enemy.boss_id.is_some())
            .enumerate()
        {
            let boss = enemy.boss_id.unwrap();
            let rect = Rect::from_center_size(
                Pos2::new(
                    screen.center().x,
                    screen.top() + (109. + index as f32 * 41.) * s,
                ),
                Vec2::new(300., 13.) * s,
            );
            p.rect_filled(rect, 2. * s, Color32::from_rgba_unmultiplied(13, 6, 5, 225));
            let fill = Rect::from_min_size(
                rect.min,
                Vec2::new(
                    rect.width() * (enemy.hp / enemy.max_hp).clamp(0., 1.),
                    rect.height(),
                ),
            );
            p.rect_filled(fill, 2. * s, Color32::from_rgb(151, 28, 18));
            p.rect_stroke(
                rect,
                2. * s,
                Stroke::new(1. * s, MUTED),
                egui::StrokeKind::Inside,
            );
            shadow_text(
                p,
                rect.center_top() - Vec2::new(0., 11.) * s,
                &format!("{}   {:.0} / {:.0}", boss.name_zh(), enemy.hp, enemy.max_hp),
                13. * s,
                GOLD,
            );
        }
        intent
            .pointer_regions
            .push(self.battlefield_hud.draw_tally(root, state, s));
        if pressed(root.ctx(), egui::Key::Escape) {
            intent.command = Some(Command::TogglePause);
        }
        if state.waiting_for_movement {
            shadow_text(
                p,
                Pos2::new(screen.center().x, screen.center().y + 90. * s),
                &substitute(
                    tr("{hero} the {race} {class} enters {zone}. Move to begin."),
                    &[
                        ("hero", "Myth".into()),
                        ("race", tr("race.human.name").into()),
                        ("class", state.class_id.name_zh().into()),
                        ("zone", state.region_id.name_zh().into()),
                    ],
                ),
                19. * s,
                GOLD,
            );
        }
        self.evidence = serde_json::json!({"phase":"Playing","screen":[screen.width(),screen.height()],"elapsed":state.elapsed,"remaining":remaining,"waiting_for_movement":state.waiting_for_movement,
            "encounter_status":encounter_status(state),"bosses":state.bosses.iter().map(|b|serde_json::json!({"id":b.id.original_id(),"name":b.id.name_zh(),"spawn_seconds":b.spawn_seconds,"spawned":b.spawned,"defeated":b.defeated})).collect::<Vec<_>>(),
            "skills":state.skills.iter().map(|v|serde_json::json!({"id":v.id.name(),"level":v.level,"damage":v.damage,"damage_bonus":v.damage_bonus})).collect::<Vec<_>>()});
    }

    fn settlement(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        screen: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        let p = ui.painter().clone();
        let panel = Rect::from_center_size(screen.center(), Vec2::new(520., 690.) * s);
        p.rect_filled(
            panel,
            10. * s,
            Color32::from_rgba_unmultiplied(13, 10, 5, 247),
        );
        p.rect_stroke(
            panel,
            10. * s,
            Stroke::new(s, Color32::from_rgb(106, 81, 29)),
            egui::StrokeKind::Inside,
        );
        let at = |x: f32, y: f32| panel.min + Vec2::new(x, y) * s;
        text(
            &p,
            at(260., 55.),
            if state.phase == Phase::Won {
                "胜利！"
            } else {
                "冒险结束"
            },
            45. * s,
            if state.phase == Phase::Won {
                Color32::from_rgb(255, 155, 28)
            } else {
                GOLD
            },
        );
        text(
            &p,
            at(260., 100.),
            &format!(
                "Myth, 人类 {} · {}",
                crate::content_selection::class_name(state.class_id),
                crate::content_selection::region_name(state.region_id)
            ),
            16. * s,
            PAPER,
        );
        let xp = Rect::from_min_max(at(47., 120.), at(473., 295.));
        p.rect_filled(xp, 5. * s, Color32::from_rgb(6, 17, 26));
        p.rect_stroke(
            xp,
            5. * s,
            Stroke::new(s, Color32::from_rgb(46, 83, 101)),
            egui::StrokeKind::Inside,
        );
        if let Some(reward) = &state.talents.settlement {
            let blue = Color32::from_rgb(108, 208, 242);
            p.text(
                at(62., 148.),
                Align2::LEFT_CENTER,
                "天赋经验",
                FontId::proportional(17. * s),
                blue,
            );
            p.text(
                at(457., 148.),
                Align2::RIGHT_CENTER,
                format!("+{}", reward.total),
                FontId::proportional(25. * s),
                blue,
            );
            for (i, (name, value)) in [
                ("存活时间", reward.survival),
                ("击杀", reward.kills),
                ("击杀首领", reward.bosses),
                ("胜利", reward.victory),
            ]
            .into_iter()
            .enumerate()
            {
                p.text(
                    at(62., 178. + i as f32 * 18.),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(14. * s),
                    MUTED,
                );
                p.text(
                    at(457., 178. + i as f32 * 18.),
                    Align2::RIGHT_CENTER,
                    format!("+{value}"),
                    FontId::proportional(14. * s),
                    blue,
                );
            }
            let bar = Rect::from_min_max(at(62., 250.), at(457., 263.));
            p.rect_filled(bar, 2. * s, Color32::BLACK);
            let fraction =
                state.talents.xp_into_point as f32 / state.talents.xp_for_next_point.max(1) as f32;
            gradient(
                &p,
                Rect::from_min_size(bar.min, Vec2::new(bar.width() * fraction, bar.height())),
                Color32::from_rgb(125, 211, 255),
                Color32::from_rgb(21, 108, 187),
            );
            text(
                &p,
                bar.center(),
                &format!(
                    "{} / {}",
                    state.talents.xp_into_point, state.talents.xp_for_next_point
                ),
                11. * s,
                Color32::WHITE,
            );
            p.text(
                at(62., 278.),
                Align2::LEFT_CENTER,
                format!(
                    "{}天赋点: {} / 51",
                    crate::content_selection::class_name(state.class_id),
                    state.talents.earned_points
                ),
                FontId::proportional(14. * s),
                MUTED,
            );
            p.text(
                at(457., 278.),
                Align2::RIGHT_CENTER,
                format!("+{}天赋点！", reward.points_gained),
                FontId::proportional(14. * s),
                GOLD,
            );
        }
        text(
            &p,
            at(260., 320.),
            &format!("战利品 · {}件新收藏", state.loot.new_gear_drops.len()),
            14. * s,
            MUTED,
        );
        let loot = state
            .loot
            .gear_drops
            .iter()
            .map(|id| id.display_name_zh())
            .collect::<Vec<_>>()
            .join("   ");
        paragraph(
            &p,
            Rect::from_min_max(at(40., 337.), at(480., 376.)),
            &loot,
            15. * s,
            PAPER,
        );
        let result = state.result.as_ref();
        for (i, (name, value)) in [
            ("存活时间", clock(state.elapsed as u32)),
            ("等级", state.hero.level.to_string()),
            ("击杀", state.kills.to_string()),
            ("击杀精英", result.map_or(0, |r| r.elite_kills).to_string()),
            ("击杀守护者", state.guardians.kills.to_string()),
            (
                "击杀首领",
                state
                    .bosses
                    .iter()
                    .filter(|b| b.defeated)
                    .count()
                    .to_string(),
            ),
            ("造成伤害", format!("{:.0}", state.damage_done)),
            (
                "承受伤害",
                format!("{:.0}", result.map_or(0., |r| r.damage_taken)),
            ),
            ("获得金币", state.loot.gold_earned.to_string()),
            ("开启宝箱", state.loot.caches_opened.to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 385. + i as f32 * 22.;
            p.text(
                at(245., y),
                Align2::RIGHT_CENTER,
                name,
                FontId::proportional(16. * s),
                MUTED,
            );
            p.text(
                at(268., y),
                Align2::LEFT_CENTER,
                value,
                FontId::proportional(16. * s),
                GOLD,
            );
        }
        let retry = Rect::from_min_max(at(30., 624.), at(147., 666.));
        if gold_button(ui, retry, "再来一次", s, true, "end-retry").clicked()
            || pressed(ui.ctx(), egui::Key::R)
        {
            intent.command = Some(Command::Restart);
        }
        let menu = Rect::from_min_max(at(390., 624.), at(490., 666.));
        if gold_button(ui, menu, "主菜单", s, true, "end-menu").clicked() {
            intent.command = Some(Command::ReturnToMenu);
        }
        if state.phase == Phase::Won {
            if gold_button(
                ui,
                Rect::from_min_max(at(160., 624.), at(377., 666.)),
                "继续战斗（无尽模式）",
                s,
                true,
                "end-endless",
            )
            .clicked()
            {
                intent.command = Some(Command::ContinueEndless);
            }
        } else if gold_button(
            ui,
            Rect::from_min_max(at(160., 624.), at(377., 666.)),
            "军械库 · 分配天赋",
            s,
            true,
            "end-armory",
        )
        .clicked()
        {
            self.equipment.armory.open_tab(4);
            intent.command = Some(Command::ReturnToMenu);
        }
        if pressed(ui.ctx(), egui::Key::Enter) {
            intent.command = Some(Command::Restart);
        }
        self.evidence = serde_json::json!({"phase":format!("{:?}",state.phase),"settlement_xp":state.talents.settlement.as_ref().map(|r|r.total),"earned_points":state.talents.earned_points});
    }

    fn modal(
        &mut self,
        ui: &mut egui::Ui,
        state: &Snapshot,
        screen: Rect,
        s: f32,
        intent: &mut UiIntents,
    ) {
        if matches!(state.phase, Phase::Won | Phase::Lost) {
            self.settlement(ui, state, screen, s, intent);
            return;
        }
        if state.phase != Phase::Paused {
            return;
        }
        // Compact windows still need readable action labels. The card/HUD scale
        // can go smaller; this short system menu has room for a separate floor.
        let s = s
            .max(0.85)
            .min((screen.width() - 48.).max(1.) / 440.)
            .min((screen.height() - 48.).max(1.) / 496.);
        let p = ui.painter().clone();
        let c = screen.center();
        let panel = Rect::from_center_size(c, Vec2::new(440., 496.) * s);
        menu_panel(&p, panel, s);
        badge(
            &p,
            Rect::from_center_size(
                Pos2::new(c.x, panel.top() + 35. * s),
                Vec2::new(96., 21.) * s,
            ),
            "A Z E R O T H",
            0.84 * s,
        );
        title(
            &p,
            Pos2::new(c.x, panel.top() + 88. * s),
            tr("menu.paused"),
            38. * s,
        );
        text(
            &p,
            Pos2::new(c.x, panel.top() + 129. * s),
            tr("menu.escape_resume"),
            15. * s,
            MUTED,
        );
        text(
            &p,
            Pos2::new(c.x, panel.top() + 168. * s),
            &format!(
                "{} · 等级 {}    {}",
                crate::content_selection::class_name(state.class_id),
                state.hero.level,
                clock(state.elapsed as u32)
            ),
            15. * s,
            PAPER,
        );
        let buttons = [215., 273., 331., 389.].map(|y| {
            Rect::from_center_size(
                Pos2::new(c.x, panel.top() + y * s),
                Vec2::new(316., 44.) * s,
            )
        });
        if gold_button(
            ui,
            buttons[0],
            tr("menu.resume"),
            s * 0.9,
            true,
            "azeroth_main",
        )
        .clicked()
            || pressed(ui.ctx(), egui::Key::Enter)
            || pressed(ui.ctx(), egui::Key::Escape)
        {
            intent.command = Some(Command::TogglePause);
        }
        if pressed(ui.ctx(), egui::Key::R) {
            intent.command = Some(Command::Restart);
        }
        if gold_button(ui, buttons[1], "选项", s * 0.9, true, "azeroth_options").clicked() {
            intent.open_settings = true;
        }
        if gold_button(
            ui,
            buttons[2],
            "返回角色选择（结束本局）",
            s * 0.82,
            true,
            "azeroth_return_menu",
        )
        .clicked()
        {
            intent.command = Some(Command::ReturnToMenu);
        }
        if gold_button(
            ui,
            buttons[3],
            tr("menu.quit"),
            s * 0.9,
            true,
            "azeroth_quit",
        )
        .clicked()
        {
            intent.quit = true;
        }
        p.line_segment(
            [
                panel.left_bottom() + Vec2::new(42., -63.) * s,
                panel.right_bottom() + Vec2::new(-42., -63.) * s,
            ],
            Stroke::new(s, MUTED.gamma_multiply(0.22)),
        );
        text(
            &p,
            Pos2::new(c.x, panel.bottom() - 39. * s),
            "Esc 继续    ·    R 重新开始",
            12. * s,
            MUTED,
        );
        self.evidence = serde_json::json!({"phase":format!("{:?}",state.phase),"screen":[screen.width(),screen.height()],"panel":[panel.min.x,panel.min.y,panel.max.x,panel.max.y]});
    }
}

fn choice_title(choice: &UpgradeChoice) -> &str {
    match choice.kind {
        UpgradeKind::Skill(id) => skill_name(id),
        _ => &choice.title_zh,
    }
}

fn skill_name(id: SkillId) -> &'static str {
    id.definition().name_zh
}

fn full_uv() -> Rect {
    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.))
}

struct MenuLayout {
    top: f32,
    class: Rect,
    hero: Rect,
    zone: Rect,
    start: Rect,
    quit: Rect,
}

impl MenuLayout {
    fn new(screen: Rect, s: f32) -> Self {
        let top = screen.center().y - 450. * s;
        let left = screen.center().x - 596. * s;
        let panel = |x, width| {
            Rect::from_min_size(
                Pos2::new(left + x * s, top + 198. * s),
                Vec2::new(width, 518.) * s,
            )
        };
        Self {
            top,
            class: panel(0., 280.),
            hero: panel(306., 420.),
            zone: panel(752., 440.),
            start: Rect::from_center_size(
                Pos2::new(screen.center().x, top + 782. * s),
                Vec2::new(420., 60.) * s,
            ),
            quit: Rect::from_min_size(
                Pos2::new(screen.right() - 158. * s, screen.top() + 28. * s),
                Vec2::new(126., 36.) * s,
            ),
        }
    }
}

fn menu_panel(p: &egui::Painter, rect: Rect, s: f32) {
    p.rect_filled(rect, 7. * s, Color32::from_rgb(10, 9, 7));
    gradient(
        p,
        rect.shrink(1. * s),
        Color32::from_rgb(32, 27, 17),
        Color32::from_rgb(8, 8, 7),
    );
    p.rect_stroke(
        rect,
        7. * s,
        Stroke::new(1.2 * s, Color32::from_rgb(109, 86, 40)),
        egui::StrokeKind::Inside,
    );
}

fn menu_separator(p: &egui::Painter, panel: Rect, y: f32, s: f32) {
    p.line_segment(
        [
            panel.min + Vec2::new(24., y) * s,
            panel.right_top() + Vec2::new(-24., y) * s,
        ],
        Stroke::new(1. * s, Color32::from_rgb(67, 53, 27)),
    );
}

fn rarity_label(rarity: UpgradeRarity) -> &'static str {
    tr(match rarity {
        UpgradeRarity::Common => "rarity.0",
        UpgradeRarity::Uncommon => "rarity.1",
        UpgradeRarity::Rare => "rarity.2",
        UpgradeRarity::Epic => "rarity.3",
        UpgradeRarity::Legendary => "rarity.4",
    })
}

fn card_description(choice: &UpgradeChoice, max_hp: f32) -> String {
    if choice.action != UpgradeAction::EnhanceSkill {
        return texts::new_spell_description(choice, max_hp);
    }
    choice
        .trait_effects
        .iter()
        .map(|effect| match effect.kind {
            survivors_core::UpgradeTrait::Damage
                if choice
                    .preview
                    .as_ref()
                    .is_some_and(|s| s.id == SkillId::IceBarrier) =>
            {
                format!("+{:.0}% 吸收", ((1. + effect.bonus).sqrt() - 1.) * 100.)
            }
            survivors_core::UpgradeTrait::Damage => format!("+{:.0}% 伤害", effect.bonus * 100.),
            survivors_core::UpgradeTrait::Cooldown => {
                format!("-{:.0}% 冷却时间", effect.bonus * 100.)
            }
            survivors_core::UpgradeTrait::Targets => format!("+{:.0} 目标数", effect.bonus),
            survivors_core::UpgradeTrait::Area => format!("+{:.0}% 范围", effect.bonus * 100.),
            survivors_core::UpgradeTrait::Duration => {
                format!("+{:.0}% 持续时间", effect.bonus * 100.)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn action_label(choice: &UpgradeChoice) -> String {
    match choice.action {
        UpgradeAction::EnhanceSkill => substitute(
            slice("card.rank"),
            &[
                ("current", choice.current_level.to_string()),
                ("next", choice.next_level.to_string()),
            ],
        ),
        UpgradeAction::LearnSkill => tr("New spell").into(),
        UpgradeAction::Recover => slice("card.recover_action").into(),
    }
}

fn card_footer(choice: &UpgradeChoice, known_count: usize) -> String {
    match choice.action {
        UpgradeAction::EnhanceSkill => tr("Improves a spell you know").into(),
        UpgradeAction::LearnSkill => substitute(
            tr("Takes a spell slot · {n}/{max}"),
            &[
                ("n", (known_count + 1).to_string()),
                ("max", survivors_core::MAX_SPELL_SLOTS.to_string()),
            ],
        ),
        UpgradeAction::Recover => slice("card.recover_footer").into(),
    }
}

struct UpgradeLayout {
    top: f32,
    cards: Vec<Rect>,
    spells: Rect,
}

struct CardTextLayout {
    description: Rect,
    /// Design-space displacement: long mechanics borrow space from the icon
    /// and header gaps while keeping the footer and minimum text size intact.
    header_shift: f32,
}
fn card_text_layout(p: &egui::Painter, card: Rect, label: &str, scale: f32) -> CardTextLayout {
    let minimum_font = 18.0 * 0.84 * scale;
    // Measure with the same rich-text shaping and physical-pixel guard used by
    // painting; a plain galley can wrap the long polymorph description one row
    // differently at fractional UI scales.
    let (_, measured) = texts::card_text_geometry(
        p,
        Rect::from_min_size(Pos2::ZERO, Vec2::new(card.width() - 44. * scale, 10000.)),
        label,
        minimum_font,
        false,
    );
    let needed = (measured.size().y / scale + 2.0 - 129.0).max(0.0);
    let header_shift = needed.min(70.0);
    CardTextLayout {
        description: Rect::from_min_max(
            card.min + Vec2::new(22.0, 287.0 - header_shift) * scale,
            card.right_top() + Vec2::new(-22.0, 416.0) * scale,
        ),
        header_shift,
    }
}
impl UpgradeLayout {
    fn new(screen: Rect, s: f32, count: usize) -> Self {
        let top = screen.center().y - 450. * s;
        let cards = native_cards::row(
            Rect::from_min_size(
                Pos2::new(screen.left(), top + 270. * s),
                Vec2::new(screen.width(), 464. * s),
            ),
            Vec2::new(300., 464.) * s,
            32. * s,
            count,
        );
        let spells = Rect::from_center_size(
            Pos2::new(screen.center().x, top + 780. * s),
            Vec2::new(502., 50.) * s,
        );
        Self { top, cards, spells }
    }
}
fn icon_name(kind: UpgradeKind) -> &'static str {
    match kind {
        UpgradeKind::Skill(id) => id.definition().icon,
        UpgradeKind::Heal => "Spell_Holy_Heal02",
    }
}

fn quality(r: UpgradeRarity) -> Color32 {
    match r {
        UpgradeRarity::Common => Color32::from_rgb(211, 211, 211),
        UpgradeRarity::Uncommon => Color32::from_rgb(30, 255, 0),
        UpgradeRarity::Rare => Color32::from_rgb(0, 140, 245),
        UpgradeRarity::Epic => Color32::from_rgb(177, 82, 249),
        UpgradeRarity::Legendary => Color32::from_rgb(255, 151, 35),
    }
}
pub(crate) fn pressed(ctx: &egui::Context, key: egui::Key) -> bool {
    ctx.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e,egui::Event::Key{key:k,pressed:true,repeat:false,..} if *k==key))
    })
}
fn encounter_status(state: &Snapshot) -> String {
    if let Some(next) = state.bosses.iter().find(|boss| !boss.spawned) {
        format!(
            "{} · {}",
            substitute(
                tr("hud.next_boss"),
                &[(
                    "time",
                    clock((next.spawn_seconds - state.elapsed).ceil().max(0.) as u32)
                )]
            ),
            next.id.name_zh()
        )
    } else if !state.boss_defeated {
        format!(
            "击败最终首领，完成{}",
            crate::content_selection::region_name(state.region_id)
        )
    } else {
        "最终首领已击败".into()
    }
}

fn clock(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
fn text(p: &egui::Painter, pos: Pos2, label: &str, size: f32, color: Color32) {
    p.text(
        pos,
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(size),
        color,
    );
}
fn shadow_text(p: &egui::Painter, pos: Pos2, label: &str, size: f32, color: Color32) {
    text(
        p,
        pos + Vec2::new(1., 2.),
        label,
        size,
        Color32::from_black_alpha(240),
    );
    text(p, pos, label, size, color);
}
fn title(p: &egui::Painter, pos: Pos2, label: &str, size: f32) {
    text(
        p,
        pos + Vec2::new(1., 4.),
        label,
        size,
        Color32::from_rgb(82, 50, 12),
    );
    text(p, pos, label, size, GOLD);
}
fn badge(p: &egui::Painter, r: Rect, label: &str, s: f32) {
    p.rect_filled(r, 3. * s, GOLD);
    text(p, r.center(), label, 15. * s, Color32::from_rgb(24, 20, 9));
}
fn paragraph(p: &egui::Painter, r: Rect, label: &str, size: f32, color: Color32) {
    let (position, galley) = paragraph_geometry(p, r, label, size, color);
    p.galley(position, galley, color);
}
fn paragraph_geometry(
    p: &egui::Painter,
    r: Rect,
    label: &str,
    size: f32,
    color: Color32,
) -> (Pos2, std::sync::Arc<egui::Galley>) {
    let mut font_size = size;
    let layout = |font_size| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = r.width();
        job.halign = egui::Align::Center;
        job.append(
            label,
            0.,
            egui::TextFormat {
                font_id: FontId::proportional(font_size),
                color,
                ..Default::default()
            },
        );
        p.layout_job(job)
    };
    let mut galley = layout(font_size);
    while galley.size().y > r.height() && font_size > size * 0.84 {
        font_size = (font_size - 0.5).max(size * 0.84);
        galley = layout(font_size);
    }
    // Center-aligned jobs already have negative local x bounds. Anchor their
    // actual bounds, not their width a second time.
    let position = Pos2::new(
        r.center().x - galley.rect.center().x,
        r.top() - galley.rect.top(),
    );
    (position, galley)
}
/// Source cards.rs processes reroll on Interaction::Pressed. Limit this policy
/// to the recovered card controls; ordinary menu buttons still cancel on drag.
pub(crate) fn source_button_pressed(ui: &egui::Ui, response: &egui::Response) -> bool {
    response.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
}

fn gold_button(
    ui: &mut egui::Ui,
    r: Rect,
    label: &str,
    s: f32,
    enabled: bool,
    id: &'static str,
) -> egui::Response {
    let response = ui.interact(
        r,
        egui::Id::new(id),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = enabled && (response.hovered() || response.has_focus());
    let amount = ui
        .ctx()
        .animate_bool_with_time(egui::Id::new((id, "hover")), hover, 0.12);
    let p = ui.painter();
    p.rect_filled(
        r,
        5. * s,
        Color32::from_rgb((43. + 28. * amount) as u8, (15. + 14. * amount) as u8, 12),
    );
    p.line_segment(
        [
            r.left_top() + Vec2::new(6., 2.) * s,
            r.right_top() + Vec2::new(-6., 2.) * s,
        ],
        Stroke::new(s, GOLD.gamma_multiply(0.08 + 0.10 * amount)),
    );
    p.rect_stroke(
        r,
        5. * s,
        Stroke::new(
            (1.2 + 0.6 * amount) * s,
            if enabled {
                GOLD.gamma_multiply(0.64)
            } else {
                MUTED.gamma_multiply(0.3)
            },
        ),
        egui::StrokeKind::Inside,
    );
    text(
        p,
        r.center()
            + Vec2::new(
                0.,
                if response.is_pointer_button_down_on() {
                    s
                } else {
                    0.
                },
            ),
        label,
        20. * s,
        if enabled {
            GOLD
        } else {
            MUTED.gamma_multiply(0.5)
        },
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}
fn gradient(p: &egui::Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        (r.left_top(), top),
        (r.right_top(), top),
        (r.right_bottom(), bottom),
        (r.left_bottom(), bottom),
    ] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}
fn backdrop(ctx: &egui::Context, screen: Rect, rays: bool, opaque: bool) {
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("azeroth_backdrop"),
    ));
    p.rect_filled(
        screen,
        0.,
        // Egui is blended in linear space on the sRGB presentation target:
        // 252 leaves a faint world silhouette, matching the reference scrim.
        // The menu has no loaded battlefield. Keep its backdrop opaque so the
        // staging actors cannot show through before the player enters a map.
        Color32::from_black_alpha(if opaque {
            255
        } else if rays {
            252
        } else {
            222
        }),
    );
    if !rays {
        return;
    }
    let center = Pos2::new(screen.center().x, screen.top() + screen.height() * 0.59);
    let radius = screen.width().max(screen.height()) * 0.95;
    let rotation = choice_motion::rays_angle(ctx.input(|i| i.time));
    ctx.request_repaint();
    for i in 0..28 {
        let angle =
            rotation + i as f32 * std::f32::consts::TAU / 28. + 0.045 * (i as f32 * 2.7).sin();
        let width = 0.03 + 0.026 * (i as f32 * 1.3).sin().abs();
        let mut mesh = egui::Mesh::default();
        // Both angular edges fade to zero at every radius. A triangle fan with
        // an opaque shared origin creates the hard spokes seen in the first QA.
        for (radial, amplitude) in [(0., 0.), (0.16, 5.), (0.43, 4.), (1., 0.)] {
            for (offset, weight) in [(-1., 0.), (-0.55, 0.32), (0., 1.), (0.55, 0.32), (1., 0.)] {
                mesh.colored_vertex(
                    center + Vec2::angled(angle + offset * width) * (radius * radial),
                    Color32::from_rgba_unmultiplied(187, 149, 62, (amplitude * weight) as u8),
                );
            }
        }
        for row in 0..3 {
            for column in 0..4 {
                let a = row * 5 + column;
                mesh.add_triangle(a, a + 1, a + 5);
                mesh.add_triangle(a + 1, a + 6, a + 5);
            }
        }
        p.add(egui::Shape::mesh(mesh));
    }
    let glow_center = Pos2::new(screen.center().x, screen.top() + screen.height() * 0.18);
    let mut halo = egui::Mesh::default();
    halo.colored_vertex(
        glow_center,
        Color32::from_rgba_unmultiplied(210, 168, 72, 7),
    );
    for i in 0..=64 {
        halo.colored_vertex(
            glow_center
                + Vec2::angled(i as f32 * std::f32::consts::TAU / 64.) * screen.height() * 0.16,
            Color32::TRANSPARENT,
        );
    }
    for i in 1..=64 {
        halo.add_triangle(0, i, i + 1);
    }
    p.add(egui::Shape::mesh(halo));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result_simulation(won: bool) -> survivors_core::Simulation {
        use survivors_core::{Config, Simulation, FIXED_DT};
        let config = if won {
            Config {
                obstacles: Vec::new(),
                victory_seconds: 1.0,
                bosses: vec![survivors_core::BossEncounter {
                    final_boss: true,
                    spawn_seconds: 0.,
                    hp: 1.,
                    damage: 0.,
                    speed: 0.,
                    ..survivors_core::elwynn_bosses().remove(0)
                }],
                enemy_types: vec![survivors_core::EnemyArchetype {
                    hp: 1.,
                    speed: 0.,
                    damage: 0.,
                    ..Default::default()
                }],
                spawn_radius: 2.0,
                max_enemies: 1,
                ..Config::default()
            }
        } else {
            Config {
                obstacles: Vec::new(),
                hero_hp: 1.0,
                enemy_types: vec![survivors_core::EnemyArchetype {
                    hp: 50_000.,
                    damage: 1000.,
                    speed: 30.,
                    ..Default::default()
                }],
                spawn_radius: 2.0,
                enemy_density: 400.,
                bosses: Vec::new(),
                victory_seconds: 20.0,
                ..Config::default()
            }
        };
        let mut sim = Simulation::with_config(7, config);
        sim.command(Command::Start).unwrap();
        // This fixture enters the encounter by moving, as a player now must.
        sim.command(Command::Move(survivors_core::Vec2::new(0.01, 0.)))
            .unwrap();
        sim.step(FIXED_DT);
        sim.command(Command::Move(survivors_core::Vec2::ZERO))
            .unwrap();
        for _ in 0..60 * 15 {
            let state = sim.snapshot();
            if matches!(state.phase, Phase::Won | Phase::Lost) {
                assert_eq!(state.phase == Phase::Won, won);
                return sim;
            }
            if let Some(offer) = state.offer {
                sim.command(Command::ChooseUpgrade {
                    index: 0,
                    offer_revision: offer.revision,
                })
                .unwrap();
            }
            sim.step(FIXED_DT);
            sim.drain_events();
        }
        panic!("real simulation did not reach requested result");
    }

    fn natural_offer() -> survivors_core::Simulation {
        natural_offer_with_seed(42)
    }
    fn natural_offer_with_seed(seed: u64) -> survivors_core::Simulation {
        natural_offer_for_class(seed, survivors_core::ClassId::Mage)
    }
    fn natural_offer_for_class(
        seed: u64,
        class: survivors_core::ClassId,
    ) -> survivors_core::Simulation {
        let mut sim = survivors_core::Simulation::with_config(
            seed,
            survivors_core::Config::for_content(class, survivors_core::RegionId::Elwynn),
        );
        for _ in 0..60 * 120 {
            if sim.snapshot().phase == Phase::LevelUp {
                return sim;
            }
            crate::verify::autopilot(&mut sim);
            sim.step(survivors_core::FIXED_DT);
        }
        panic!("real command driver did not reach a natural upgrade offer");
    }
    fn test_ui(ctx: &egui::Context) -> SurvivorsUi {
        // Input/layout checks need texture handles, not an external game install.
        // The GPU acceptance path separately loads and checks every original BLP.
        let mut icons = BTreeMap::new();
        for kind in SkillId::ALL
            .into_iter()
            .map(UpgradeKind::Skill)
            .chain([UpgradeKind::Heal])
        {
            icons.insert(
                icon_name(kind),
                ctx.load_texture(
                    icon_name(kind),
                    egui::ColorImage::filled([1, 1], Color32::WHITE),
                    egui::TextureOptions::LINEAR,
                ),
            );
        }
        for name in ["Spell_Fire_FlameBolt", "INV_Misc_Map_01"] {
            icons.insert(
                name,
                ctx.load_texture(
                    name,
                    egui::ColorImage::filled([1, 1], Color32::WHITE),
                    egui::TextureOptions::LINEAR,
                ),
            );
        }
        SurvivorsUi {
            battlefield_hud: battlefield_hud::BattlefieldHud::default(),
            equipment: crate::equipment_ui::EquipmentUi::empty(),
            icons,
            portrait: None,
            focus: 0,
            keyboard_focus: false,
            motion: ChoiceMotion::default(),
            revision: None,
            input_frame: u64::MAX,
            evidence: serde_json::Value::Null,
            character_rect: None,
            control_hint: slice("controls.movement").into(),
        }
    }
    fn key_frame(
        ctx: &egui::Context,
        ui: &mut SurvivorsUi,
        state: &Snapshot,
        key: egui::Key,
        repeat: bool,
        discard: bool,
    ) -> UiIntents {
        // Interaction tests act on a presented offer. The separate entry-gate
        // regression checks early presses; don't accidentally test final card
        // coordinates while the original reveal still has zero width.
        if state.phase == Phase::LevelUp && !matches!(key, egui::Key::R | egui::Key::Escape) {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.));
            let now = ctx.input(|input| input.time);
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(now),
                    ..Default::default()
                },
                |root| {
                    ui.draw(root, state);
                },
            );
            if !ui.motion.input_ready(now) && !ui.motion.busy() {
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(now + 1.),
                        ..Default::default()
                    },
                    |root| {
                        ui.draw(root, state);
                    },
                );
            }
        }
        let mut first = None;
        let mut passes = 0;
        let key_event = |pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers: Default::default(),
        };
        // A new physical press follows a release. Without it egui correctly
        // normalizes a second held Escape to an OS repeat before drawing.
        let events = if repeat {
            vec![key_event(true)]
        } else {
            vec![key_event(false), key_event(true)]
        };
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.))),
                events,
                ..Default::default()
            },
            |root| {
                passes += 1;
                let intent = ui.draw(root, state);
                if first.is_none() {
                    first = Some(intent);
                }
                if discard && passes == 1 {
                    root.ctx()
                        .request_discard("test repeated layout without gameplay mutation");
                }
            },
        );
        if discard {
            assert!(passes >= 2);
        }
        let mut result = first.unwrap();
        // Advance only the presentation clock until the acknowledged input has
        // finished its flash/flip. The real simulation remains frozen.
        if result.command.is_none() && ui.motion.busy() {
            for _ in 0..20 {
                let now = ctx.input(|i| i.time) + 1. / 60.;
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.))),
                        time: Some(now),
                        ..Default::default()
                    },
                    |root| result = ui.draw(root, state),
                );
                if result.command.is_some() {
                    break;
                }
            }
        }
        result
    }
    #[test]
    fn real_offer_keyboard_choose_and_reroll_emit_revisioned_intents_once() {
        let mut sim = natural_offer();
        let ctx = egui::Context::default();
        let mut ui = test_ui(&ctx);
        let before = sim.snapshot();
        let hash = sim.state_hash();
        let old_revision = before.offer.as_ref().unwrap().revision;
        let intent = key_frame(&ctx, &mut ui, &before, egui::Key::R, false, true);
        assert_eq!(sim.state_hash(), hash, "layout must not mutate gameplay");
        assert_eq!(
            intent.command,
            Some(Command::RerollUpgrade {
                offer_revision: old_revision
            })
        );
        let reroll = intent.command.unwrap();
        sim.command(reroll.clone()).unwrap();
        assert_eq!(
            sim.snapshot().rerolls_remaining,
            before.rerolls_remaining - 1
        );
        let after_hash = sim.state_hash();
        assert!(
            sim.command(reroll).is_err(),
            "duplicate revision must be rejected"
        );
        assert_eq!(sim.state_hash(), after_hash);
        let fresh = sim.snapshot();
        let revision = fresh.offer.as_ref().unwrap().revision;
        assert_ne!(revision, old_revision);
        let repeated = key_frame(&ctx, &mut ui, &fresh, egui::Key::R, true, false);
        assert!(
            repeated.command.is_none(),
            "held R must not consume another reroll"
        );
        let choice = key_frame(&ctx, &mut ui, &fresh, egui::Key::Num1, false, false);
        assert_eq!(
            choice.command,
            Some(Command::ChooseUpgrade {
                index: 0,
                offer_revision: revision
            })
        );
        sim.command(choice.command.unwrap()).unwrap();
        assert!(sim
            .snapshot()
            .offer
            .as_ref()
            .is_none_or(|o| o.revision != revision));
    }
    #[test]
    fn menu_enter_pause_escape_and_pause_restart_use_the_real_simulation() {
        let mut sim = survivors_core::Simulation::new(42);
        let ctx = egui::Context::default();
        let mut ui = test_ui(&ctx);
        let before = sim.state_hash();
        let start = key_frame(
            &ctx,
            &mut ui,
            &sim.snapshot(),
            egui::Key::Enter,
            false,
            true,
        );
        assert_eq!(
            sim.state_hash(),
            before,
            "repeated layout cannot start a run"
        );
        assert_eq!(start.command, Some(Command::Start));
        sim.command(start.command.unwrap()).unwrap();
        assert_eq!(sim.snapshot().phase, Phase::Playing);
        let run_id = sim.snapshot().run_id;
        let playing_r = key_frame(&ctx, &mut ui, &sim.snapshot(), egui::Key::R, false, false);
        assert!(playing_r.command.is_none());
        let pause = key_frame(
            &ctx,
            &mut ui,
            &sim.snapshot(),
            egui::Key::Escape,
            false,
            true,
        );
        assert_eq!(pause.command, Some(Command::TogglePause));
        sim.command(pause.command.unwrap()).unwrap();
        assert_eq!(sim.snapshot().phase, Phase::Paused);
        let frozen = sim.snapshot();
        sim.step(1.0);
        assert_eq!(sim.snapshot(), frozen);
        let held = key_frame(&ctx, &mut ui, &frozen, egui::Key::Escape, true, false);
        assert!(
            held.command.is_none(),
            "OS repeat must not resume a paused run"
        );
        let resume = key_frame(&ctx, &mut ui, &frozen, egui::Key::Escape, false, false);
        sim.command(resume.command.unwrap()).unwrap();
        assert_eq!(sim.snapshot().phase, Phase::Playing);
        sim.command(Command::TogglePause).unwrap();
        let restart = key_frame(&ctx, &mut ui, &sim.snapshot(), egui::Key::R, false, true);
        assert_eq!(restart.command, Some(Command::Restart));
        sim.command(restart.command.unwrap()).unwrap();
        assert_eq!(sim.snapshot().phase, Phase::Playing);
        assert_eq!(sim.snapshot().run_id, run_id + 1);
    }

    #[test]
    fn compact_pause_menu_keeps_action_labels_readable_and_inside_the_panel() {
        let mut sim = survivors_core::Simulation::new(42);
        sim.command(Command::Start).unwrap();
        sim.command(Command::TogglePause).unwrap();
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let mut ui = test_ui(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(809., 661.));
        // A newly created egui Area spends its first pass measuring size;
        // inspect the visible, settled pass rather than its intentional Noops.
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |root| {
                let _ = ui.draw(root, &sim.snapshot());
            },
        );
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |root| {
                let _ = ui.draw(root, &sim.snapshot());
            },
        );
        let label = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(t) = &shape.shape {
                    if t.galley.job.text == "返回角色选择（结束本局）" {
                        return Some(t);
                    }
                }
                None
            })
            .unwrap();
        assert!(label
            .galley
            .job
            .sections
            .iter()
            .all(|s| s.format.font_id.size >= 13.9));
        assert!(screen
            .shrink(24.)
            .contains_rect(label.galley.rect.translate(label.pos.to_vec2())));
        assert_eq!(sim.snapshot().phase, Phase::Paused);
    }

    #[test]
    fn both_result_screens_restart_on_r_and_enter_and_clear_run_state() {
        for won in [false, true] {
            for key in [egui::Key::R, egui::Key::Enter] {
                let mut sim = result_simulation(won);
                let ctx = egui::Context::default();
                let mut ui = test_ui(&ctx);
                let before = sim.snapshot();
                let hash = sim.state_hash();
                let restart = key_frame(&ctx, &mut ui, &before, key, false, true);
                assert_eq!(sim.state_hash(), hash);
                assert_eq!(restart.command, Some(Command::Restart));
                sim.command(restart.command.unwrap()).unwrap();
                let after = sim.snapshot();
                assert_eq!(after.phase, Phase::Playing);
                assert_eq!(after.run_id, before.run_id + 1);
                assert_eq!(after.elapsed, 0.0);
                assert!(after.result.is_none());
                assert!(after.offer.is_none());
                assert!(after.projectiles.is_empty());
            }
        }
    }

    #[test]
    fn upgrade_escape_and_held_choice_cannot_discard_or_double_accept_offer() {
        let mut sim = natural_offer();
        let ctx = egui::Context::default();
        let mut ui = test_ui(&ctx);
        let before = sim.snapshot();
        let escape = key_frame(&ctx, &mut ui, &before, egui::Key::Escape, false, false);
        assert!(escape.command.is_none());
        assert_eq!(sim.snapshot(), before);
        let choose = key_frame(&ctx, &mut ui, &before, egui::Key::Num1, false, false);
        sim.command(choose.command.unwrap()).unwrap();
        let hash = sim.state_hash();
        let repeated = key_frame(&ctx, &mut ui, &sim.snapshot(), egui::Key::Num1, true, false);
        assert!(repeated.command.is_none());
        assert_eq!(sim.state_hash(), hash);
    }

    #[test]
    fn actual_pointer_press_acknowledges_then_commits_even_while_held() {
        let mut sim = natural_offer();
        let state = sim.snapshot();
        let ctx = egui::Context::default();
        let mut ui = test_ui(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(960., 640.));
        let position = UpgradeLayout::new(screen, 0.6, 3).cards[2].center();
        let mut draw = |presentation_time, events| {
            let mut intent = UiIntents::default();
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(presentation_time),
                    events,
                    ..Default::default()
                },
                |root| intent = ui.draw(root, &state),
            );
            intent
        };
        for now in [0., 0.5, 1.] {
            assert!(draw(now, vec![]).command.is_none());
        }
        let button = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let expected = Command::ChooseUpgrade {
            index: 2,
            offer_revision: state.offer.as_ref().unwrap().revision,
        };
        let pressed = draw(1.1, vec![egui::Event::PointerMoved(position), button(true)]);
        assert!(
            pressed.command.is_none(),
            "selection flash precedes core commit"
        );
        assert_eq!(pressed.choice_acknowledgement, Some(expected.clone()));
        let held = draw(1.2, vec![]);
        assert!(held.command.is_none());
        assert!(
            held.choice_acknowledgement.is_none(),
            "holding must not replay acknowledgement"
        );
        let finished = draw(1.43, vec![]);
        assert_eq!(
            finished.command,
            Some(expected.clone()),
            "hold duration cannot postpone the source choose transition"
        );
        assert!(finished.choice_acknowledgement.is_none());
        let released = draw(1.44, vec![button(false)]);
        assert!(
            released.choice_acknowledgement.is_none(),
            "release must not acknowledge a second time"
        );
        sim.command(expected.clone()).unwrap();
        let hash = sim.state_hash();
        assert!(sim.command(expected).is_err());
        assert_eq!(sim.state_hash(), hash);
    }

    #[test]
    fn source_reroll_button_activates_on_press_without_waiting_for_release() {
        let ctx = egui::Context::default();
        let r = Rect::from_min_size(Pos2::new(100., 100.), Vec2::new(160., 50.));
        let draw = |events| {
            let mut pressed = false;
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    events,
                    ..Default::default()
                },
                |root| {
                    let response = gold_button(root, r, "Reroll", 1., true, "source-reroll-test");
                    pressed = source_button_pressed(root, &response);
                },
            );
            pressed
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: r.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        assert!(!draw(vec![]));
        assert!(draw(vec![
            egui::Event::PointerMoved(r.center()),
            button(true)
        ]));
        assert!(!draw(vec![]), "holding must not reroll again");
        assert!(
            !draw(vec![button(false)]),
            "release is not another source press"
        );
    }

    #[test]
    fn original_entry_gate_blocks_pointer_and_keyboard_without_buffering_choice() {
        for pointer in [false, true] {
            let sim = natural_offer();
            let state = sim.snapshot();
            let revision = state.offer.as_ref().unwrap().revision;
            let ctx = egui::Context::default();
            let mut ui = test_ui(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.));
            let point = UpgradeLayout::new(screen, 0.8, 3).cards[0].center();
            let event = |pressed| {
                if pointer {
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    }
                } else {
                    egui::Event::Key {
                        key: egui::Key::Num1,
                        physical_key: Some(egui::Key::Num1),
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    }
                }
            };
            let mut draw = |time, events| {
                let mut result = UiIntents::default();
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |root| result = ui.draw(root, &state),
                );
                result.command
            };
            assert!(draw(0., vec![]).is_none());
            assert!(draw(0.1, vec![egui::Event::PointerMoved(point), event(true)]).is_none());
            assert!(draw(0.12, vec![event(false)]).is_none());
            assert!(
                draw(0.5, vec![]).is_none(),
                "early input must not be buffered until the gate opens"
            );
            assert!(draw(0.9, vec![event(true)]).is_none());
            assert!(draw(1., vec![event(false)]).is_none());
            assert_eq!(
                draw(1.35, vec![]),
                Some(Command::ChooseUpgrade {
                    index: 0,
                    offer_revision: revision
                })
            );
            assert_eq!(sim.snapshot(), state);
        }
    }

    #[test]
    fn pointer_choice_wins_over_old_egui_focus_and_repeated_space_or_enter() {
        for key in [egui::Key::Space, egui::Key::Enter] {
            let sim = natural_offer();
            let state = sim.snapshot();
            let revision = state.offer.as_ref().unwrap().revision;
            let ctx = egui::Context::default();
            let mut ui = test_ui(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.));
            let point = UpgradeLayout::new(screen, 0.8, 3).cards[1].center();
            let mut draw = |time, events| {
                let mut intent = UiIntents::default();
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |root| intent = ui.draw(root, &state),
                );
                intent.command
            };
            draw(0., vec![]);
            draw(0.1, vec![]);
            draw(1., vec![]);
            let button = |pressed| egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            assert!(draw(1.01, vec![egui::Event::PointerMoved(point), button(true)]).is_none());
            // A previous card may retain egui keyboard focus independently of
            // our explicit arrow-key focus. Its fake click must not win.
            ctx.memory_mut(|m| {
                m.request_focus(egui::Id::new(("azeroth_choice", revision, 2_usize)))
            });
            assert!(draw(
                1.02,
                vec![
                    egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: true,
                        modifiers: Default::default()
                    },
                    button(false)
                ]
            )
            .is_none());
            assert_eq!(
                draw(1.36, vec![]),
                Some(Command::ChooseUpgrade {
                    index: 1,
                    offer_revision: revision
                })
            );
            assert_eq!(sim.snapshot(), state, "UI must keep the simulation frozen");
        }
    }
    #[test]
    fn cards_and_reroll_fit_supported_viewports() {
        for (w, h) in [(1280., 720.), (1440., 900.), (1920., 1080.), (2560., 1277.)] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let s = (w / 1600.).min(h / 900.);
            let layout = UpgradeLayout::new(screen, s, 3);
            for rect in layout.cards.iter().chain(std::iter::once(&layout.spells)) {
                assert!(screen.contains_rect(*rect));
            }
            assert!(layout.cards[0].right() < layout.cards[1].left());
            assert!(layout.cards[2].bottom() + 12. * s < layout.spells.top());
            assert!(18. * s >= 14.4);
        }
    }
    #[test]
    fn stationary_pointer_does_not_override_arrow_focus_or_enter_choice() {
        let sim = natural_offer();
        let state = sim.snapshot();
        let ctx = egui::Context::default();
        let mut ui = test_ui(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.));
        let pointer = UpgradeLayout::new(screen, 0.8, 3).cards[2].center();
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.),
                ..Default::default()
            },
            |root| {
                ui.draw(root, &state);
            },
        );
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            },
            |root| {
                let _ = ui.draw(root, &state);
            },
        );
        assert_eq!(
            ui.focus, 2,
            "actual movement focuses the hovered third card"
        );
        let arrow = key_frame(&ctx, &mut ui, &state, egui::Key::ArrowLeft, false, false);
        assert!(arrow.command.is_none());
        assert_eq!(
            ui.focus, 1,
            "stationary pointer must not reset the arrow selection"
        );
        let settled_time = ctx.input(|i| i.time) + 1.;
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(settled_time),
                ..Default::default()
            },
            |root| {
                ui.draw(root, &state);
            },
        );
        assert_eq!(ui.motion.prepared_card(1).glow, 1.);
        assert_eq!(
            ui.motion.prepared_card(2).glow,
            0.,
            "parked pointer cannot keep a second card highlighted"
        );
        let enter = key_frame(&ctx, &mut ui, &state, egui::Key::Enter, false, false);
        assert_eq!(
            enter.command,
            Some(Command::ChooseUpgrade {
                index: 1,
                offer_revision: state.offer.as_ref().unwrap().revision
            })
        );
    }
    #[test]
    fn spell_cards_keep_fonts_wraps_and_glyphs_stable_through_repeated_hover() {
        // Include the longest real utility description as well as the other
        // choices from the same authoritative offer.
        let sim = (0..128)
            .map(natural_offer_with_seed)
            .find(|sim| {
                sim.snapshot()
                    .offer
                    .as_ref()
                    .unwrap()
                    .choices
                    .iter()
                    .any(|choice| choice.kind == UpgradeKind::Skill(SkillId::Polymorph))
            })
            .expect("Polymorph offer");
        let state = sim.snapshot();
        for (w, h) in [(1280., 720.), (1600., 900.)] {
            let ctx = egui::Context::default();
            crate::ui::configure(&ctx);
            let mut ui = test_ui(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let layout = UpgradeLayout::new(
                screen,
                (w / 1600.).min(h / 900.),
                state.offer.as_ref().unwrap().choices.len(),
            );
            let ids: Vec<_> = (0..layout.cards.len())
                .map(|i| egui::Id::new(("spell-motion", i)))
                .collect();
            choice_motion::assert_hover_sequence_is_stable(
                &ctx,
                screen,
                &ids,
                layout.cards[0].center(),
                |root| ui.draw(root, &state).command,
            );
        }
        assert_eq!(
            sim.snapshot(),
            state,
            "presentation must leave the core snapshot unchanged"
        );
    }

    #[test]
    fn real_choice_paragraphs_are_centered_and_inside_their_cards() {
        // Collect actual rule-generated descriptions for all thirteen spells;
        // a three-card seed alone misses long utility spell mechanics.
        let mut choices = BTreeMap::new();
        for class in survivors_core::ClassId::ALL {
            for seed in 0..128 {
                for choice in natural_offer_for_class(seed, class)
                    .snapshot()
                    .offer
                    .unwrap()
                    .choices
                {
                    if let UpgradeKind::Skill(id) = choice.kind {
                        let old_len = choices
                            .get(&id)
                            .map_or(0, |old: &UpgradeChoice| old.description_zh.len());
                        if choice.description_zh.len() > old_len {
                            choices.insert(id, choice);
                        }
                    }
                }
                if seed >= 32 && choices.len() == SkillId::ALL.len() {
                    break;
                }
            }
        }
        assert_eq!(
            choices.len(),
            SkillId::ALL.len(),
            "all source Mage and Warrior card kinds must be exercised"
        );
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        for (w, h) in [(960., 640.), (1280., 720.), (1440., 900.), (2560., 1277.)] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let scale = (w / 1600.).min(h / 900.);
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |root| {
                    let layout = UpgradeLayout::new(screen, scale, 3);
                    for choice in choices.values() {
                        let card = layout.cards[1];
                        let content = card_text_layout(
                            root.painter(),
                            card,
                            &card_description(choice, 275.),
                            scale,
                        );
                        let region = content.description;
                        let (position, galley) = texts::card_text_geometry(
                            root.painter(),
                            region,
                            &card_description(choice, 275.),
                            18. * scale,
                            choice.action == UpgradeAction::EnhanceSkill,
                        );
                        let drawn = galley.rect.translate(position.to_vec2());
                        assert!(
                            region.expand(0.1).contains_rect(drawn),
                            "{} paragraph {:?} outside {:?}",
                            choice.title_zh,
                            drawn,
                            region
                        );
                        assert!(
                            (drawn.center().x - region.center().x).abs() < 0.1,
                            "paragraph center drift"
                        );
                        assert!(card.contains_rect(drawn));
                        assert!(
                            drawn.bottom() < card.bottom() - 41.0 * scale,
                            "description overlaps footer"
                        );
                        assert!(
                            drawn.top()
                                > card.top() + (252.0 - content.header_shift + 10.0) * scale,
                            "description overlaps action heading"
                        );
                        assert!(
                            galley
                                .job
                                .sections
                                .iter()
                                .all(|section| section.format.font_id.size + 0.001
                                    >= 18.0 * scale * 0.84),
                            "must preserve the minimum readable font ratio"
                        );
                    }
                },
            );
        }
    }
}
