//! Myth host for benilla's engine-free, stock 1.12 FrameXML runtime.
//! UI core: samwhosung/benilla 03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3.
//! The Myth drawing adapter retains its original 7a403d0 source mechanisms.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! The install is read-only. The game snapshot is the only gameplay authority.

mod character;
mod fonts;
mod gpu;
mod measure;
mod minimap;
mod status;

use benilla_formats::Chain;
use benilla_ui::{
    script::{
        ActionSlot, ActionState, BlendMode, CallHost, CallTail, ExtractedQuad, JustifyH, JustifyV,
        QuadContent, ScriptCall, ScriptValue, TexCoords, UiScript, UnitState,
    },
    widget::{ModelFileFacts, SequenceFacts},
};
use myth::egui::egui;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    error::Error,
    path::Path,
    rc::Rc,
};
use survivors_core::{Phase, SkillId, Snapshot};
use winit::event::{ElementState, MouseButton, WindowEvent};

type UiResult<T> = Result<T, Box<dyn Error>>;
const PIN: &str = "03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3";
const COOLDOWN: &str = r"Interface\Cooldown\UI-Cooldown-Indicator.mdx";
const FULL_UV: [[f32; 2]; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
/// The single same-device live character view, outside the uploaded BLP atlas.
const CHARACTER_PREVIEW_TEXTURE: usize = usize::MAX;
const TARGET_PORTRAIT_TEXTURE: usize = usize::MAX - 1;
const PLAYER_PORTRAIT_TEXTURE: usize = usize::MAX - 2;
const MINIMAP_COMPOSITE_TEXTURE: usize = usize::MAX - 3;

fn spell_binding(skill: SkillId) -> (u32, &'static str, &'static str) {
    let definition = skill.definition();
    (definition.spell_id, definition.icon, definition.name_zh)
}

pub(super) struct TexturePixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
#[derive(Clone)]
pub(super) struct Draw {
    pub corners: [[f32; 2]; 4],
    pub uv: [[f32; 2]; 4],
    pub colors: [[f32; 4]; 4],
    pub texture: usize,
    pub blend: BlendMode,
    pub circular: bool,
    pub desaturated: bool,
    pub clip: [f32; 4],
    pub circle_rect: Option<[f32; 4]>,
}
#[derive(Clone)]
struct Glyph {
    texture: usize,
    metrics: fontdue::Metrics,
}

/// The offline game has no realm/session. Original Lua verbs still execute;
/// network-only requests are accounted for as unavailable instead of being
/// replaced by Lua stubs or silently creating gameplay state.
#[derive(Default)]
struct OfflineHost {
    unavailable: HashSet<String>,
    action_uses: u64,
}
struct CombatRelations {
    target: Option<u64>,
}
impl benilla_ui::script::UnitRelations for CombatRelations {
    fn holds(&self, g: u64) -> bool {
        g == 1 || self.target == Some(g)
    }
    fn reaction(&self, a: u64, b: u64) -> Option<u8> {
        (self.holds(a) && self.holds(b)).then_some(if a == b { 4 } else { 1 })
    }
    fn can_attack(&self, a: u64, b: u64) -> Option<bool> {
        (self.holds(a) && self.holds(b)).then_some(a != b)
    }
    fn can_assist(&self, a: u64, b: u64) -> Option<bool> {
        (self.holds(a) && self.holds(b)).then_some(a == b)
    }
    fn can_cooperate(&self, a: u64, b: u64) -> Option<bool> {
        self.can_assist(a, b)
    }
    fn is_pvp(&self, g: u64) -> Option<bool> {
        self.holds(g).then_some(false)
    }
}
impl CallHost for OfflineHost {
    fn apply(&mut self, _script: &mut UiScript, call: ScriptCall) -> Option<CallTail> {
        if matches!(call, ScriptCall::UseAction(_)) {
            self.action_uses += 1;
        } else {
            self.unavailable.insert(format!("{call:?}"));
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PlayerStatusKey {
    health: u32,
    level: u32,
    xp: u32,
    xp_to_next: u32,
    max_health: u32,
    power: u32,
    max_power: u32,
    power_type: u8,
}

/// Original FrameXML owns the frames, scripts, textures and anchors. This host
/// supplies their game data and converts their extracted draw list to Myth.
pub struct WowUi {
    script: UiScript,
    host: OfflineHost,
    chain: Chain,
    size: (u32, u32),
    textures: Vec<TexturePixels>,
    texture_ids: HashMap<String, usize>,
    missing: HashSet<String>,
    fonts: Rc<RefCell<fonts::FontBook>>,
    font_seam: Rc<Cell<f32>>,
    glyphs: HashMap<(String, u32, char), Glyph>,
    draws: Vec<Draw>,
    pointer_regions: Vec<egui::Rect>,
    pointer: (f32, f32),
    captured: bool,
    player_portrait_ready: bool,
    selected_target: Option<u64>,
    last_target: Option<u64>,
    target_run: Option<u64>,
    guardian_bar: Option<u64>,
    status: status::StatusFeed,
    target_portrait_ready: bool,
    character_rect: Option<egui::Rect>,
    inventory: benilla_ui::script::InventorySlots,
    gear_icons: HashMap<u32, String>,
    minimap_catalog: benilla_formats::MinimapTranslate,
    minimap_tiles: HashMap<String, Option<usize>>,
    minimap_directory: String,
    minimap_interior: minimap::Interior,
    minimap_draws: Vec<Draw>,
    minimap_feet: myth::prelude::Vec3,
    player: survivors_core::Vec2,
    map_markers: Vec<(survivors_core::Vec2, u32, [f32; 4])>,
    map_origin: [f32; 2],
    facing: f32,
    loaded_files: usize,
    loaded_frames: usize,
    errors: Vec<String>,
    last_status: Option<PlayerStatusKey>,
    last_region: Option<survivors_core::RegionId>,
    last_racial: Option<survivors_core::RaceId>,
    player_sex: u8,
    last_spells: Vec<String>,
    active_phase: Phase,
    action_uses: u64,
    render: gpu::RenderData,
}

impl WowUi {
    pub fn set_player_sex(&mut self, sex: u8) {
        self.player_sex = sex.min(1);
    }
    pub fn take_sounds(&mut self) -> Vec<benilla_ui::script::SoundRequest> {
        self.script.take_sounds()
    }

    pub fn take_music(&mut self) -> Vec<benilla_ui::script::MusicRequest> {
        self.script.take_music()
    }

    pub fn new(data: &Path, size: (u32, u32)) -> UiResult<Self> {
        let chain = Chain::open(data)?;
        let mut script = UiScript::new()?;
        let mut host = OfflineHost::default();
        script.set_locale(chain.locale().index());
        script.set_window_size(size.0 as f32, size.1 as f32);
        let font_seam = Rc::new(Cell::new(size.1 as f32 / 768.));
        let fonts = Rc::new(RefCell::new(fonts::FontBook::new(data)?));
        script.set_text_measurer(Box::new(measure::FontMeasurer::new(
            fonts.clone(),
            font_seam.clone(),
        )));
        // Pinned reference data, not an invented API shim. Only read-only defaults
        // are needed by the stock scripts in this offline host.
        script.register_cvars(include_str!("wow_ui/cvars.tsv").lines().skip(1).filter_map(
            |line| {
                let f: Vec<_> = line.split('\t').collect();
                (f.len() > 4).then(|| (f[1], f[3]))
            },
        ));
        script.register_cvars([
            ("cameraDistanceMax", "15"),
            ("cameraYawMoveSpeed", "180"),
            ("cameraPitchMoveSpeed", "180"),
            ("realmName", "Myth"),
            ("autoSelfCast", "1"),
            ("uiScale", "1"),
            ("useUiScale", "0"),
        ]);
        script.set_unit("player", Some(player_state(None)));
        script.set_model_facts(
            COOLDOWN,
            ModelFileFacts {
                sequences: vec![
                    SequenceFacts {
                        anim_id: 0,
                        duration_ms: 1000,
                        looping: false,
                    },
                    SequenceFacts {
                        anim_id: 1,
                        duration_ms: 1000,
                        looping: false,
                    },
                ],
                bbox: ([0.; 3], [0.; 3]),
                cameras: 0,
            },
        );
        let toc = chain.read(r"Interface\FrameXML\FrameXML.toc")?;
        let toc = benilla_ui::toc::Toc::parse(&benilla_ui::source::decode(&toc));
        let mut errors = Vec::new();
        let mut frames = 0;
        let mut files = 0;
        for file in toc.files {
            let path = format!("Interface\\FrameXML\\{file}");
            let bytes = chain.read(&path)?;
            script.set_instruction_budget(50_000_000);
            if path.to_ascii_lowercase().ends_with(".lua") {
                if let Err(e) = script.hosted(&mut host, |s| {
                    s.run_chunk_named(&bytes, &format!("@{path}"))
                }) {
                    errors.push(format!("{path}: {e}"));
                }
            } else if path.to_ascii_lowercase().ends_with(".xml") {
                let doc = benilla_ui::framexml::parse(&benilla_ui::source::decode(&bytes))?;
                let report = script.hosted(&mut host, |s| {
                    benilla_ui::loader::load_in(s, &doc, &path.replace('\\', "/"), &|p| {
                        chain.read(&p.replace('/', "\\")).ok()
                    })
                });
                frames += report.frames;
                errors.extend(report.errors.into_iter().map(|e| format!("{path}: {e}")));
                errors.extend(
                    report
                        .missing_files
                        .into_iter()
                        .map(|p| format!("missing FrameXML dependency {p}")),
                );
            }
            files += 1;
        }
        script.clear_instruction_budget();
        // A game-specific addon layer, after unmodified stock FrameXML. Gameplay
        // absent from Survivors stays hidden; its verbs are never replaced/stubbed.
        script.hosted(&mut host, |s| s.run(include_str!("wow_ui/survivors.lua")))?;
        let racial = survivors_core::HUMAN_PERCEPTION;
        script.set_action(
            8,
            Some(ActionSlot {
                texture: Some(format!("Interface\\Icons\\{}", racial.icon)),
                action: racial.spell_id,
                ..Default::default()
            }),
        );
        script.hosted(&mut host, |s| {
            for event in ["VARIABLES_LOADED", "PLAYER_LOGIN", "PLAYER_ENTERING_WORLD"] {
                s.fire_event(event, vec![]);
            }
            // Stock CooldownFrame uses start<=0 as its inactive sentinel. Reserve
            // a positive UI-uptime epoch so a run's first real cast also sweeps.
            // The gameplay clock and displayed timer remain core-owned.
            s.tick(1.);
            s.fire_event("ACTIONBAR_SLOT_CHANGED", vec![ScriptValue::Int(8)]);
        });
        errors.extend(script.take_errors());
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
            script,
            host,
            chain,
            size,
            textures: vec![TexturePixels {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            texture_ids: HashMap::new(),
            missing: HashSet::new(),
            fonts,
            font_seam,
            glyphs: HashMap::new(),
            draws: Vec::new(),
            pointer_regions: Vec::new(),
            pointer: (0., 0.),
            captured: false,
            player_portrait_ready: false,
            selected_target: None,
            last_target: None,
            target_run: None,
            guardian_bar: None,
            status: status::StatusFeed::new(data)?,
            target_portrait_ready: false,
            character_rect: None,
            inventory: Default::default(),
            gear_icons,
            minimap_catalog: Default::default(),
            minimap_tiles: HashMap::new(),
            minimap_directory: "Azeroth".into(),
            minimap_interior: Default::default(),
            minimap_draws: Vec::new(),
            minimap_feet: myth::prelude::Vec3::ZERO,
            player: survivors_core::Vec2::ZERO,
            map_markers: Vec::new(),
            map_origin: [-9396., -633.],
            facing: 0.,
            loaded_files: files,
            loaded_frames: frames,
            errors,
            last_status: None,
            last_region: None,
            last_racial: None,
            player_sex: 1,
            last_spells: Vec::new(),
            active_phase: Phase::Menu,
            action_uses: 0,
            render: Default::default(),
        };
        ui.minimap_catalog = benilla_formats::load_minimap_translate(&mut ui.chain)?;
        ui.script.resolve();
        ui.rebuild();
        println!(
            "benilla_ui pin={PIN} files={} frames={} load_errors={} textures={}",
            ui.loaded_files,
            ui.loaded_frames,
            ui.errors.len(),
            ui.textures.len()
        );
        for error in &ui.errors {
            eprintln!("benilla_ui: {error}");
        }
        Ok(ui)
    }

    #[cfg(test)]
    pub fn set_map_origin(&mut self, wow_x: f32, wow_y: f32) {
        self.map_origin = [wow_x, wow_y];
    }
    pub fn set_map_region(&mut self, region: &Value) {
        self.map_origin = [
            region["center_wow"][0].as_f64().unwrap_or(0.) as f32,
            region["center_wow"][1].as_f64().unwrap_or(0.) as f32,
        ];
        self.minimap_directory = region["map_directory"].as_str().unwrap_or("").into();
        self.minimap_tiles.clear();
        self.minimap_draws.clear();
        self.minimap_interior = match minimap::Interior::parse(region) {
            Ok(interior) => interior,
            Err(error) => {
                self.errors.push(format!("minimap region: {error:#}"));
                Default::default()
            }
        };
        self.script.set_minimap_inside(false);
    }
    pub fn set_facing(&mut self, radians: f32) {
        self.facing = radians;
    }
    fn set_action_slots(&mut self, snapshot: &Snapshot) {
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
            return;
        }
        for i in 0..survivors_core::MAX_SPELL_SLOTS {
            let binding = snapshot.skills.get(i).map(|skill| spell_binding(skill.id));
            self.script.set_action(
                (i + 1) as u32,
                binding.map(|(id, icon, _)| ActionSlot {
                    texture: Some(format!("Interface\\Icons\\{icon}")),
                    action: id,
                    ..Default::default()
                }),
            );
            self.script.set_action_state((i + 1) as u32, None);
            let name = binding.map_or("", |(_, _, name)| name);
            let description = descriptions.get(i).map_or("", String::as_str);
            let command = format!(
                "MythSurvivorsSetSpellSlot({}, {}, {})",
                i + 1,
                serde_json::to_string(name).expect("spell name"),
                serde_json::to_string(description).expect("spell description")
            );
            if let Err(e) = self.script.run(&command) {
                self.errors.push(e.to_string());
            }
        }
        self.script.hosted(&mut self.host, |s| {
            s.fire_event("ACTIONBAR_SLOT_CHANGED", vec![ScriptValue::Int(0)])
        });
        self.last_spells = signature;
    }
    pub fn selected_target(&self) -> Option<u64> {
        self.selected_target
    }
    pub fn select_target(&mut self, target: Option<u64>) {
        if self.selected_target != target {
            self.target_portrait_ready = false;
        }
        self.selected_target = target;
    }
    pub fn set_target_portrait_ready(&mut self, ready: bool) {
        if self.target_portrait_ready != ready {
            self.target_portrait_ready = ready;
            self.rebuild();
        }
    }
    pub fn set_player_portrait_ready(&mut self, ready: bool) {
        if self.player_portrait_ready != ready {
            self.player_portrait_ready = ready;
            self.rebuild();
        }
    }
    pub fn update(&mut self, s: &Snapshot, dt: f32, size: (u32, u32)) {
        if self.target_run != Some(s.run_id) || s.phase == Phase::Menu {
            self.selected_target = None;
            self.target_run = Some(s.run_id);
        }
        let target = s
            .enemies
            .iter()
            .find(|e| Some(e.id) == self.selected_target && e.hp > 0.);
        self.selected_target = target.map(|e| e.id);
        let changed = self.selected_target != self.last_target;
        self.last_target = self.selected_target;
        let guardian = s
            .guardians
            .lairs
            .iter()
            .filter(|l| l.status == survivors_core::GuardianStatus::Awake)
            .filter_map(|l| s.enemies.iter().find(|e| Some(e.id) == l.entity_id))
            .min_by(|a, b| {
                let distance = |e: &survivors_core::EnemySnapshot| {
                    if Some(e.id) == self.selected_target {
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
        self.script.hosted(&mut self.host, |script| {
            script.set_unit_relations(Some(Rc::new(CombatRelations {
                target: target.map(|e| e.id + 100),
            })));
            script.set_unit(
                "target",
                target.map(|e| enemy_state(e, s.hero.level, s.region_id)),
            );
            if changed {
                script.fire_event("PLAYER_TARGET_CHANGED", vec![]);
            }
            if target.is_some() {
                for event in [
                    "UNIT_HEALTH",
                    "UNIT_MAXHEALTH",
                    "UNIT_LEVEL",
                    "UNIT_FACTION",
                ] {
                    script.fire_event(event, vec![ScriptValue::Str("target".into())]);
                }
            }
            if let Err(e) = script.run(&guardian_command) {
                self.errors.push(e.to_string());
            }
        });
        if self.active_phase == Phase::Playing && s.phase != Phase::Playing {
            self.script
                .hosted(&mut self.host, |script| script.pointer_left_window());
            self.captured = false;
        }
        if self.size != size {
            self.font_seam.set(size.1 as f32 / 768.);
            self.script.invalidate_text_measures();
        }
        self.size = size;
        self.active_phase = s.phase;
        self.player = s.hero.position;
        self.minimap_feet = myth::prelude::Vec3::new(
            s.hero.position.x,
            s.hero.ground_y + s.hero.jump.height,
            s.hero.position.z,
        );
        let minimap_inside = self
            .minimap_interior
            .update(self.minimap_feet, s.hero.ground_y);
        self.script.set_minimap_inside(minimap_inside);
        self.map_markers = s
            .guardians
            .lairs
            .iter()
            .map(|lair| {
                (
                    lair.position,
                    6,
                    match lair.status {
                        survivors_core::GuardianStatus::Awake => [1., 1., 1., 1.],
                        survivors_core::GuardianStatus::Dormant => [1., 0.85, 0.45, 1.],
                        survivors_core::GuardianStatus::Empty => [0.45, 0.45, 0.45, 0.65],
                    },
                )
            })
            .collect();
        self.facing = s.hero.locomotion.facing;
        self.set_action_slots(s);
        self.script.hosted(&mut self.host, |script| {
            script.set_window_size(size.0 as f32, size.1 as f32);
            script.set_minimap_player(Some((
                self.map_origin[0] - s.hero.position.z,
                self.map_origin[1] - s.hero.position.x,
            )));
            script.set_minimap_player_facing(self.facing);
            let mut player = player_state(Some(s));
            player.sex = self.player_sex + 2;
            script.set_unit("player", Some(player));
            script.set_player_xp(s.hero.xp as u32, s.hero.xp_to_next as u32);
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
            if self.last_racial != Some(s.race_id) {
                script.set_action(
                    8,
                    Some(ActionSlot {
                        texture: Some(format!("Interface\\Icons\\{}", racial.definition.icon)),
                        action: racial.definition.spell_id,
                        ..Default::default()
                    }),
                );
                script.fire_event("ACTIONBAR_SLOT_CHANGED", vec![ScriptValue::Int(8)]);
                self.last_racial = Some(s.race_id);
            }
            script.set_action_state(
                8,
                Some(ActionState {
                    usable: true,
                    spell: Some(racial.definition.spell_id),
                    cooldown: Some((
                        ((now - f64::from(racial.cooldown - racial.cooldown_remaining)) * 1000.)
                            as i64,
                        (racial.cooldown * 1000.) as u32,
                        racial.cast_sequence > 0 && racial.cooldown_remaining > 0.,
                    )),
                    ..Default::default()
                }),
            );
            let description = crate::ui::messages::format(
                "appearance.racial_tooltip",
                &[
                    ("cooldown", format!("{:.1}", racial.cooldown)),
                    ("duration", format!("{:.1}", racial.duration)),
                    (
                        "description",
                        crate::ui::content_text::race_description(s.race_id),
                    ),
                ],
            );
            if let Err(error) = script.run(&format!(
                "MythSurvivorsSetRacialSlot({},{}); ActionButton8:SetChecked({})",
                serde_json::to_string(survivors_i18n::text(&format!(
                    "ability.{}.name",
                    racial.definition.key
                )))
                .unwrap(),
                serde_json::to_string(&description).unwrap(),
                racial.active_remaining > 0.
            )) {
                self.errors.push(error.to_string());
            }
            for (index, skill) in s.skills.iter().enumerate() {
                let start = now - f64::from(skill.cooldown - skill.cooldown_remaining);
                script.set_action_state(
                    (index + 1) as u32,
                    Some(ActionState {
                        usable: true,
                        spell: Some(spell_binding(skill.id).0),
                        cooldown: Some((
                            (start * 1000.) as i64,
                            (skill.cooldown * 1000.) as u32,
                            skill.cooldown_remaining > 0.,
                        )),
                        ..Default::default()
                    }),
                );
            }
            let status = PlayerStatusKey {
                health: display_health(s.hero.hp),
                level: s.hero.level,
                xp: s.hero.xp as u32,
                xp_to_next: s.hero.xp_to_next as u32,
                max_health: display_health(s.hero.max_hp),
                power: s.hero.power.max(0.).round() as u32,
                max_power: s.hero.max_power.max(1.).round() as u32,
                power_type: s.hero.power_type,
            };
            if Some(status) != self.last_status {
                for event in [
                    "UNIT_HEALTH",
                    "UNIT_MAXHEALTH",
                    "UNIT_LEVEL",
                    "UNIT_MANA",
                    "UNIT_RAGE",
                    "UNIT_ENERGY",
                    "UNIT_MAXMANA",
                    "UNIT_MAXRAGE",
                    "UNIT_MAXENERGY",
                    "UNIT_DISPLAYPOWER",
                    "PLAYER_XP_UPDATE",
                ] {
                    script.fire_event(event, vec![ScriptValue::Str("player".into())]);
                }
                if let Err(e) = script.run("MythSurvivorsRefreshBars()") {
                    self.errors.push(format!("MythSurvivorsRefreshBars: {e}"));
                }
                self.last_status = Some(status);
            }
            script.fire_event("ACTIONBAR_UPDATE_COOLDOWN", vec![]);
            script.tick(if s.phase == Phase::Playing && !s.waiting_for_movement {
                dt.clamp(0., 0.25)
            } else {
                0.
            });
        });
        self.status.sync(
            &mut self.script,
            &mut self.host,
            s,
            self.selected_target,
            &mut self.errors,
        );
        self.sync_character(s);
        self.action_uses = self.host.action_uses;
        // Automatic casts remain core-owned; action buttons expose icons, tooltips,
        // highlight and cooldown without inventing a second manual-cast path.
        self.errors.extend(self.script.take_errors());
        self.rebuild();
    }
    pub fn on_event(&mut self, event: &WindowEvent, _scale: f64) -> bool {
        let enabled = matches!(self.active_phase, Phase::Menu | Phase::Playing);
        if !enabled {
            self.script
                .hosted(&mut self.host, |s| s.pointer_left_window());
            self.captured = false;
            return false;
        }
        let seam = self.size.1 as f32 / 768.;
        match event {
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && event.physical_key
                        == winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyN)
                    && self.active_phase == Phase::Playing =>
            {
                if let Err(error) = self.script.run("MythSurvivorsPanelRequest='talents'") {
                    self.errors.push(error.to_string());
                }
                true
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && event.physical_key
                        == winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyC)
                    && self.active_phase == Phase::Playing =>
            {
                self.toggle_character();
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x as f32 / seam, 768. - position.y as f32 / seam);
                self.script.hosted(&mut self.host, |s| {
                    s.mouse_move(self.pointer.0, self.pointer.1)
                });
                self.captured
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let name = match button {
                    MouseButton::Left => "LeftButton",
                    MouseButton::Right => "RightButton",
                    _ => return false,
                };
                let p = egui::pos2(self.pointer.0 * seam, (768. - self.pointer.1) * seam);
                if *state == ElementState::Pressed {
                    self.captured = self.pointer_regions.iter().any(|r| r.contains(p));
                }
                let held = self.captured;
                if held {
                    self.script.hosted(&mut self.host, |s| {
                        s.mouse_button(
                            self.pointer.0,
                            self.pointer.1,
                            name,
                            *state == ElementState::Pressed,
                        )
                    });
                }
                if *state == ElementState::Released {
                    self.captured = false;
                }
                held
            }
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                self.script
                    .hosted(&mut self.host, |s| s.pointer_left_window());
                self.captured = false;
                false
            }
            _ => false,
        }
    }
    /// Physical pixels; the caller divides by window DPI for egui logical rects.
    pub fn pointer_regions(&self) -> Vec<egui::Rect> {
        self.pointer_regions.clone()
    }
    pub fn stats(&self) -> Value {
        json!({"backend":"benilla FrameXML/Lua on Myth GPU","pin":PIN,"stock_files":self.loaded_files,
            "stock_frames":self.loaded_frames,"draw_quads":self.draws.len(),"textures":self.textures.len(),
            "glyphs":self.glyphs.len(),"font_fallback":self.fonts.borrow().stats(),"missing_textures":self.missing,"script_errors":self.errors,
            "portrait":"live native MPQ mage with source M2 camera","portrait_loaded":self.render.has_player_portrait() && self.player_portrait_ready,
            "character_model":{"backend":"same-device retained texture in FrameXML painter order",
                "registered":self.render.has_character_preview(),
                "draw_quads":self.draws.iter().filter(|d|d.texture==CHARACTER_PREVIEW_TEXTURE).count(),
                "source_size":[512,640],"reserved_stats_fraction":0.23},
            "minimap_tiles":self.minimap_tiles.values().filter(|id|id.is_some()).count(),
            "minimap":{"map_directory":self.minimap_directory,"interior":self.minimap_interior.evidence(),"composite_tiles":self.minimap_draws.len(),"world_xy":minimap::wow_position(self.map_origin,self.player),"grid":minimap::grid(minimap::wow_position(self.map_origin,self.player)),"required_tiles":minimap::tiles(minimap::wow_position(self.map_origin,self.player),self.script.minimap_radius_yd()),"missing_tiles":self.minimap_tiles.iter().filter(|(_,id)|id.is_none()).map(|(tile,_)|tile.clone()).collect::<Vec<_>>(),"radius_yards":self.script.minimap_radius_yd(),"north_up":true,"arrow_screen_direction":minimap::arrow_direction(self.facing),"source":"MPQ md5translate.trs + original minimap BLP; original outdoor zoom table"},"action_uses_observed":self.action_uses,
            "action_bar":{"racial_slot":8,"character_button":true,"talent_button":true,"spell_slots":survivors_core::MAX_SPELL_SLOTS,"known_spells":self.last_spells.len(),"spells":self.last_spells,"art":"stock Dwarf 384px strip + original gryphons","xp":"original MainMenuExpBar; core XP"},
            "unavailable_offline_host_calls":self.host.unavailable,
            "status_feed":self.status.stats(),
            "active_cooldown_models":self.script.visible_model_panes().iter().filter(|p|p.play.is_some_and(|h|h.anim_id==0)).count(),
            "selected_target":self.selected_target,"guardian_bar":self.guardian_bar,"gamma_blending":true,"gameplay_authority":"survivors_core"})
    }
    fn push_texture(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> usize {
        let id = self.textures.len();
        self.textures.push(TexturePixels {
            width,
            height,
            rgba,
        });
        id
    }
    fn texture(&mut self, path: &str) -> Option<usize> {
        let key = path.replace('/', "\\").to_lowercase();
        if let Some(id) = self.texture_ids.get(&key) {
            return Some(*id);
        }
        if self.missing.contains(&key) {
            return None;
        }
        let bytes = self
            .chain
            .read(&key)
            .or_else(|_| self.chain.read(&format!("{key}.blp")));
        match bytes
            .ok()
            .and_then(|bytes| benilla_blp::decode(&bytes).ok())
        {
            Some(mut image) => {
                let mip = image.mips.remove(0);
                let id = self.push_texture(mip.width, mip.height, mip.rgba);
                self.texture_ids.insert(key, id);
                Some(id)
            }
            None => {
                self.missing.insert(key);
                None
            }
        }
    }
    fn glyph(&mut self, path: &str, size: f32, ch: char) -> Option<Glyph> {
        let key = (path.to_lowercase(), size.round().max(2.) as u32, ch);
        if let Some(g) = self.glyphs.get(&key) {
            return Some(g.clone());
        }
        let (metrics, alpha) = self
            .fonts
            .borrow_mut()
            .font(path, ch)?
            .rasterize(ch, key.1 as f32);
        let mut rgba = Vec::with_capacity(alpha.len() * 4);
        for a in alpha {
            rgba.extend_from_slice(&[255, 255, 255, a]);
        }
        let texture = if metrics.width > 0 && metrics.height > 0 {
            self.push_texture(metrics.width as u32, metrics.height as u32, rgba)
        } else {
            0
        };
        let glyph = Glyph { texture, metrics };
        self.glyphs.insert(key, glyph.clone());
        Some(glyph)
    }
    fn rebuild(&mut self) {
        self.draws.clear();
        self.minimap_draws.clear();
        self.pointer_regions.clear();
        self.character_rect = None;
        // The original picker has its own surface; combat widgets belong to
        // the world and remain visible behind pause/upgrade dialogs only.
        if self.active_phase == Phase::Menu {
            return;
        }
        // Post-tick snapshot feeds can change anchors, text and status fills.
        // benilla's extract() reads cached rects; its contract requires this
        // drain after the final mutation, not only the drain inside tick().
        self.script.resolve();
        let quads = self.script.extract();
        for q in quads {
            self.convert(q);
        }
    }
    fn convert(&mut self, q: ExtractedQuad) {
        let Some(rect) = q.rect else { return };
        if q.alpha <= 0. || rect.width() <= 0. || rect.height() <= 0. {
            return;
        }
        let seam = self.size.1 as f32 / 768.;
        let r = [
            rect.left * seam,
            (768. - rect.top) * seam,
            rect.right * seam,
            (768. - rect.bottom) * seam,
        ];
        let clip = q
            .clip
            .map(|c| {
                [
                    c.left * seam,
                    (768. - c.top) * seam,
                    c.right * seam,
                    (768. - c.bottom) * seam,
                ]
            })
            .unwrap_or([0., 0., self.size.0 as f32, self.size.1 as f32]);
        let owner = self.script.quad_owner_name(q.target).unwrap_or_default();
        match q.content {
            QuadContent::Frame => {
                if matches!(
                    owner.as_str(),
                    "PlayerFrame"
                        | "TargetFrame"
                        | "MainMenuBar"
                        | "MinimapCluster"
                        | "CharacterFrame"
                ) || owner.starts_with("BuffButton")
                {
                    self.pointer_regions.push(egui::Rect::from_min_max(
                        egui::pos2(r[0], r[1]),
                        egui::pos2(r[2], r[3]),
                    ));
                }
            }
            QuadContent::Texture {
                path,
                color,
                gradient,
                blend,
                tex_coords,
                circular,
                portrait_unit,
                desaturated,
                ..
            } => {
                let texture = if let Some(unit) = portrait_unit {
                    if unit == "target" {
                        (self.render.has_target_portrait() && self.target_portrait_ready)
                            .then_some(TARGET_PORTRAIT_TEXTURE)
                    } else {
                        (self.render.has_player_portrait() && self.player_portrait_ready)
                            .then_some(PLAYER_PORTRAIT_TEXTURE)
                    }
                } else {
                    path.as_ref().and_then(|p| self.texture(p)).or_else(|| {
                        (path.is_none() && (color.is_some() || gradient.is_some())).then_some(0)
                    })
                };
                let Some(texture) = texture else { return };
                let mut colors = gradient.unwrap_or([color.unwrap_or([1.; 4]); 4]);
                if gradient.is_some() {
                    for c in &mut colors {
                        for (v, t) in c.iter_mut().zip(color.unwrap_or([1.; 4])) {
                            *v *= t;
                        }
                    }
                }
                for c in &mut colors {
                    c[3] *= q.alpha;
                }
                let uv = match tex_coords {
                    Some(TexCoords::Corners(c)) => c,
                    Some(TexCoords::Rect([l, rr, t, b])) => [[l, t], [rr, t], [rr, b], [l, b]],
                    None => FULL_UV,
                };
                self.quad(r, uv, colors, texture, blend, circular, desaturated, clip);
            }
            QuadContent::Text {
                text: Some(text),
                color,
                font,
                font_height,
                text_height,
                justify_h,
                justify_v,
                shadow,
                ..
            } => {
                let font = font.unwrap_or_else(|| r"Fonts\ARKai_T.TTF".into());
                let h = text_height.unwrap_or(font_height.unwrap_or(12.).min(32.)) * q.scale * seam;
                let mut c = color.unwrap_or([1.; 4]);
                c[3] *= q.alpha;
                let text = plain_text(&text);
                if let Some(shadow) = shadow {
                    let mut sr = r;
                    sr[0] += shadow.offset[0] * q.scale * seam;
                    sr[2] += shadow.offset[0] * q.scale * seam;
                    sr[1] -= shadow.offset[1] * q.scale * seam;
                    sr[3] -= shadow.offset[1] * q.scale * seam;
                    self.text(
                        &text,
                        &font,
                        h,
                        sr,
                        [0., 0., 0., c[3]],
                        justify_h,
                        justify_v,
                        clip,
                    );
                }
                self.text(&text, &font, h, r, c, justify_h, justify_v, clip);
            }
            QuadContent::Minimap { .. } => self.minimap(r, clip, q.alpha),
            QuadContent::ModelPane { .. } if owner == "CharacterModelFrame" => {
                self.character_rect = Some(egui::Rect::from_min_max(
                    egui::pos2(r[0], r[1]),
                    egui::pos2(r[2], r[3]),
                ));
                if self.render.has_character_preview() {
                    let preview = character_preview_rect(r);
                    // Insert at the model's original position in the FrameXML
                    // draw list. Its child controls and later tooltip strata
                    // consequently remain above the live model.
                    self.quad(
                        preview,
                        [
                            [crate::presentation::character_preview::PORTRAIT_U_MIN, 0.],
                            [crate::presentation::character_preview::PORTRAIT_U_MAX, 0.],
                            [crate::presentation::character_preview::PORTRAIT_U_MAX, 1.],
                            [crate::presentation::character_preview::PORTRAIT_U_MIN, 1.],
                        ],
                        [[1., 1., 1., q.alpha]; 4],
                        CHARACTER_PREVIEW_TEXTURE,
                        BlendMode::Blend,
                        false,
                        false,
                        [
                            clip[0].max(r[0]),
                            clip[1].max(r[1]),
                            clip[2].min(r[2]),
                            clip[3].min(r[3]),
                        ],
                    );
                }
            }
            QuadContent::ModelPane {
                handle,
                model: Some(model),
                ..
            } if model.eq_ignore_ascii_case(COOLDOWN) => {
                if let Some(play) = self
                    .script
                    .visible_model_panes()
                    .iter()
                    .find(|p| p.handle == handle)
                    .and_then(|p| p.play)
                {
                    if play.anim_id == 0 {
                        self.cooldown(r, play.cursor_ms as f32 / 1000., q.alpha, clip);
                    }
                }
            }
            _ => {}
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn quad(
        &mut self,
        r: [f32; 4],
        uv: [[f32; 2]; 4],
        colors: [[f32; 4]; 4],
        texture: usize,
        blend: BlendMode,
        circular: bool,
        desaturated: bool,
        clip: [f32; 4],
    ) {
        if r[0] >= clip[2] || r[2] <= clip[0] || r[1] >= clip[3] || r[3] <= clip[1] {
            return;
        }
        self.draws.push(Draw {
            corners: [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]],
            uv,
            colors,
            texture,
            blend,
            circular,
            desaturated,
            clip,
            circle_rect: None,
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        path: &str,
        h: f32,
        r: [f32; 4],
        color: [f32; 4],
        justify_h: JustifyH,
        justify_v: JustifyV,
        clip: [f32; 4],
    ) {
        if h < 2. {
            return;
        }
        let rows = measure::rows(text, (r[2] - r[0]).max(1.), |ch| {
            self.glyph(path, h, ch)
                .map_or(0., |g| g.metrics.advance_width.ceil() + 1.)
        });
        let height = rows.len() as f32 * h;
        let y = match justify_v {
            JustifyV::Top => r[1],
            JustifyV::Middle => (r[1] + r[3] - height) * 0.5,
            JustifyV::Bottom => r[3] - height,
        };
        for (line, row) in rows.into_iter().enumerate() {
            let glyphs: Vec<_> = row
                .chars()
                .filter_map(|ch| self.glyph(path, h, ch))
                .collect();
            let width: f32 = glyphs
                .iter()
                .map(|g| g.metrics.advance_width.ceil() + 1.)
                .sum();
            let mut x = match justify_h {
                JustifyH::Left => r[0],
                JustifyH::Center => (r[0] + r[2] - width) * 0.5,
                JustifyH::Right => r[2] - width,
            };
            for g in glyphs {
                let top = y + line as f32 * h + h * 0.82
                    - g.metrics.height as f32
                    - g.metrics.ymin as f32;
                let left = x + g.metrics.xmin as f32;
                self.quad(
                    [
                        left,
                        top,
                        left + g.metrics.width as f32,
                        top + g.metrics.height as f32,
                    ],
                    FULL_UV,
                    [color; 4],
                    g.texture,
                    BlendMode::Blend,
                    false,
                    false,
                    clip,
                );
                x += g.metrics.advance_width.ceil() + 1.;
            }
        }
    }
    fn minimap(&mut self, r: [f32; 4], clip: [f32; 4], alpha: f32) {
        let world = minimap::wow_position(self.map_origin, self.player);
        let map = minimap::grid(world);
        let radius = self.script.minimap_radius_yd().max(1.);
        let tile_pixels = (r[2] - r[0]) * minimap::TILE_YARDS / (radius * 2.);
        let cx = (r[0] + r[2]) * 0.5;
        let cy = (r[1] + r[3]) * 0.5;
        if self.minimap_interior.inside() {
            // Source 256² composite, 1.5-radius target and middle two-thirds blit.
            // Portal selection/room ordering happens before texture resolution.
            for tile in self.minimap_interior.tiles(self.minimap_feet, radius) {
                if !self.minimap_tiles.contains_key(&tile.key) {
                    let path = self
                        .minimap_catalog
                        .get(&tile.key)
                        .map(|hash| format!("textures\\Minimap\\{hash}"));
                    let id = path.and_then(|path| self.texture(&path));
                    self.minimap_tiles.insert(tile.key.clone(), id);
                }
                if let Some(texture) = self.minimap_tiles[&tile.key] {
                    self.minimap_draws.push(Draw {
                        corners: tile.corners,
                        uv: FULL_UV,
                        colors: [[1.; 4]; 4],
                        texture,
                        blend: BlendMode::AlphaKey,
                        circular: false,
                        desaturated: false,
                        clip: [0., 0., 256., 256.],
                        circle_rect: None,
                    });
                }
            }
            self.quad(
                r,
                [
                    [1. / 6., 1. / 6.],
                    [5. / 6., 1. / 6.],
                    [5. / 6., 5. / 6.],
                    [1. / 6., 5. / 6.],
                ],
                [[1., 1., 1., alpha]; 4],
                MINIMAP_COMPOSITE_TEXTURE,
                BlendMode::Blend,
                true,
                false,
                clip,
            );
            if let Some(draw) = self.draws.last_mut() {
                draw.circle_rect = Some(r);
            }
        } else {
            for (x, y) in minimap::tiles(world, radius) {
                let key = minimap::outdoor_key(&self.minimap_directory, x, y);
                if !self.minimap_tiles.contains_key(&key) {
                    let path = self
                        .minimap_catalog
                        .get(&key)
                        .map(|file| format!("textures\\Minimap\\{file}"));
                    let id = path.and_then(|path| self.texture(&path));
                    self.minimap_tiles.insert(key.clone(), id);
                }
                let Some(id) = self.minimap_tiles[&key] else {
                    continue;
                };
                let l = cx + (x as f32 - map[0]) * tile_pixels;
                let t = cy + (y as f32 - map[1]) * tile_pixels;
                // Crop each tile to the circle's bounding square; circle UVs are
                // evaluated against the whole minimap, independent of tile seams.
                let rr = [
                    l.max(r[0]),
                    t.max(r[1]),
                    (l + tile_pixels).min(r[2]),
                    (t + tile_pixels).min(r[3]),
                ];
                if rr[0] >= rr[2] || rr[1] >= rr[3] {
                    continue;
                }
                let uv = [
                    [(rr[0] - l) / tile_pixels, (rr[1] - t) / tile_pixels],
                    [(rr[2] - l) / tile_pixels, (rr[1] - t) / tile_pixels],
                    [(rr[2] - l) / tile_pixels, (rr[3] - t) / tile_pixels],
                    [(rr[0] - l) / tile_pixels, (rr[3] - t) / tile_pixels],
                ];
                self.quad(
                    rr,
                    uv,
                    [[1., 1., 1., alpha]; 4],
                    id,
                    BlendMode::Blend,
                    false,
                    false,
                    clip,
                );
                if let Some(draw) = self.draws.last_mut() {
                    draw.circular = true;
                    draw.circle_rect = Some(r);
                }
            }
        }
        // Guardian lairs stay at their authoritative world position through
        // combat, death and respawn. Marker art is the stock POI red flag atlas.
        if let Some(texture) = self.texture(r"Interface\Minimap\POIIcons") {
            for (position, cell, color) in self.map_markers.clone() {
                let delta = position - self.player;
                if delta.length_squared() > radius * radius {
                    continue;
                }
                let pixels = (r[2] - r[0]) / (radius * 2.);
                let (x, y) = (cx + delta.x * pixels, cy + delta.z * pixels);
                let size = (r[2] - r[0]) * 0.055;
                let (u, v) = ((cell % 8) as f32 / 8., (cell / 8) as f32 / 8.);
                self.quad(
                    [x - size, y - size, x + size, y + size],
                    [
                        [u, v],
                        [u + 0.125, v],
                        [u + 0.125, v + 0.125],
                        [u, v + 0.125],
                    ],
                    [color; 4],
                    texture,
                    BlendMode::Blend,
                    false,
                    false,
                    clip,
                );
                if let Some(draw) = self.draws.last_mut() {
                    draw.circular = true;
                    draw.circle_rect = Some(r);
                }
            }
        }
        // Match the stock circular minimap; every tile shares the same mask space.
        let size = 5.;
        // Myth positive yaw faces west, counter-clockwise on a north-up map.
        let a = -self.facing;
        let rotate = |x: f32, y: f32| {
            [
                cx + x * a.cos() - y * a.sin(),
                cy + x * a.sin() + y * a.cos(),
            ]
        };
        self.draws.push(Draw {
            corners: [
                rotate(0., -size),
                rotate(size * 0.7, size),
                rotate(0., size * 0.5),
                rotate(-size * 0.7, size),
            ],
            uv: FULL_UV,
            colors: [[1., 0.9, 0.3, alpha]; 4],
            texture: 0,
            blend: BlendMode::Blend,
            circular: false,
            desaturated: false,
            clip,
            circle_rect: None,
        });
    }
    fn cooldown(&mut self, r: [f32; 4], progress: f32, alpha: f32, clip: [f32; 4]) {
        // Stock model's sweep cursor, driven by its own Lua OnUpdateModel.
        let remain = (1. - progress).clamp(0., 1.);
        let center = [(r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5];
        let radius = (r[2] - r[0]).max(r[3] - r[1]);
        let count = (remain * 48.).ceil() as usize;
        for i in 0..count {
            let point = |v: f32| {
                let angle = v * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                [
                    center[0] + angle.cos() * radius,
                    center[1] + angle.sin() * radius,
                ]
            };
            self.draws.push(Draw {
                corners: [
                    center,
                    point(i as f32 / 48.),
                    point(((i + 1) as f32 / 48.).min(remain)),
                    center,
                ],
                uv: FULL_UV,
                colors: [[0., 0., 0., 0.65 * alpha]; 4],
                texture: 0,
                blend: BlendMode::Blend,
                circular: false,
                desaturated: false,
                clip: [
                    r[0].max(clip[0]),
                    r[1].max(clip[1]),
                    r[2].min(clip[2]),
                    r[3].min(clip[3]),
                ],
                circle_rect: None,
            });
        }
    }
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
fn enemy_state(
    e: &survivors_core::EnemySnapshot,
    level: u32,
    region: survivors_core::RegionId,
) -> UnitState {
    UnitState {
        exists: true,
        has_object: true,
        is_connected: true,
        guid: e.id + 100,
        name: Some(enemy_name(e, region)),
        health: display_health(e.hp),
        max_health: display_health(e.max_hp),
        level,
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
fn player_state(s: Option<&Snapshot>) -> UnitState {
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
        class: Some(s.map_or("法师", |s| s.class_id.name_zh()).into()),
        class_file: Some(
            s.map_or("MAGE", |s| {
                crate::presentation::class_presentation::class_file(s.class_id)
            })
            .into(),
        ),
        race: Some(
            crate::ui::content_text::race_name(
                s.map_or(survivors_core::RaceId::Human, |s| s.race_id),
            )
            .into(),
        ),
        race_file: Some(
            match s.map_or(survivors_core::RaceId::Human, |s| s.race_id) {
                survivors_core::RaceId::Human => "Human",
                survivors_core::RaceId::Orc => "Orc",
                survivors_core::RaceId::Dwarf => "Dwarf",
                survivors_core::RaceId::NightElf => "NightElf",
                survivors_core::RaceId::Undead => "Scourge",
                survivors_core::RaceId::Tauren => "Tauren",
                survivors_core::RaceId::Gnome => "Gnome",
                survivors_core::RaceId::Troll => "Troll",
            }
            .into(),
        ),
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
    if hp > 0. { hp.ceil().max(1.) as u32 } else { 0 }
}
/// Contain the 512x640 live render above the stock paper-doll stat area.
fn character_preview_rect(pane: [f32; 4]) -> [f32; 4] {
    let available_width = (pane[2] - pane[0]).max(0.);
    let available_height = (pane[3] - pane[1]).max(0.) * 0.77;
    let scale = (available_width / 512.).min(available_height / 640.);
    let width = 512. * scale;
    let height = 640. * scale;
    let left = pane[0] + (available_width - width) * 0.5;
    let top = pane[1] + (available_height - height) * 0.5;
    [left, top, left + width, top + height]
}
fn plain_text(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '|' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('c') => {
                for _ in 0..8 {
                    chars.next();
                }
            }
            Some('r') => {}
            Some('|') => out.push('|'),
            Some(c) => {
                out.push('|');
                out.push(c)
            }
            None => {}
        }
    }
    out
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
    #[ignore = "reads installed original FrameXML and local fonts"]
    fn source_hud_keeps_living_health_and_core_resource_labels_across_all_classes_and_forms() {
        use survivors_core::{
            ClassId, Command, Config, RegionId, Simulation, TalentProfile, TalentProfileSnapshot,
            talents_for_class,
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
            let actual = ui.script.eval::<String>(r#"
                local h=PlayerFrameHealthBar local _,max=h:GetMinMaxValues()
                local r,g,b=h:GetStatusBarColor()
                return string.format('health unit=%s value=%s max=%s rgb=%s,%s,%s text=%s; power type=%s prefix=%s text=%s',
                    tostring(h.unit),tostring(h:GetValue()),tostring(max),tostring(r),tostring(g),tostring(b),
                    tostring(PlayerFrameHealthBarText:GetText()),tostring(UnitPowerType('player')),
                    tostring(PlayerFrameManaBar.prefix),tostring(PlayerFrameManaBarText:GetText()))
            "#).unwrap();
            assert!(
                ui.script.eval::<bool>(&check).unwrap(),
                "{}/{:?}: {actual}",
                state.class_id.key(),
                state.hero.form_spell_id
            );
            assert!(ui.errors.is_empty(), "{:?}", ui.errors);
            // WowUi::update already ran resolve -> extract -> convert. Check
            // the source fill and the actual Myth draw list, not only Lua API
            // values (a zero-width or omitted quad would still look black).
            let quads = ui.script.extract();
            let owned = |quad: &&ExtractedQuad| {
                ui.script.quad_owner_name(quad.target).as_deref() == Some("PlayerFrameHealthBar")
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
            let seam = ui.size.1 as f32 / 768.;
            let corners = [
                [rect.left * seam, (768. - rect.top) * seam],
                [rect.right * seam, (768. - rect.top) * seam],
                [rect.right * seam, (768. - rect.bottom) * seam],
                [rect.left * seam, (768. - rect.bottom) * seam],
            ];
            assert!(
                ui.draws.iter().any(|draw| {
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
        assert!(
            ui.script
                .eval::<bool>(
                    r#"
            local r,g,b=PlayerFrameManaBar:GetStatusBarColor()
            return UnitPowerType('player')==0 and b>r
              and MinimapZoneText:GetText()=='艾尔文森林'
              and PlayerFrameManaBarText:GetText()==string.format('%s 100 / 100',MANA)
        "#
                )
                .unwrap()
        );
        let mut warrior = Simulation::with_config(
            42,
            Config::for_content(ClassId::Warrior, RegionId::Duskwood),
        )
        .snapshot();
        ui.update(&warrior, 0., (1600, 900));
        assert!(
            ui.script
                .eval::<bool>(
                    r#"
            local r,g,b=PlayerFrameManaBar:GetStatusBarColor()
            local _,class=UnitClass('player')
            return UnitPowerType('player')==1 and class=='WARRIOR' and r>b
              and GetZoneText()=='暮色森林' and MinimapZoneText:GetText()=='暮色森林'
              and PlayerFrameManaBarText:GetText()==string.format('%s 0 / 100',RAGE)
        "#
                )
                .unwrap()
        );
        // No health, XP or level change: rage alone must invalidate the bars.
        warrior.hero.power = 37.;
        ui.update(&warrior, 0., (1600, 900));
        assert!(
            ui.script
                .eval::<bool>(
                    r#"
            return UnitMana('player')==37 and PlayerFrameManaBar:GetValue()==37
              and PlayerFrameManaBarText:GetText()==string.format('%s 37 / 100',RAGE)
        "#
                )
                .unwrap()
        );
        for slot in [0, 2, 8] {
            let id =
                survivors_core::GearId::from_parts_for_class(ClassId::Warrior, slot, 0).unwrap();
            assert!(
                ui.gear_icons.contains_key(&id.raw()),
                "missing Warrior icon {slot}"
            );
        }
        ui.update(&mage, 0., (1600, 900));
        assert!(
            ui.script
                .eval::<bool>(
                    r#"
            local r,g,b=PlayerFrameManaBar:GetStatusBarColor()
            return UnitPowerType('player')==0 and b>r
              and MinimapZoneText:GetText()=='艾尔文森林'
        "#
                )
                .unwrap()
        );
        assert!(ui.errors.is_empty(), "{:?}", ui.errors);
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
        assert!(
            ui.script
                .eval::<bool>("return TargetFrame:IsShown() and UnitExists('target')")
                .unwrap()
        );
        assert_eq!(
            ui.script
                .eval::<String>("return UnitClassification('target')")
                .unwrap(),
            "elite"
        );
        assert_eq!(
            ui.script
                .eval::<String>("return TargetFrameTexture:GetTexture()")
                .unwrap(),
            r"Interface\TargetingFrame\UI-TargetingFrame-Elite"
        );
        state.enemies.first_mut().unwrap().hp = 7.5;
        ui.update(&state, 0., (1600, 900));
        assert_eq!(
            ui.script
                .eval::<u32>("return UnitHealth('target')")
                .unwrap(),
            8
        );
        state.enemies.clear();
        ui.update(&state, 0., (1600, 900));
        assert!(
            ui.script
                .eval::<bool>("return not TargetFrame:IsShown()")
                .unwrap()
        );
        assert!(ui.errors.is_empty(), "{:?}", ui.errors);
    }
}
