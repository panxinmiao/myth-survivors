//! Game facts and selection binding; projection/widget/mouse laws live in Menilla.
use super::*;
use menilla_world::ui::nameplates::{NameplateUnit, NameplateView};
use myth::{
    math::{Mat4, Vec3},
    prelude::Engine,
};

impl WowUi {
    /// Explicit headless probe; native V still executes the original MPQ binding.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn probe_nameplates(&mut self) -> UiResult<()> {
        self.backend.script.hosted(&mut self.backend.host, |s| {
            s.run("NAMEPLATES_ON=1; ShowNameplates()")
        })?;
        Ok(())
    }
    pub fn observe_nameplate_events(&mut self, events: &[survivors_core::Event]) {
        for event in events {
            if let survivors_core::Event::Hit { target, damage, .. }
            | survivors_core::Event::RacialHit { target, damage, .. }
            | survivors_core::Event::SummonHit { target, damage, .. } = event
            {
                if *damage > 0. {
                    self.nameplate_flashes.insert(*target + 100);
                }
            }
        }
    }
    pub(super) fn feed_nameplates(&mut self, snapshot: &Snapshot) {
        if self.target_run != Some(snapshot.run_id)
            || (self.active_phase == Phase::Menu && snapshot.phase != Phase::Menu)
        {
            self.backend.reset_nameplates();
            if snapshot.phase != Phase::Menu {
                if let Err(error)=self.backend.script.hosted(&mut self.backend.host,|s|s.run(
                    "if NAMEPLATES_ON then ShowNameplates() end if FRIENDNAMEPLATES_ON then ShowFriendNameplates() end")) {
                    self.backend.errors.push(format!("nameplate entry: {error}"));
                }
            }
        }
        for previous in &self.nameplate_units {
            if !snapshot
                .enemies
                .iter()
                .any(|unit| unit.id + 100 == previous.key)
            {
                self.backend.script.set_unit_by_guid(previous.key, None);
            }
        }
        self.nameplate_player_level = snapshot.hero.level;
        self.nameplate_units = snapshot
            .enemies
            .iter()
            .map(|enemy| {
                let key = enemy.id + 100;
                self.backend.script.set_unit_by_guid(
                    key,
                    Some(enemy_state(enemy, snapshot.hero.level, snapshot.region_id)),
                );
                NameplateUnit {
                    key,
                    position: Vec3::ZERO,
                    name_point: Vec3::ZERO,
                    health: enemy.hp,
                    max_health: enemy.max_hp,
                    name: enemy_name(enemy, snapshot.region_id),
                    // Core has no NPC level field. Do not turn the hero's level into an NPC fact.
                    level: None,
                    reaction: 1,
                    friendly: false,
                    is_player: false,
                    selectable: true,
                    drawn: false,
                    ghost_visual: false,
                    reads_dead: enemy.hp <= 0.,
                    suppress_created: false,
                    totem: false,
                    boss: enemy.boss,
                    raid_icon: None,
                }
            })
            .collect();
        // SummonSnapshot has no health/max-health fact, so source's absent-health
        // gate excludes it rather than manufacturing a one-point friendly plate.
    }

    pub fn source_environment_config(
        &self,
    ) -> menilla_world::runtime::source_environment_config::SourceEnvironmentConfig {
        self.backend.source_environment_config()
    }

    pub fn prepare_nameplates(
        &mut self,
        engine: &Engine,
        world: &crate::presentation::wow_world::WowWorld,
        library: &crate::presentation::wow_attachments::AttachmentLibrary,
        vp: &Mat4,
    ) {
        for unit in &mut self.nameplate_units {
            let Some((feet, head, drawn)) =
                world.nameplate_pose(engine, library, Some(unit.key - 100))
            else {
                unit.drawn = false;
                continue;
            };
            unit.position = feet;
            unit.name_point = head;
            unit.drawn = drawn;
        }
        let centre = (self.active_phase != Phase::Menu)
            .then(|| world.nameplate_pose(engine, library, None))
            .flatten()
            .map(|(feet, _, _)| (1, feet));
        self.backend.sync_nameplates(
            NameplateView {
                view_projection: *vp,
                camera_unit: centre,
                player_level: self.nameplate_player_level,
                target: self.selected_target.map(|id| id + 100),
                hovered: None,
                looking: self.nameplate_looking,
                ground_targeting: false,
            },
            &self.nameplate_units,
        );
        for guid in self.nameplate_flashes.drain() {
            self.backend.script.flash_nameplate(guid);
        }
        for click in self.backend.take_nameplate_clicks() {
            if let Some(unit) = self
                .nameplate_units
                .iter()
                .find(|unit| unit.key == click.key && unit.health > 0.)
            {
                // Auto-attacks/casts remain Core-owned. Both source click buttons
                // select; this offline game has no realm Interact request.
                self.select_target(Some(unit.key - 100));
            }
        }
    }
}
