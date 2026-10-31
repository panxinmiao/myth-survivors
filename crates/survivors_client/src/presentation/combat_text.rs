//! World-anchored damage text, adapted from pinned benilla 7a403d05 combat_text/{mod,law}.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Only resolved core damage events create numbers. Casts, projectiles and attack intentions
//! never do: a four-missile volley retains four actual hits, and visuals cannot change damage.
use benilla_formats::Chain;
use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use menilla_world::runtime::camera::CameraPose;
use myth::{
    egui::egui,
    prelude::{Mat4, Vec3},
};
use serde_json::{json, Value};
use std::path::Path;
use survivors_core::{Event, Phase, Snapshot, Vec2};

const FONT: &str = "wow_damage";
const MAX_PER_UNIT: u8 = 4;
const MAX_TEXTS: usize = 1024;
const DURATION: f32 = 1.5;
const NORMAL_SCALE: f32 = f32::from_bits(0x3c96_2fc9);
const CRIT_SCALE: f32 = f32::from_bits(0x3ce1_47ad);

struct WorldText {
    target: u64,
    position: Vec3,
    text: String,
    age: f32,
    critical: bool,
    slot: u8,
}

#[derive(Default)]
pub struct CombatText {
    run: Option<u64>,
    texts: Vec<WorldText>,
    font_source: Option<String>,
    admitted: u64,
    capped: u64,
    projected: usize,
    attachment_samples: u64,
}

impl CombatText {
    /// Call once after ui::configure, before the first egui pass. The original Fonts.xml
    /// selects FRIZQT__.TTF in this client. A named family preserves the HUD's CJK fallback.
    pub fn install_font(&mut self, context: &egui::Context, data: &Path) -> Result<String, String> {
        let chain = Chain::open(data).map_err(|e| e.to_string())?;
        let xml = chain
            .read(r"Interface\FrameXML\Fonts.xml")
            .map_err(|e| e.to_string())?;
        let xml = String::from_utf8_lossy(&xml);
        let path = xml
            .split("DAMAGE_TEXT_FONT")
            .nth(1)
            .and_then(|s| s.split('"').nth(1))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Original Fonts.xml has no DAMAGE_TEXT_FONT assignment".to_owned())?
            .replace("\\\\", "\\");
        let bytes = chain.read(&path).map_err(|e| e.to_string())?;
        // Validate before asking egui to install; malformed user data must not panic next frame.
        fontdue::Font::from_bytes(bytes.as_slice(), fontdue::FontSettings::default())
            .map_err(|e| e.to_string())?;
        context.add_font(FontInsert::new(
            FONT,
            egui::FontData::from_owned(bytes),
            vec![InsertFontFamily {
                family: egui::FontFamily::Name(FONT.into()),
                priority: FontPriority::Highest,
            }],
        ));
        self.font_source = Some(path.clone());
        Ok(path)
    }

    /// Call exactly once per newly consumed event batch, including all fixed ticks in a frame.
    /// Attachment 18 is WoW PlayerName. Its live pose is snapshotted at the hit; a target that
    /// subsequently moves or dies leaves its number at that world point, as in benilla.
    pub fn sync(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        dt: f32,
        attachments: &dyn Fn(Option<u64>, u16) -> Option<Mat4>,
        ground: &dyn Fn(Vec2) -> f32,
    ) {
        if self.run != Some(snapshot.run_id) {
            self.run = Some(snapshot.run_id);
            self.texts.clear();
            self.admitted = 0;
            self.capped = 0;
            self.attachment_samples = 0;
        }
        let dt = if snapshot.phase == Phase::Playing && dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        for text in &mut self.texts {
            text.age += dt;
        }
        self.texts.retain(|text| text.age < DURATION);
        for event in events {
            let (target, position, damage, critical) = match *event {
                Event::Hit {
                    target,
                    position,
                    damage,
                    critical,
                    ..
                }
                | Event::RacialHit {
                    target,
                    position,
                    damage,
                    critical,
                    ..
                }
                | Event::SummonHit {
                    target,
                    position,
                    damage,
                    critical,
                    ..
                }
                | Event::PeriodicHit {
                    target,
                    position,
                    damage,
                    critical,
                    ..
                } => (target, position, damage, critical),
                Event::AmuletHit {
                    target,
                    position,
                    damage,
                    ..
                }
                | Event::EnemyHazardHit {
                    target,
                    position,
                    damage,
                    ..
                }
                | Event::RevivalHit {
                    target,
                    position,
                    damage,
                } => (target, position, damage, false),
                // Talent pet/proc damage already emits Hit. RevivalPulse and EnemyAttack are
                // intentions, and HeroHurt is self damage (suppressed by source Gate A).
                _ => continue,
            };
            if !damage.is_finite() || damage <= 0.0 {
                continue;
            }
            let Some(slot) = (0..MAX_PER_UNIT).find(|slot| {
                !self
                    .texts
                    .iter()
                    .any(|t| t.target == target && t.slot == *slot)
            }) else {
                self.capped += 1;
                continue;
            };
            if self.texts.len() >= MAX_TEXTS {
                self.capped += 1;
                continue;
            }
            let overhead = if let Some(matrix) = attachments(Some(target), 18) {
                self.attachment_samples += 1;
                matrix.w_axis.truncate()
            } else {
                // Core has collision radius rather than model bbox. This is an explicit adapter
                // fallback for a dead/streamed-out unit; it never follows a different live unit.
                let height = snapshot
                    .enemies
                    .iter()
                    .find(|e| e.id == target)
                    .map_or(1.5, |e| (e.radius * 2.5).max(1.0));
                Vec3::new(position.x, ground(position) + height, position.z)
            };
            self.texts.push(WorldText {
                target,
                position: overhead - Vec3::Y / 3.0,
                text: format!("{:.0}", damage),
                age: 0.0,
                critical,
                slot,
            });
            self.admitted += 1;
        }
    }

    /// Draw with the same current free-camera pose used by Myth, in logical egui coordinates.
    /// The noninteractive background layer sits underneath choice cards and character panels.
    pub fn draw(
        &mut self,
        context: &egui::Context,
        camera: &CameraPose,
        viewport: egui::Rect,
        hud: &[egui::Rect],
    ) {
        self.projected = 0;
        if !viewport.is_positive() {
            return;
        }
        let painter = context
            .layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("wow_combat_text"),
            ))
            .with_clip_rect(viewport);
        let size = viewport.size();
        let diagonal = size.length();
        let shadow = egui::vec2((0.002 * size.x).round(), (0.002 * size.y).round());
        let family = self
            .font_source
            .as_ref()
            .map_or(egui::FontFamily::Proportional, |_| {
                egui::FontFamily::Name(FONT.into())
            });
        let mut order = (0..self.texts.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| (self.texts[i].target, std::cmp::Reverse(self.texts[i].slot)));
        let mut claimed: Vec<egui::Rect> = Vec::new();
        let mut rejected = vec![false; self.texts.len()];
        for i in order {
            let text = &self.texts[i];
            let life = text.age / DURATION;
            let rise = if text.critical { 0.0 } else { 2.0 * life };
            let Some(screen) = project(camera, viewport, text.position + Vec3::Y * rise) else {
                rejected[i] = true;
                continue;
            };
            let px = (text_scale(text.critical, life) * diagonal)
                .round()
                .max(1.0);
            let (alpha, shadow_alpha) = fade(text.critical, text.age);
            let font = egui::FontId::new(px, family.clone());
            let color = egui::Color32::from_rgba_unmultiplied(255, 222, 0, alpha);
            let galley = painter.layout_no_wrap(text.text.clone(), font, color);
            let mut rect = egui::Rect::from_min_size(
                screen - egui::vec2(galley.size().x * 0.5, galley.size().y),
                galley.size(),
            );
            // Deterministic, small vertical seat solver. The source SmartScreenRect is shared
            // with nameplates; our world-text lane has no nameplate bucket yet.
            for _ in 0..8 {
                if let Some(other) = claimed.iter().find(|other| other.intersects(rect)) {
                    rect = rect.translate(egui::vec2(0.0, other.top() - rect.bottom() - 2.0));
                } else {
                    break;
                }
            }
            rect = rect.translate(egui::vec2(
                (viewport.left() - rect.left()).max(0.0)
                    - (rect.right() - viewport.right()).max(0.0),
                (viewport.top() - rect.top()).max(0.0)
                    - (rect.bottom() - viewport.bottom()).max(0.0),
            ));
            // Stock FrameXML is composited by a separate earlier GPU pass.
            // Keep world text out of its interactive panes instead of painting over portraits.
            if hud.iter().any(|pane| pane.intersects(rect)) {
                continue;
            }
            claimed.push(rect);
            painter.galley_with_override_text_color(
                rect.min + shadow,
                galley.clone(),
                egui::Color32::from_black_alpha(shadow_alpha),
            );
            painter.galley(rect.min, galley, color);
            self.projected += 1;
        }
        let mut i = 0;
        self.texts.retain(|_| {
            let keep = !rejected[i];
            i += 1;
            keep
        });
    }

    pub fn stats(&self) -> Value {
        json!({"source":"benilla 7a403d05 WORLDTEXTSTRING", "font":self.font_source,
            "active":self.texts.len(),"projected":self.projected,"admitted":self.admitted,
            "capped":self.capped,"overhead_attachment_samples":self.attachment_samples,
            "events":["Hit","AmuletHit","RevivalHit"],"max_per_unit":MAX_PER_UNIT,
            "lifetime_seconds":DURATION,"spell_color":"FFFFDE00",
            "damage_rounding":"nearest integer for display only", "world_anchor":"snapshot at hit; attachment 18 else ground plus radius fallback"})
    }
}

fn project(camera: &CameraPose, viewport: egui::Rect, point: Vec3) -> Option<egui::Pos2> {
    let forward = (camera.target - camera.eye).normalize_or_zero();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(forward);
    let relative = point - camera.eye;
    let depth = relative.dot(forward);
    let tangent = (camera.fov_y_degrees.to_radians() * 0.5).tan();
    if depth <= 0.01 || !depth.is_finite() || tangent <= 0.0 || !tangent.is_finite() {
        return None;
    }
    let x = relative.dot(right) / (depth * tangent * viewport.aspect_ratio());
    let y = relative.dot(up) / (depth * tangent);
    if !x.is_finite() || !y.is_finite() || x.abs() > 1.0 || y.abs() > 1.0 {
        return None;
    }
    Some(egui::pos2(
        viewport.left() + (x + 1.0) * 0.5 * viewport.width(),
        viewport.top() + (1.0 - y) * 0.5 * viewport.height(),
    ))
}

fn text_scale(critical: bool, life: f32) -> f32 {
    if !critical {
        return NORMAL_SCALE;
    }
    let multiplier = if life <= 0.1 {
        0.1 + 1.9 * life / 0.1
    } else if life <= 0.2 {
        2.0 - (life - 0.1) / 0.1
    } else {
        1.0
    };
    (CRIT_SCALE * multiplier).max(0.001)
}

fn fade(critical: bool, age: f32) -> (u8, u8) {
    let fade_out = if critical { 1.0 } else { 0.760 };
    let (text, shadow) = if age < 0.150 {
        (
            (255.0 * age / DURATION) as u8,
            (127.0 * age / DURATION) as u8,
        )
    } else if age >= fade_out {
        let u = ((age - fade_out) / (DURATION - fade_out)).clamp(0.0, 1.0);
        ((255.0 - 255.0 * u) as u8, (255.0 - 127.0 * u) as u8)
    } else {
        (255, 127)
    };
    (text, shadow.min(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::{Simulation, SkillId};

    #[test]
    fn damage_events_preserve_values_and_world_anchors_without_cast_double_count() {
        let sim = Simulation::new(42);
        let mut snapshot = sim.snapshot();
        snapshot.phase = Phase::Playing;
        let hash = sim.state_hash();
        let position = Vec2::new(2.0, -3.0);
        let mut text = CombatText::default();
        let hit = Event::Hit {
            target: 9,
            position,
            damage: 53.0,
            critical: true,
            skill: SkillId::ArcaneMissiles,
        };
        let events = vec![
            hit.clone(),
            Event::HeroHurt {
                damage: 5.0,
                hp: 200.0,
            },
            Event::RevivalPulse {
                position,
                radius: 8.0,
                damage: 999.0,
            },
        ];
        text.sync(
            &snapshot,
            &events,
            0.016,
            &|_, _| Some(Mat4::from_translation(Vec3::new(2.0, 4.0, -3.0))),
            &|_| 0.0,
        );
        assert_eq!(text.texts.len(), 1);
        assert_eq!(text.texts[0].text, "53");
        assert!(text.texts[0].critical);
        let anchor = text.texts[0].position;
        text.sync(
            &snapshot,
            &[],
            0.016,
            &|_, _| Some(Mat4::from_translation(Vec3::splat(100.0))),
            &|_| 0.0,
        );
        assert_eq!(text.texts[0].position, anchor);
        text.sync(&snapshot, &vec![hit; 4], 0.016, &|_, _| None, &|_| 0.0);
        assert_eq!(text.texts.len(), 4);
        assert_eq!(text.capped, 1);
        assert_eq!(sim.state_hash(), hash);
        snapshot.run_id += 1;
        text.sync(&snapshot, &[], 0.016, &|_, _| None, &|_| 0.0);
        assert!(text.texts.is_empty());
    }

    #[test]
    fn source_category_timing_and_free_camera_projection() {
        assert_eq!((NORMAL_SCALE * 1280.0).round(), 23.0);
        assert_eq!((text_scale(true, 0.1) * 1280.0).round(), 70.0);
        assert_eq!((text_scale(true, 0.2) * 1280.0).round(), 35.0);
        assert_eq!(fade(false, 0.5), (255, 127));
        assert_eq!(fade(false, 1.5), (0, 0));
        let viewport = egui::Rect::from_min_size(egui::pos2(5.0, 8.0), egui::vec2(1024.0, 768.0));
        let camera = CameraPose {
            eye: Vec3::new(10.0, 3.0, 0.0),
            target: Vec3::new(0.0, 3.0, 0.0),
            rotation: myth::prelude::Quat::IDENTITY,
            pivot: Vec3::new(0.0, 3.0, 0.0),
            fov_y_degrees: 55.0,
            clipped: false,
        };
        assert_eq!(
            project(&camera, viewport, camera.target),
            Some(viewport.center())
        );
        assert!(project(&camera, viewport, Vec3::new(11.0, 3.0, 0.0)).is_none());
        assert!(
            project(&camera, viewport, Vec3::new(0.0, 4.0, 0.0))
                .unwrap()
                .y
                < viewport.center().y
        );
    }

    #[test]
    fn environment_hit_uses_resolved_damage_once_without_a_warning_number() {
        let mut snapshot = Simulation::new(9).snapshot();
        snapshot.phase = Phase::Playing;
        let mut text = CombatText::default();
        text.sync(
            &snapshot,
            &[
                Event::EnemyHazardTriggered {
                    id: 10,
                    owner: 8,
                    spell_id: 20475,
                    position: Vec2::ZERO,
                    direction: Vec2::new(1., 0.),
                    shape: survivors_core::HazardShape::Circle { radius: 3. },
                    active_remaining: 0.,
                },
                Event::EnemyHazardHit {
                    owner: 8,
                    target: 12,
                    spell_id: 20475,
                    position: Vec2::new(3., 4.),
                    damage: 37.,
                },
            ],
            0.,
            &|_, _| None,
            &|_| 2.,
        );
        assert_eq!(text.texts.len(), 1);
        assert_eq!(text.texts[0].text, "37");
        assert_eq!(text.texts[0].target, 12);
        assert!(!text.texts[0].critical);
    }
}
