//! Myth host for benilla's engine-free, stock 1.12 FrameXML runtime.
//! UI core: samwhosung/benilla 03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3.
//! Shared drawing and source text are supplied by menilla-assets::ui.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! The install is read-only. The game snapshot is the only gameplay authority.

mod character;
mod fonts;
mod gpu;
#[cfg(test)]
mod minimap;
mod nameplates;
mod status;

use crate::app::runtime_metrics::{self, Section};
use benilla_formats::Chain;
use benilla_ui::script::{
    ActionSlot, ActionState, CallHost, CallTail, ScriptCall, ScriptValue, UiScript, UnitState,
};
#[cfg(test)]
use benilla_ui::script::{ExtractedQuad, QuadContent};
use menilla_assets::ui::CHARACTER_PREVIEW_TEXTURE;
#[cfg(test)]
use menilla_assets::ui::{Draw, TexturePixels, MINIMAP_COMPOSITE_TEXTURE};
use menilla_world::ui::notifications::{CooldownFact, Notifications};
use menilla_world::ui::{StockUi, UiHost};
use myth::egui::egui;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    error::Error,
    path::Path,
    rc::Rc,
    sync::Arc,
};
use survivors_core::{Phase, SkillId, Snapshot};
use winit::event::{ElementState, WindowEvent};

type UiResult<T> = Result<T, Box<dyn Error>>;
const PIN: &str = "03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3";
fn spell_binding(skill: SkillId) -> (u32, &'static str, &'static str) {
    let definition = skill.definition();
    (definition.spell_id, definition.icon, definition.name_zh)
}

/// The offline game has no realm/session. Original Lua verbs still execute;
/// network-only requests are accounted for as unavailable instead of being
/// replaced by Lua stubs or silently creating gameplay state.
#[derive(Default)]
struct OfflineHost {
    source: menilla_world::ui::nameplates::SourceHostState,
    selected_target: Option<u64>,
    target_notifications: Notifications,
    unavailable: HashSet<String>,
    action_uses: u64,
    binding_input: Vec<benilla_ui::script::BindingInput>,
}
struct CombatRelations {
    target: Option<u64>,
    enemies: HashSet<u64>,
}
impl benilla_ui::script::UnitRelations for CombatRelations {
    fn holds(&self, g: u64) -> bool {
        g == 1 || self.target == Some(g) || self.enemies.contains(&g)
    }
    fn reaction(&self, a: u64, b: u64) -> Option<u8> {
        (self.holds(a) && self.holds(b)).then_some(if a == b || (a != 1 && b != 1) { 4 } else { 1 })
    }
    fn can_attack(&self, a: u64, b: u64) -> Option<bool> {
        (self.holds(a) && self.holds(b)).then_some(a != b && (a == 1 || b == 1))
    }
    fn can_assist(&self, a: u64, b: u64) -> Option<bool> {
        (self.holds(a) && self.holds(b)).then_some(a == b || (a != 1 && b != 1))
    }
    fn can_cooperate(&self, a: u64, b: u64) -> Option<bool> {
        self.can_assist(a, b)
    }
    fn is_pvp(&self, g: u64) -> Option<bool> {
        self.holds(g).then_some(false)
    }
}
impl CallHost for OfflineHost {
    fn apply(&mut self, script: &mut UiScript, call: ScriptCall) -> Option<CallTail> {
        if self.source.apply(&call) {
            return Some(Box::new(|_| {}));
        }
        if matches!(call, ScriptCall::ClearTarget) {
            self.selected_target = None;
            self.target_notifications
                .publish_unit(script, "target", None);
            return Some(Box::new(|_| {}));
        }
        if let ScriptCall::Input(input) = call {
            self.binding_input.extend(script.take_binding_input());
            self.binding_input.push(input);
            return Some(Box::new(|_| {}));
        }
        if matches!(call, ScriptCall::UseAction(_)) {
            self.action_uses += 1;
        } else {
            self.unavailable.insert(format!("{call:?}"));
        }
        None
    }
}

impl UiHost for OfflineHost {
    fn source_state(&self) -> &menilla_world::ui::nameplates::SourceHostState {
        &self.source
    }
    fn source_state_mut(&mut self) -> &mut menilla_world::ui::nameplates::SourceHostState {
        &mut self.source
    }
    fn diagnostics(&self) -> Value {
        json!({"calls":self.action_uses,"unavailable_requests":self.unavailable})
    }
}

// Only the pure host text is cached; the original Lua writers still run each frame.
type RacialTextKey = (
    survivors_core::RaceId,
    survivors_i18n::Locale,
    &'static str,
    u32,
    u32,
);
type CharacterStatsKey = (survivors_i18n::Locale, [u32; 22]);

/// Original FrameXML owns the frames, scripts, textures and anchors. This host
/// supplies their game data and converts their extracted draw list to Myth.
pub struct WowUi {
    backend: StockUi<OfflineHost>,
    classes: benilla_formats::ChrClasses,
    races: benilla_formats::ChrRaces,
    hovered_unit: Option<u64>,
    nameplate_units: Vec<menilla_world::ui::nameplates::NameplateUnit>,
    nameplate_player_level: u32,
    nameplate_flashes: HashSet<u64>,
    target_run: Option<u64>,
    guardian_bar: Option<u64>,
    status: status::StatusFeed,
    inventory: benilla_ui::script::InventorySlots,
    gear_icons: HashMap<u32, String>,
    notifications: Notifications,
    last_region: Option<survivors_core::RegionId>,
    last_racial: Option<survivors_core::RaceId>,
    racial_text_commands: Option<(RacialTextKey, [String; 2])>,
    character_stats_commands: Option<(CharacterStatsKey, [String; 2])>,
    player_sex: u8,
    last_spells: Vec<String>,
    active_phase: Phase,
    action_uses: u64,
}

impl WowUi {
    pub fn take_binding_input(&mut self) -> Vec<benilla_ui::script::BindingInput> {
        self.backend
            .host
            .binding_input
            .extend(self.backend.script.take_binding_input());
        std::mem::take(&mut self.backend.host.binding_input)
    }
    pub fn script(&self) -> &UiScript {
        &self.backend.script
    }
    pub fn prepare_combat_text(
        &mut self,
        text: &mut crate::presentation::combat_text::CombatText,
        view_projection: &myth::math::Mat4,
    ) {
        self.backend
            .prepare_combat_text(&mut text.backend, view_projection);
    }
    pub fn cvar(&self, name: &str) -> Option<String> {
        self.backend.script.cvar(name)
    }
    pub fn set_player_sex(&mut self, sex: u8) {
        self.player_sex = sex.min(1);
    }
    pub fn take_sounds(&mut self) -> Vec<benilla_ui::script::SoundRequest> {
        self.backend.script.take_sounds()
    }

    pub fn take_music(&mut self) -> Vec<benilla_ui::script::MusicRequest> {
        self.backend.script.take_music()
    }

    pub fn new(data: &Path, size: (u32, u32)) -> UiResult<Self> {
        let mut chain = Chain::open(data)?;
        let classes = benilla_formats::load_chr_classes(&mut chain)?;
        let races = benilla_formats::load_chr_races(&mut chain)?;
        let chain = Arc::new(chain);
        let font_atlas = fonts::load(data)?;
        let mut backend = StockUi::load_with_host(
            chain,
            size.0 as f32,
            size.1 as f32,
            OfflineHost::default(),
            font_atlas,
            |script, _host| {
                script.register_cvars([
                    ("cameraDistanceMax", "15"),
                    ("cameraYawMoveSpeed", "180"),
                    ("realmName", "Myth"),
                    ("autoSelfCast", "1"),
                    ("uiScale", "1"),
                    ("useUiScale", "0"),
                ]);
                script.set_unit("player", Some(player_state(None, &classes, &races)));
                Ok(())
            },
            |script, host| {
                // Game content is the only addon; the shared host loads stock files.
                script.hosted(host, |s| {
                    s.run_chunk_named(include_bytes!("wow_ui/survivors.lua"), "@MythSurvivors.lua")
                })?;
                let racial = survivors_core::HUMAN_PERCEPTION;
                script.set_action(
                    8,
                    Some(ActionSlot {
                        texture: Some(format!("Interface\\Icons\\{}", racial.icon)),
                        action: racial.spell_id,
                        ..Default::default()
                    }),
                );
                Ok(())
            },
        )?;
        // Stock cooldown's inactive sentinel is zero. Gameplay time stays core-owned.
        backend.script.hosted(&mut backend.host, |s| {
            s.tick(1.);
            s.fire_event("ACTIONBAR_SLOT_CHANGED", vec![ScriptValue::Int(8)]);
        });
        backend.errors.extend(backend.script.take_errors());
        backend.map_origin = [-9396., -633.];
        backend.minimap_directory = "Azeroth".into();
        backend.character_reserved_fraction = 0.23;
        let item_displays =
            benilla_formats::load_item_display_catalog(&mut { Chain::open(data)? })?;
        let mut gear_icons = HashMap::new();
        for class in survivors_core::ClassId::ALL {
            for id in survivors_core::GearId::for_class(class) {
                let display = id.definition().display_id;
                // Apprentice shoulders retain source display 0 (no model).
                // Match their red/gold icon without changing the equipped model.
                let icon_display = if display == 0 {
                    survivors_core::GearId::from_parts_for_class(class, id.slot_index(), 1)
                        .unwrap()
                        .definition()
                        .display_id
                } else {
                    display
                };
                if let Some(icon) = item_displays.get(icon_display).and_then(|d| d.icon.clone()) {
                    // Source display 0 means no model for several different
                    // classes/slots. Key icons by item, never by that sentinel.
                    gear_icons.insert(id.raw(), icon);
                }
            }
        }
        let mut ui = Self {
            backend,
            classes,
            races,
            hovered_unit: None,
            nameplate_units: Vec::new(),
            nameplate_player_level: 1,
            nameplate_flashes: HashSet::new(),
            target_run: None,
            guardian_bar: None,
            status: status::StatusFeed::new(data)?,
            inventory: Default::default(),
            gear_icons,
            notifications: Notifications::default(),
            last_region: None,
            last_racial: None,
            racial_text_commands: None,
            character_stats_commands: None,
            player_sex: 1,
            last_spells: Vec::new(),
            active_phase: Phase::Menu,
            action_uses: 0,
        };
        ui.rebuild();
        println!(
            "benilla_ui pin={PIN} shared_host=menilla-world files={} frames={} load_errors={} textures={}",
            ui.backend.loaded_files,
            ui.backend.loaded_frames,
            ui.backend.errors.len(),
            ui.backend.textures.len()
        );
        Ok(ui)
    }

    #[cfg(test)]
    pub fn set_map_origin(&mut self, wow_x: f32, wow_y: f32) {
        self.backend.map_origin = [wow_x, wow_y];
    }
    pub fn set_map_region(&mut self, region: &Value) {
        self.backend.set_map_region(region);
        self.backend.script.set_minimap_inside(false);
    }
    pub fn set_facing(&mut self, radians: f32) {
        self.backend.facing = radians;
    }
    fn set_action_slots(&mut self, snapshot: &Snapshot) -> bool {
        let descriptions: Vec<_> = snapshot
            .skills
            .iter()
            .map(|skill| {
                format!(
                    "等级 {} · {}\n伤害 {:.1} · 冷却 {:.2} 秒\n法术强化累计增伤 +{:.0}%",
                    skill.level,
                    skill.rarity.label_zh(),
                    skill.damage,
                    skill.cooldown,
                    skill.damage_bonus * 100.
                )
            })
            .collect();
        let signature: Vec<_> = snapshot
            .skills
            .iter()
            .zip(&descriptions)
            .map(|(skill, description)| format!("{:?}:{description}", skill.id))
            .collect();
        if signature == self.last_spells {
            return false;
        }
        for i in 0..survivors_core::MAX_SPELL_SLOTS {
            let binding = snapshot.skills.get(i).map(|skill| spell_binding(skill.id));
            self.backend.script.set_action(
                (i + 1) as u32,
                binding.map(|(id, icon, _)| ActionSlot {
                    texture: Some(format!("Interface\\Icons\\{icon}")),
                    action: id,
                    ..Default::default()
                }),
            );
            let name = binding.map_or("", |(_, _, name)| name);
            let description = descriptions.get(i).map_or("", String::as_str);
            let command = format!(
                "MythSurvivorsSetSpellSlot({}, {}, {})",
                i + 1,
                serde_json::to_string(name).expect("spell name"),
                serde_json::to_string(description).expect("spell description")
            );
            if let Err(e) = self.backend.script.run(&command) {
                self.backend.errors.push(e.to_string());
            }
        }
        self.last_spells = signature;
        true
    }
    pub fn selected_target(&self) -> Option<u64> {
        self.backend.host.selected_target
    }
    pub fn sync_world_hover(
        &mut self,
        snapshot: &Snapshot,
        hover: Option<crate::presentation::wow_world::WorldHover>,
        looking: bool,
    ) {
        use crate::presentation::wow_world::WorldHover;
        let guid = (snapshot.phase == Phase::Playing && !looking)
            .then(|| match hover {
                Some(WorldHover::Enemy(id)) => Some(id + 100),
                Some(WorldHover::Loot(_)) => None,
                None => self.backend.hovered_nameplate(),
            })
            .flatten();
        let unit = snapshot
            .enemies
            .iter()
            .find(|enemy| Some(enemy.id + 100) == guid && enemy.hp > 0.);
        self.hovered_unit = unit.map(|unit| unit.id + 100);
        self.backend.sync_world_hover(unit.map(|enemy| {
            menilla_world::ui::world_hover::UnitHover {
                unit: enemy_state(enemy, snapshot.region_id),
                // EnemySnapshot exposes no UNIT_FIELD_TARGET; do not infer it from AI.
                target: 0,
            }
        }));
    }
    pub fn select_target(&mut self, target: Option<u64>) {
        if self.selected_target() != target {
            self.backend.target_portrait_ready = false;
        }
        self.backend.host.selected_target = target;
    }
    pub fn set_target_portrait_ready(&mut self, ready: bool) {
        if self.backend.target_portrait_ready != ready {
            self.backend.target_portrait_ready = ready;
            self.rebuild();
        }
    }
    pub fn set_player_portrait_ready(&mut self, ready: bool) {
        if self.backend.player_portrait_ready != ready {
            self.backend.player_portrait_ready = ready;
            self.rebuild();
        }
    }
    pub fn update(&mut self, s: &Snapshot, dt: f32, size: (u32, u32)) {
        // These disjoint child spans retain the host feed/tick/publication order.
        let bindings_timing = runtime_metrics::section(Section::UiBindings);
        self.feed_nameplates(s);
        self.backend.begin_frame();
        if self.target_run != Some(s.run_id) {
            // Publish the deselect while the previous target notification still
            // exists. Resetting first loses the edge that hides TargetFrame.
            self.select_target(None);
            self.hovered_unit = None;
            self.nameplate_flashes.clear();
            self.backend.sync_world_hover(None);
            self.backend.script.host_out(|script| {
                self.backend
                    .host
                    .target_notifications
                    .publish_unit(script, "target", None);
            });
            self.backend.script.hosted(&mut self.backend.host, |_| ());
            if let Err(error) = self.backend.script.run("MythSurvivorsPanelRequest=nil") {
                self.backend.errors.push(error.to_string());
            }
            self.notifications.reset();
        }
        if self.target_run != Some(s.run_id) || s.phase == Phase::Menu {
            self.select_target(None);
            self.target_run = Some(s.run_id);
        }
        let target = s
            .enemies
            .iter()
            .find(|e| Some(e.id) == self.selected_target() && e.hp > 0.);
        self.select_target(target.map(|e| e.id));
        let guardian = s
            .guardians
            .lairs
            .iter()
            .filter(|l| l.status == survivors_core::GuardianStatus::Awake)
            .filter_map(|l| s.enemies.iter().find(|e| Some(e.id) == l.entity_id))
            .min_by(|a, b| {
                let distance = |e: &survivors_core::EnemySnapshot| {
                    if Some(e.id) == self.selected_target() {
                        0.
                    } else {
                        (e.position - s.hero.position).length_squared() + 1.
                    }
                };
                distance(a).total_cmp(&distance(b))
            });
        self.guardian_bar = guardian.map(|g| g.id);
        let guardian_command = if let Some(g) = guardian {
            format!(
                "MythSurvivorsGuardian({}, {}, {})",
                serde_json::to_string(&enemy_name(g, s.region_id)).unwrap(),
                g.hp,
                g.max_hp
            )
        } else {
            "MythSurvivorsGuardian(nil,0,1)".into()
        };
        self.backend.script.host_out(|script| {
            script.set_unit_relations(Some(Rc::new(CombatRelations {
                target: target.map(|e| e.id + 100),
                enemies: s.enemies.iter().map(|enemy| enemy.id + 100).collect(),
            })));
            self.backend.host.target_notifications.publish_unit(
                script,
                "target",
                target.map(|e| enemy_state(e, s.region_id)),
            );
        });
        self.backend
            .script
            .hosted(&mut self.backend.host, |script| {
                if let Err(e) = script.run(&guardian_command) {
                    self.backend.errors.push(e.to_string());
                }
            });
        if self.active_phase == Phase::Playing && s.phase != Phase::Playing {
            self.backend.suspend_input();
        }
        if self.backend.size != size {
            self.backend.resize(size.0, size.1);
        }
        self.active_phase = s.phase;
        self.backend.set_minimap_view(
            [s.hero.position.x, s.hero.position.z],
            s.hero.locomotion.facing,
            myth::prelude::Vec3::new(
                s.hero.position.x,
                s.hero.ground_y + s.hero.jump.height,
                s.hero.position.z,
            ),
            s.hero.ground_y,
        );
        self.backend.map_markers = s
            .guardians
            .lairs
            .iter()
            .map(|lair| {
                (
                    myth::math::Vec2::new(lair.position.x, lair.position.z),
                    6,
                    match lair.status {
                        survivors_core::GuardianStatus::Awake => [1., 1., 1., 1.],
                        survivors_core::GuardianStatus::Dormant => [1., 0.85, 0.45, 1.],
                        survivors_core::GuardianStatus::Empty => [0.45, 0.45, 0.45, 0.65],
                    },
                )
            })
            .collect();
        self.backend.facing = s.hero.locomotion.facing;
        let slots_changed = self.set_action_slots(s);
        self.backend
            .script
            .hosted(&mut self.backend.host, |script| {
                script.set_minimap_player(Some((
                    self.backend.map_origin[0] - s.hero.position.z,
                    self.backend.map_origin[1] - s.hero.position.x,
                )));
                script.set_minimap_player_facing(self.backend.facing);
                let mut player = player_state(Some(s), &self.classes, &self.races);
                player.sex = self.player_sex + 2;
                let player_changed =
                    self.notifications
                        .publish_unit(script, "player", Some(player));
                let xp_changed = self.notifications.publish_xp(
                    script,
                    s.hero.xp as u32,
                    s.hero.xp_to_next as u32,
                );
                if self.last_region != Some(s.region_id) {
                    let name = s.region_id.name_zh();
                    script.set_zone_texts(benilla_ui::script::ZoneTexts {
                        zone: name.into(),
                        real_zone: name.into(),
                        minimap: name.into(),
                        ..Default::default()
                    });
                    script.fire_event("MINIMAP_ZONE_CHANGED", vec![]);
                    script.fire_event("ZONE_CHANGED_NEW_AREA", vec![]);
                    self.last_region = Some(s.region_id);
                }
                let now = script.now();
                let racial = s.racial;
                let racial_changed = self.last_racial != Some(s.race_id);
                if racial_changed {
                    script.set_action(
                        8,
                        Some(ActionSlot {
                            texture: Some(format!("Interface\\Icons\\{}", racial.definition.icon)),
                            action: racial.definition.spell_id,
                            ..Default::default()
                        }),
                    );
                    self.last_racial = Some(s.race_id);
                }
                // Cache pure text/escaping only. Re-run the original assignments
                // every frame, retaining stock handler overwrite and tick order.
                let text_key = (
                    s.race_id,
                    survivors_i18n::current_locale(),
                    racial.definition.key,
                    racial.cooldown.to_bits(),
                    racial.duration.to_bits(),
                );
                if self.racial_text_commands.as_ref().is_none_or(|(key, _)| *key != text_key) {
                    let description = crate::ui::messages::format(
                        "appearance.racial_tooltip",
                        &[
                            ("cooldown", format!("{:.1}", racial.cooldown)),
                            ("duration", format!("{:.1}", racial.duration)),
                            ("description", crate::ui::content_text::race_description(s.race_id)),
                        ],
                    );
                    let name = serde_json::to_string(survivors_i18n::text(&format!(
                        "ability.{}.name", racial.definition.key,
                    ))).unwrap();
                    let description = serde_json::to_string(&description).unwrap();
                    self.racial_text_commands = Some((text_key, [false, true].map(|active| {
                        format!("MythSurvivorsSetRacialSlot({name},{description}); ActionButton8:SetChecked({active})")
                    })));
                }
                let command = &self.racial_text_commands.as_ref().expect("racial text prepared").1
                    [usize::from(racial.active_remaining > 0.)];
                if let Err(error) = script.run(command) {
                    self.backend.errors.push(error.to_string());
                }
                let cooldown_changed = self
                    .notifications
                    .stage_cooldowns(script, cooldown_facts(s, now));
                if slots_changed {
                    script.fire_event("ACTIONBAR_SLOT_CHANGED", vec![ScriptValue::Int(0)]);
                }
                if racial_changed {
                    script.fire_event("ACTIONBAR_SLOT_CHANGED", vec![ScriptValue::Int(8)]);
                }
                Notifications::flush_cooldowns(script, cooldown_changed);
                if player_changed || xp_changed {
                    if let Err(e) = script.run("MythSurvivorsRefreshBars()") {
                        self.backend
                            .errors
                            .push(format!("MythSurvivorsRefreshBars: {e}"));
                    }
                }
                drop(bindings_timing);
                let tick_timing = runtime_metrics::section(Section::StockUiTick);
                script.tick(if s.phase == Phase::Playing && !s.waiting_for_movement {
                    dt.clamp(0., 0.25)
                } else {
                    0.
                });
                drop(tick_timing);
            });
        let bindings_timing = runtime_metrics::section(Section::UiBindings);
        let selected_target = self.selected_target();
        self.status.sync(
            &mut self.backend.script,
            &mut self.backend.host,
            s,
            selected_target,
            &mut self.backend.errors,
        );
        self.sync_character(s);
        self.action_uses = self.backend.host.action_uses;
        // Automatic casts remain core-owned; action buttons expose icons, tooltips,
        // highlight and cooldown without inventing a second manual-cast path.
        self.backend
            .errors
            .extend(self.backend.script.take_errors());
        drop(bindings_timing);
        let rebuild_timing = runtime_metrics::section(Section::StockUiRebuild);
        self.rebuild();
        drop(rebuild_timing);
    }
    pub fn on_event(&mut self, event: &WindowEvent, scale: f64) -> bool {
        if !matches!(self.active_phase, Phase::Menu | Phase::Playing) {
            self.backend.suspend_input();
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            if event.state == ElementState::Pressed
                && !event.repeat
                && self.active_phase == Phase::Playing
            {
                use winit::keyboard::{KeyCode, PhysicalKey};
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::KeyN) => {
                        if let Err(error) = self
                            .backend
                            .script
                            .run("MythSurvivorsPanelRequest='talents'")
                        {
                            self.backend.errors.push(error.to_string());
                        }
                        return true;
                    }
                    PhysicalKey::Code(KeyCode::KeyC) => {
                        self.toggle_character();
                        return true;
                    }
                    _ => {}
                }
            }
        }
        self.backend.on_event(event, scale)
    }
    /// Physical pixels; the caller divides by window DPI for egui logical rects.
    pub fn pointer_regions(&self) -> Vec<egui::Rect> {
        self.backend.pointer_regions()
    }
    pub fn hit_test_pixel(&self, pixel: [f32; 2]) -> bool {
        self.backend.hit_test_pixel(pixel)
    }
    pub fn prepare_render(&mut self, engine: &myth::prelude::Engine) {
        self.backend.prepare_render(engine);
    }
    fn rebuild(&mut self) {
        self.backend.set_visible(self.active_phase != Phase::Menu);
        self.backend.rebuild();
    }
    pub fn stats(&self) -> Value {
        json!({"world_hover":{"guid":self.backend.script.world_mouseover(),"hovered_unit":self.hovered_unit},"nameplates":self.backend.diagnostics()["nameplates"],"backend":"benilla FrameXML/Lua on Myth GPU","pin":PIN,"stock_files":self.backend.loaded_files,
            "stock_frames":self.backend.loaded_frames,"draw_quads":self.backend.draws.len(),"textures":self.backend.textures.len(),
            "glyphs":self.backend.font_atlas.stats()["glyph_cells"],"font_fallback":self.backend.font_atlas.stats(),"missing_textures":self.backend.missing,"script_errors":self.backend.errors,
            "portrait":"live native MPQ mage with source M2 camera","portrait_loaded":self.backend.render.has_player_portrait() && self.backend.player_portrait_ready,
            "character_model":{"backend":"same-device retained texture in FrameXML painter order",
                "registered":self.backend.render.has_character_preview(),
                "draw_quads":self.backend.draws.iter().filter(|d|d.texture==CHARACTER_PREVIEW_TEXTURE).count(),
                "source_size":[512,640],"reserved_stats_fraction":0.23},
            "minimap_tiles":self.backend.minimap_tiles.values().filter(|id|id.is_some()).count(),
            "minimap":{"map_directory":self.backend.minimap_directory,"interior":self.backend.minimap_interior.evidence(),"composite_tiles":self.backend.minimap_draws.len(),"world_xy":menilla_world::ui::minimap::wow_position(self.backend.map_origin,self.backend.player),"grid":menilla_world::ui::minimap::grid(menilla_world::ui::minimap::wow_position(self.backend.map_origin,self.backend.player)),"required_tiles":menilla_world::ui::minimap::tiles(menilla_world::ui::minimap::wow_position(self.backend.map_origin,self.backend.player),self.backend.script.minimap_radius_yd()),"missing_tiles":self.backend.minimap_tiles.iter().filter(|(_,id)|id.is_none()).map(|(tile,_)|tile.clone()).collect::<Vec<_>>(),"radius_yards":self.backend.script.minimap_radius_yd(),"north_up":true,"arrow_screen_direction":[-self.backend.facing.sin(),-self.backend.facing.cos()],"source":"MPQ md5translate.trs + original minimap BLP; original outdoor zoom table"},"action_uses_observed":self.action_uses,
            "action_bar":{"racial_slot":8,"character_button":true,"talent_button":true,"spell_slots":survivors_core::MAX_SPELL_SLOTS,"known_spells":self.last_spells.len(),"spells":self.last_spells,"art":"stock Dwarf 384px strip + original gryphons","xp":"original MainMenuExpBar; core XP"},
            "unavailable_offline_host_calls":self.backend.host.unavailable,
            "status_feed":self.status.stats(),
            "active_cooldown_models":self.backend.script.visible_model_panes().iter().filter(|p|p.play.is_some_and(|h|h.anim_id==0)).count(),
            "selected_target":self.selected_target(),"guardian_bar":self.guardian_bar,"gamma_blending":true,"gameplay_authority":"survivors_core"})
    }
}

fn cooldown_facts(s: &Snapshot, now: f64) -> Vec<CooldownFact> {
    let mut facts: Vec<_> = s
        .skills
        .iter()
        .enumerate()
        .map(|(index, skill)| CooldownFact {
            action: (index + 1) as u32,
            revision: skill.cooldown_revision,
            state: ActionState {
                usable: true,
                spell: Some(spell_binding(skill.id).0),
                cooldown: Some((
                    ((now - f64::from(skill.cooldown - skill.cooldown_remaining)) * 1000.) as i64,
                    (skill.cooldown * 1000.) as u32,
                    skill.cooldown_remaining > 0.,
                )),
                ..Default::default()
            },
        })
        .collect();
    let racial = s.racial;
    facts.push(CooldownFact {
        action: 8,
        revision: racial.cooldown_revision,
        state: ActionState {
            usable: true,
            spell: Some(racial.definition.spell_id),
            cooldown: Some((
                ((now - f64::from(racial.cooldown - racial.cooldown_remaining)) * 1000.) as i64,
                (racial.cooldown * 1000.) as u32,
                racial.cast_sequence > 0 && racial.cooldown_remaining > 0.,
            )),
            ..Default::default()
        },
    });
    facts
}

fn enemy_names() -> &'static HashMap<(u8, u32), &'static str> {
    static NAMES: std::sync::OnceLock<HashMap<(u8, u32), &'static str>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        survivors_core::RegionId::ALL
            .into_iter()
            .flat_map(|region| {
                survivors_core::Config::for_content(survivors_core::ClassId::Mage, region)
                    .enemy_types
                    .into_iter()
                    .map(move |enemy| ((region.raw(), enemy.id), enemy.name_zh))
            })
            .collect()
    })
}
fn enemy_name(e: &survivors_core::EnemySnapshot, region: survivors_core::RegionId) -> String {
    if let Some(boss) = e.boss_id {
        boss.name_zh().into()
    } else if e.archetype_id == 9609 {
        "躁动的灵魂".into()
    } else if e.archetype_id == 9607 {
        "蛛网茧".into()
    } else if e.archetype_id == 9600 {
        "卵囊".into()
    } else {
        enemy_names()
            .get(&(region.raw(), e.archetype_id))
            .map_or_else(|| format!("生物 {}", e.archetype_id), |name| (*name).into())
    }
}
fn enemy_state(e: &survivors_core::EnemySnapshot, region: survivors_core::RegionId) -> UnitState {
    UnitState {
        exists: true,
        has_object: true,
        is_connected: true,
        guid: e.id + 100,
        name: Some(enemy_name(e, region)),
        health: display_health(e.hp),
        max_health: display_health(e.max_hp),
        level: e.level,
        rank: if e.boss {
            3
        } else if e.elite {
            1
        } else {
            0
        },
        reaction: 2,
        player_reaction: 2,
        dead: e.hp <= 0.,
        flags: if e.elite { 0x40 } else { 0 },
        ..Default::default()
    }
}
fn player_state(
    s: Option<&Snapshot>,
    classes: &benilla_formats::ChrClasses,
    races: &benilla_formats::ChrRaces,
) -> UnitState {
    let class = u32::from(
        s.map_or(survivors_core::ClassId::Mage, |s| s.class_id)
            .raw(),
    );
    let race = u32::from(s.map_or(survivors_core::RaceId::Human, |s| s.race_id).raw());
    let race_names = races.names(race);
    UnitState {
        exists: true,
        has_object: true,
        is_player: true,
        is_connected: true,
        player_controlled: true,
        name: Some("Myth".into()),
        health: s.map_or(120, |s| display_health(s.hero.hp)),
        max_health: s.map_or(120, |s| display_health(s.hero.max_hp)),
        power: s.map_or(100, |s| s.hero.power.max(0.).round() as u32),
        max_power: s.map_or(100, |s| s.hero.max_power.max(1.).round() as u32),
        power_type: s.map_or(0, |s| s.hero.power_type),
        level: s.map_or(1, |s| s.hero.level),
        class: classes.name(class).map(str::to_owned),
        class_file: classes.file(class).map(str::to_owned),
        race: race_names.map(|(name, _)| name.to_owned()),
        race_file: race_names.map(|(_, file)| file.to_owned()),
        sex: 3,
        guid: 1,
        dead: s.is_some_and(|s| s.hero.hp <= 0.),
        faction_group: Some(
            if s.is_some_and(|s| s.race_id.faction() == survivors_core::RaceFaction::Horde) {
                "Horde"
            } else {
                "Alliance"
            }
            .into(),
        ),
        faction_group_localized: Some(
            survivors_i18n::text(
                if s.is_some_and(|s| s.race_id.faction() == survivors_core::RaceFaction::Horde) {
                    "appearance.faction.horde"
                } else {
                    "menu.faction.alliance"
                },
            )
            .into(),
        ),
        ..Default::default()
    }
}
fn display_health(hp: f32) -> u32 {
    // Core health is fractional; reserve the stock integer zero for death.
    if hp > 0. {
        hp.ceil().max(1.) as u32
    } else {
        0
    }
}
#[cfg(test)]
fn character_preview_rect(pane: [f32; 4]) -> [f32; 4] {
    menilla_world::ui::character_preview_rect(pane, 0.23)
}

#[cfg(test)]
mod preview_tests {
    use super::character_preview_rect;

    #[test]
    fn live_model_preserves_aspect_and_cannot_cover_reserved_stats() {
        // Wide and narrow panes exercise height and width constrained fitting.
        for pane in [[20., 40., 420., 640.], [20., 40., 140., 640.]] {
            let image = character_preview_rect(pane);
            let width = image[2] - image[0];
            let height = image[3] - image[1];
            assert!((width / height - 512. / 640.).abs() < 1e-5);
            assert!(image[0] >= pane[0] && image[2] <= pane[2]);
            assert!(image[1] >= pane[1]);
            assert!(image[3] <= pane[1] + (pane[3] - pane[1]) * 0.77 + 1e-4);
            assert!(((image[0] + image[2]) - (pane[0] + pane[2])).abs() < 1e-4);
        }
    }
}

#[cfg(test)]
mod target_tests {
    use super::*;
    #[test]
    #[ignore = "requires the generated standalone WoW bundle"]
    fn stock_escape_closes_source_panels_before_requesting_the_game_menu() {
        let data =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs/myth-survivors.mpq");
        let mut ui = WowUi::new(&data, (1280, 720)).unwrap();
        let mut simulation = survivors_core::Simulation::new(42);
        simulation.command(survivors_core::Command::Start).unwrap();
        let snapshot = simulation.snapshot();
        ui.update(&snapshot, 0., (1280, 720));
        let initial_errors = ui.backend.errors.len();

        let escape = |ui: &mut WowUi| {
            ui.backend
                .script
                .hosted(&mut ui.backend.host, |script| {
                    script.execute_binding("TOGGLEGAMEMENU", true)
                })
                .unwrap();
            assert!(!ui
                .script()
                .eval::<bool>("return not not GameMenuFrame:IsShown()")
                .unwrap());
        };
        escape(&mut ui);
        assert_eq!(ui.take_panel_request().as_deref(), Some("pause"));
        assert_eq!(ui.take_panel_request(), None, "consume the request once");

        ui.toggle_character();
        assert!(ui
            .script()
            .eval::<bool>("return not not CharacterFrame:IsShown()")
            .unwrap());
        escape(&mut ui);
        assert_eq!(ui.take_panel_request(), None);
        assert!(!ui
            .script()
            .eval::<bool>("return not not CharacterFrame:IsShown()")
            .unwrap());
        escape(&mut ui);
        assert_eq!(ui.take_panel_request().as_deref(), Some("pause"));

        ui.backend
            .script
            .hosted(&mut ui.backend.host, |script| {
                script.run("ToggleGameMenu(1)")
            })
            .unwrap();
        assert_eq!(ui.take_panel_request().as_deref(), Some("pause"));
        assert!(!ui
            .script()
            .eval::<bool>("return not not GameMenuFrame:IsShown()")
            .unwrap());

        simulation
            .command(survivors_core::Command::Move(survivors_core::Vec2::new(
                1., 0.,
            )))
            .unwrap();
        for _ in 0..120 {
            simulation.step(survivors_core::FIXED_DT);
        }
        let state = simulation.snapshot();
        let id = state.enemies.first().expect("real spawned creature").id;
        ui.backend
            .script
            .run(
                r#"
            MythTargetChanges=0
            local frame=CreateFrame('Frame')
            frame:RegisterEvent('PLAYER_TARGET_CHANGED')
            frame:SetScript('OnEvent',function() MythTargetChanges=MythTargetChanges+1 end)
        "#,
            )
            .unwrap();
        ui.update(&state, 0., (1280, 720));
        ui.select_target(Some(id));
        ui.update(&state, 0., (1280, 720));
        assert_eq!(ui.selected_target(), Some(id));
        assert!(ui.script().frame_visible("TargetFrame"));
        assert_eq!(
            ui.script().eval::<u32>("return MythTargetChanges").unwrap(),
            1
        );

        // Panels still close before selection. A selected target consumes one
        // Escape, then the next reaches the Game menu, as in source UIParent.
        ui.toggle_character();
        escape(&mut ui);
        assert_eq!(ui.selected_target(), Some(id));
        assert_eq!(ui.take_panel_request(), None);
        escape(&mut ui);
        assert_eq!(ui.selected_target(), None);
        assert_eq!(ui.take_panel_request(), None);
        assert!(ui
            .script()
            .eval::<bool>("return not UnitExists('target') and not TargetFrame:IsShown()")
            .unwrap());
        assert_eq!(
            ui.script().eval::<u32>("return MythTargetChanges").unwrap(),
            2
        );
        ui.update(&state, 0., (1280, 720));
        assert_eq!(
            ui.selected_target(),
            None,
            "the snapshot must not revive selection"
        );
        assert_eq!(
            ui.script().eval::<u32>("return MythTargetChanges").unwrap(),
            2
        );
        escape(&mut ui);
        assert_eq!(ui.take_panel_request().as_deref(), Some("pause"));

        // Restart takes the same run-id boundary after a loss or from pause.
        // The target edge must reach Lua before the notification feed resets.
        ui.select_target(Some(id));
        ui.update(&state, 0., (1280, 720));
        ui.set_target_portrait_ready(true);
        assert!(ui.script().frame_visible("TargetFrame"));
        simulation
            .command(survivors_core::Command::Restart)
            .unwrap();
        let restarted = simulation.snapshot();
        assert_ne!(restarted.run_id, state.run_id);
        ui.update(&restarted, 0., (1280, 720));
        assert_eq!(ui.selected_target(), None);
        assert!(!ui.backend.target_portrait_ready);
        assert!(ui
            .script()
            .eval::<bool>("return not UnitExists('target') and not TargetFrame:IsShown()")
            .unwrap());
        assert_eq!(
            ui.script().eval::<u32>("return MythTargetChanges").unwrap(),
            4
        );
        ui.update(&restarted, 0., (1280, 720));
        assert_eq!(
            ui.script().eval::<u32>("return MythTargetChanges").unwrap(),
            4
        );
        assert!(ui.backend.script.take_errors().is_empty());
        assert_eq!(ui.backend.errors.len(), initial_errors);
    }

    #[test]
    fn typed_binding_inputs_keep_hosted_and_unheld_call_order() {
        use benilla_ui::script::{BindingInput, HeldInput};
        let mut script = UiScript::new().unwrap();
        let mut host = OfflineHost::default();
        script.run_binding("PitchUpStart()").unwrap();
        script
            .hosted(&mut host, |s| s.run_binding("PitchDownStart()"))
            .unwrap();
        script.run_binding("PitchUpStop()").unwrap();
        host.binding_input.extend(script.take_binding_input());
        assert_eq!(
            host.binding_input,
            [
                BindingInput::Start(HeldInput::PitchUp),
                BindingInput::Start(HeldInput::PitchDown),
                BindingInput::Stop(HeldInput::PitchUp)
            ]
        );
        assert!(host.unavailable.is_empty());
    }
    #[test]
    fn unit_identity_uses_source_locale_names_and_tokens_without_guessed_rows() {
        let classes = benilla_formats::ChrClasses::from_rows([(8, "Source Mage", "SOURCE_MAGE")]);
        let races = benilla_formats::ChrRaces::from_rows([(1, "Source Human", "SourceHuman")]);
        let sim = survivors_core::Simulation::new(42);
        let before = sim.state_hash();
        let state = player_state(Some(&sim.snapshot()), &classes, &races);
        assert_eq!(state.class.as_deref(), Some("Source Mage"));
        assert_eq!(state.class_file.as_deref(), Some("SOURCE_MAGE"));
        assert_eq!(state.race.as_deref(), Some("Source Human"));
        assert_eq!(state.race_file.as_deref(), Some("SourceHuman"));
        assert_eq!(sim.state_hash(), before);
        let absent = player_state(
            None,
            &benilla_formats::ChrClasses::default(),
            &benilla_formats::ChrRaces::default(),
        );
        assert!(absent.class.is_none() && absent.class_file.is_none());
        assert!(absent.race.is_none() && absent.race_file.is_none());
    }

    #[test]
    #[ignore = "reads installed original FrameXML and local fonts"]
    fn source_hud_keeps_living_health_and_core_resource_labels_across_all_classes_and_forms() {
        use survivors_core::{
            talents_for_class, ClassId, Command, Config, RegionId, Simulation, TalentProfile,
            TalentProfileSnapshot,
        };
        fn entered(class: ClassId, form: Option<&str>) -> Snapshot {
            let mut simulation =
                Simulation::with_config(42, Config::for_content(class, RegionId::Elwynn));
            if let Some(key) = form {
                let definitions = talents_for_class(class);
                let target = definitions.iter().find(|node| node.key == key).unwrap();
                let mut saved = TalentProfileSnapshot::for_class(class);
                saved.total_xp = 1_000_000;
                let mut profile = TalentProfile::from_snapshot(saved).unwrap();
                while profile.ranks()[target.index] == 0 {
                    if profile.learn(target.index).is_ok() {
                        break;
                    }
                    let next = definitions
                        .iter()
                        .find(|node| {
                            node.tree == target.tree
                                && node.row < target.row
                                && !matches!(node.key, "leader_of_pack" | "cat_form")
                                && profile.can_learn(node.index).is_ok()
                        })
                        .expect("a legal source path to the Druid form");
                    profile.learn(next.index).unwrap();
                }
                simulation.restore_talents(profile.snapshot()).unwrap();
            }
            simulation.command(Command::Start).unwrap();
            simulation.snapshot()
        }
        fn assert_bars(ui: &WowUi, state: &Snapshot) {
            let health = display_health(state.hero.hp);
            let max_health = display_health(state.hero.max_hp);
            let power = state.hero.power.max(0.).round() as u32;
            let max_power = state.hero.max_power.max(1.).round() as u32;
            assert!(health > 0);
            let expected_type = state.hero.power_type;
            let check = format!(
                r#"
                local healthBar,powerBar=PlayerFrameHealthBar,PlayerFrameManaBar
                local hmin,hmax=healthBar:GetMinMaxValues()
                local pmin,pmax=powerBar:GetMinMaxValues()
                local hr,hg,hb=healthBar:GetStatusBarColor()
                local pr,pg,pb=powerBar:GetStatusBarColor()
                local info=ManaBarColor[{expected_type}]
                return UnitHealth('player')=={health} and UnitHealthMax('player')=={max_health}
                    and healthBar:GetValue()=={health} and hmin==0 and hmax=={max_health}
                    and healthBar:IsShown() and hg>0.5
                    and healthBar.TextString==PlayerFrameHealthBarText
                    and PlayerFrameHealthBarText:IsShown()
                    and PlayerFrameHealthBarText:GetText()==string.format('%s %d / %d',HEALTH,{health},{max_health})
                    and UnitPowerType('player')=={expected_type}
                    and UnitMana('player')=={power} and UnitManaMax('player')=={max_power}
                    and powerBar:GetValue()=={power} and pmin==0 and pmax=={max_power}
                    and powerBar.prefix==info.prefix and powerBar.tooltipTitle==info.prefix
                    and math.abs(pr-info.r)<0.0001 and math.abs(pg-info.g)<0.0001 and math.abs(pb-info.b)<0.0001
                    and PlayerFrameManaBarText:IsShown()
                    and PlayerFrameManaBarText:GetText()==string.format('%s %d / %d',info.prefix,{power},{max_power})
            "#
            );
            let actual = ui.backend.script.eval::<String>(r#"
                local h=PlayerFrameHealthBar local _,max=h:GetMinMaxValues()
                local r,g,b=h:GetStatusBarColor()
                return string.format('health unit=%s value=%s max=%s rgb=%s,%s,%s text=%s; power type=%s prefix=%s text=%s',
                    tostring(h.unit),tostring(h:GetValue()),tostring(max),tostring(r),tostring(g),tostring(b),
                    tostring(PlayerFrameHealthBarText:GetText()),tostring(UnitPowerType('player')),
                    tostring(PlayerFrameManaBar.prefix),tostring(PlayerFrameManaBarText:GetText()))
            "#).unwrap();
            assert!(
                ui.backend.script.eval::<bool>(&check).unwrap(),
                "{}/{:?}: {actual}",
                state.class_id.key(),
                state.hero.form_spell_id
            );
            assert!(ui.backend.errors.is_empty(), "{:?}", ui.backend.errors);
            // WowUi::update already ran resolve -> extract -> convert. Check
            // the source fill and the actual Myth draw list, not only Lua API
            // values (a zero-width or omitted quad would still look black).
            let quads = ui.backend.script.extract();
            let owned = |quad: &&ExtractedQuad| {
                ui.backend.script.quad_owner_name(quad.target).as_deref()
                    == Some("PlayerFrameHealthBar")
            };
            let frame = quads
                .iter()
                .filter(owned)
                .find(|quad| matches!(quad.content, QuadContent::Frame))
                .and_then(|quad| quad.rect)
                .expect("visible source health frame rect");
            let fill = quads
                .iter()
                .filter(owned)
                .find(|quad| {
                    matches!(&quad.content, QuadContent::Texture { path: Some(path), .. }
                    if path.ends_with("UI-StatusBar"))
                })
                .expect("visible source health fill texture");
            let rect = fill.rect.expect("resolved source health fill rect");
            assert!(fill.alpha > 0. && rect.width() > 0. && rect.height() > 0.);
            assert!(
                (rect.width() - frame.width() * health as f32 / max_health as f32).abs() < 0.01
            );
            let QuadContent::Texture {
                color: Some(color), ..
            } = &fill.content
            else {
                panic!("source health fill must retain its color");
            };
            assert!(color[1] > 0.5 && color[3] > 0.);
            let seam = ui.backend.size.1 as f32 / 768.;
            let corners = [
                [rect.left * seam, (768. - rect.top) * seam],
                [rect.right * seam, (768. - rect.top) * seam],
                [rect.right * seam, (768. - rect.bottom) * seam],
                [rect.left * seam, (768. - rect.bottom) * seam],
            ];
            assert!(
                ui.backend.draws.iter().any(|draw| {
                    draw.corners
                        .iter()
                        .flatten()
                        .zip(corners.iter().flatten())
                        .all(|(actual, expected)| (*actual - *expected).abs() < 0.01)
                        && draw
                            .colors
                            .iter()
                            .all(|color| color[1] > 0.5 && color[3] > 0.)
                }),
                "health fill must reach the Myth final draw list: {actual}"
            );
        }
        let mut ui = WowUi::new(Path::new("Data"), (1600, 900)).unwrap();
        // Actual core snapshots, including source form/talent initialization;
        // no client-side resource state or guessed form -> power mapping.
        for (class, form, spell, power_type) in [
            (ClassId::Mage, None, None, 0),
            (ClassId::Rogue, None, None, 3),
            (ClassId::Warrior, None, None, 1),
            (ClassId::Druid, Some("leader_of_pack"), Some(9634), 1),
            (ClassId::Druid, Some("cat_form"), Some(768), 3),
            (ClassId::Druid, None, None, 0),
            (ClassId::Mage, None, None, 0),
        ] {
            let state = entered(class, form);
            assert_eq!(state.hero.form_spell_id, spell);
            assert_eq!(state.hero.power_type, power_type);
            ui.update(&state, 0., (1600, 900));
            assert_bars(&ui, &state);
        }
        for class in ClassId::ALL {
            // A new HUD is a first entry; the retained one also checks a live
            // class switch with unchanged level/XP and no damage required.
            let state = entered(class, None);
            let mut first_entry =
                WowUi::new(Path::new("Data"), (1600, 900)).unwrap();
            first_entry.update(&state, 0., (1600, 900));
            assert_bars(&first_entry, &state);
            ui.update(&state, 0., (1600, 900));
            assert_bars(&ui, &state);
        }
    }
    #[test]
    fn target_names_include_every_region_roster_and_guardians() {
        for region in survivors_core::RegionId::ALL {
            let config = survivors_core::Config::for_content(survivors_core::ClassId::Mage, region);
            assert!(!config.enemy_types.is_empty());
            for enemy in config.enemy_types {
                assert_eq!(
                    enemy_names().get(&(region.raw(), enemy.id)).copied(),
                    Some(enemy.name_zh),
                    "missing target name in {}: {}",
                    region.key(),
                    enemy.id
                );
            }
        }
    }
    #[test]
    #[ignore = "reads installed original FrameXML and local fonts"]
    fn source_hud_switches_region_class_power_and_power_only_changes() {
        use survivors_core::{ClassId, Config, RegionId, Simulation};
        let mut ui = WowUi::new(Path::new("Data"), (1600, 900)).unwrap();
        let mage = Simulation::new(42).snapshot();
        ui.update(&mage, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>(
                r#"
            local r,g,b=PlayerFrameManaBar:GetStatusBarColor()
            return UnitPowerType('player')==0 and b>r
              and MinimapZoneText:GetText()=='艾尔文森林'
              and PlayerFrameManaBarText:GetText()==string.format('%s 100 / 100',MANA)
        "#
            )
            .unwrap());
        let mut warrior = Simulation::with_config(
            42,
            Config::for_content(ClassId::Warrior, RegionId::Duskwood),
        )
        .snapshot();
        ui.update(&warrior, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>(
                r#"
            local r,g,b=PlayerFrameManaBar:GetStatusBarColor()
            local _,class=UnitClass('player')
            return UnitPowerType('player')==1 and class=='WARRIOR' and r>b
              and GetZoneText()=='暮色森林' and MinimapZoneText:GetText()=='暮色森林'
              and PlayerFrameManaBarText:GetText()==string.format('%s 0 / 100',RAGE)
        "#
            )
            .unwrap());
        // No health, XP or level change: rage alone must invalidate the bars.
        warrior.hero.power = 37.;
        ui.update(&warrior, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>(
                r#"
            return UnitMana('player')==37 and PlayerFrameManaBar:GetValue()==37
              and PlayerFrameManaBarText:GetText()==string.format('%s 37 / 100',RAGE)
        "#
            )
            .unwrap());
        for slot in [0, 2, 8] {
            let id =
                survivors_core::GearId::from_parts_for_class(ClassId::Warrior, slot, 0).unwrap();
            assert!(
                ui.gear_icons.contains_key(&id.raw()),
                "missing Warrior icon {slot}"
            );
        }
        ui.update(&mage, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>(
                r#"
            local r,g,b=PlayerFrameManaBar:GetStatusBarColor()
            return UnitPowerType('player')==0 and b>r
              and MinimapZoneText:GetText()=='艾尔文森林'
        "#
            )
            .unwrap());
        assert!(ui.backend.errors.is_empty(), "{:?}", ui.backend.errors);
    }

    #[test]
    #[ignore = "reads installed original FrameXML and local fonts"]
    fn source_target_frame_tracks_selection_health_classification_and_clear() {
        let mut ui = WowUi::new(Path::new("Data"), (1600, 900)).unwrap();
        let mut sim = survivors_core::Simulation::new(42);
        sim.command(survivors_core::Command::Start).unwrap();
        sim.command(survivors_core::Command::Move(survivors_core::Vec2::new(
            1., 0.,
        )))
        .unwrap();
        for _ in 0..120 {
            sim.step(survivors_core::FIXED_DT);
        }
        let mut state = sim.snapshot();
        let e = state.enemies.first_mut().expect("real spawned creature");
        e.elite = true;
        let id = e.id;
        ui.update(&state, 0., (1600, 900));
        ui.select_target(Some(id));
        ui.update(&state, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return TargetFrame:IsShown() and UnitExists('target')")
            .unwrap());
        assert_eq!(
            ui.backend
                .script
                .eval::<String>("return UnitClassification('target')")
                .unwrap(),
            "elite"
        );
        assert_eq!(
            ui.backend
                .script
                .eval::<String>("return TargetFrameTexture:GetTexture()")
                .unwrap(),
            r"Interface\TargetingFrame\UI-TargetingFrame-Elite"
        );
        state.enemies.first_mut().unwrap().hp = 7.5;
        ui.update(&state, 0., (1600, 900));
        assert_eq!(
            ui.backend
                .script
                .eval::<u32>("return UnitHealth('target')")
                .unwrap(),
            8
        );
        state.enemies.clear();
        ui.update(&state, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return not TargetFrame:IsShown()")
            .unwrap());
        // This is a real settled Warrior cast, reused from the CPU contract.
        // Original MPQ TargetFrame.lua must turn the UnitDebuff into an icon.
        let (dot, applied, mut warrior) = status::tests::applied_warrior_rend();
        ui.update(&applied, 0., (1600, 900));
        ui.select_target(Some(dot.target));
        ui.update(&applied, 0., (1600, 900));
        assert!(ui.backend.script.eval::<bool>(
            "return TargetFrame:IsShown() and TargetFrameDebuff1:IsShown() and not TargetFrameDebuff2:IsShown()"
        ).unwrap());
        let (source_icon, stacks): (String, u8) = ui
            .backend
            .script
            .eval("return UnitDebuff('target',1)")
            .unwrap();
        assert_eq!(u32::from(stacks), dot.stacks);
        let visible_icon: String = ui
            .backend
            .script
            .eval("return TargetFrameDebuff1Icon:GetTexture()")
            .unwrap();
        assert_eq!(
            visible_icon.to_ascii_lowercase(),
            source_icon.to_ascii_lowercase()
        );
        ui.backend.script.run("GameTooltip:SetOwner(TargetFrameDebuff1,'ANCHOR_RIGHT'); GameTooltip:SetUnitDebuff('target',1)").unwrap();
        assert!(!ui
            .backend
            .script
            .eval::<String>("return GameTooltipTextLeft1:GetText()")
            .unwrap()
            .is_empty());
        warrior.command(survivors_core::Command::Restart).unwrap();
        ui.update(&warrior.snapshot(), 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return not TargetFrame:IsShown()")
            .unwrap());
        assert!(ui.backend.errors.is_empty(), "{:?}", ui.backend.errors);
    }
}
