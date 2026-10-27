//! Simulation movement rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn floor(&self, p: Vec2) -> Option<f32> {
        self.floor_below(p, f32::INFINITY)
    }

    pub(super) fn floor_below(&self, p: Vec2, ceiling: f32) -> Option<f32> {
        self.ground
            .sample_below(&self.config.ground_triangles, p, ceiling)
    }

    pub(super) fn clear_held_movement(&mut self) {
        self.movement = Vec2::ZERO;
        self.locomotion.forward = 0.0;
        self.locomotion.strafe = 0.0;
        self.locomotion.turn = 0.0;
        self.locomotion.turning = false;
        self.locomotion.velocity = Vec2::ZERO;
        self.locomotion.speed = 0.0;
    }

    // Pinned benilla player/controller.rs: facing changes before local axes are
    // rotated, diagonal directions normalize, walking precedes backward speed.
    // Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
    pub(super) fn update_locomotion(&mut self) {
        if !self.locomotion.active {
            return;
        }
        let translating = self.locomotion.forward != 0.0 || self.locomotion.strafe != 0.0;
        if self.locomotion.turn != 0.0 {
            let rate = TURN_RATE
                * if translating || self.jump.airborne {
                    TURN_RATE_MOVING
                } else {
                    1.0
                };
            self.locomotion.facing =
                wrap_yaw(self.locomotion.facing + self.locomotion.turn * rate * FIXED_DT);
        }
        let (sin, cos) = self.locomotion.facing.sin_cos();
        let forward = Vec2::new(-sin, -cos);
        let right = Vec2::new(cos, -sin);
        let ratio = if self.locomotion.walking {
            WALK_RATIO
        } else if self.locomotion.forward < 0.0 {
            RUN_BACK_RATIO
        } else {
            1.0
        };
        self.movement = (forward * self.locomotion.forward + right * self.locomotion.strafe)
            .normalized()
            * ratio;
    }

    pub(super) fn record_horizontal_velocity(&mut self, previous: Vec2) {
        self.locomotion.velocity = (self.position - previous) / FIXED_DT;
        self.locomotion.speed = self.locomotion.velocity.length();
    }

    pub(super) fn begin_arc(&mut self, launch_speed: f32) {
        self.jump = JumpSnapshot {
            height: 0.0,
            vertical_speed: launch_speed,
            horizontal_velocity: self.movement * self.hero_speed(),
            airborne: true,
            elapsed: 0.0,
            launch_y: self.feet_y,
            launch_speed,
            falling_far: false,
            sequence: self.jump.sequence.wrapping_add(1),
        };
        self.air_direction_set = self.movement.length_squared() > 1e-8;
    }

    /// Jump/momentum adapted from pinned benilla player/mover.rs and state.rs.
    /// Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
    pub(super) fn move_hero(&mut self, allow_control: bool) {
        let previous = self.position;
        if allow_control {
            self.update_locomotion();
        }
        if allow_control && self.jump_pending {
            self.jump_pending = false;
            self.begin_arc(JUMP_SPEED);
            self.events.push(Event::Jumped {
                position: self.position,
                ground_y: self.ground_y,
                sequence: self.jump.sequence,
            });
        }
        if !self.jump.airborne {
            let desired = self.boundary_return(self.collide(
                self.position,
                self.position + self.movement * (self.hero_speed() * FIXED_DT),
                HERO_RADIUS,
            ));
            // Source player step rise H=1. Full capsule/side-wall stepping is
            // outside this slice; triangles describe support surfaces only.
            let floor = self.floor_below(desired, self.feet_y + 1.0);
            // Unknown lower geometry still blocks horizontal travel. A supported
            // lower surface is different: elect a fall rather than teleport down.
            if let Some(floor) = floor {
                let snap = desired.distance(self.position) * STEP_SLOPE_RATIO + STEP_SNAP_SLACK;
                if self.feet_y - floor > snap {
                    self.begin_arc(0.0);
                    self.events.push(Event::Fell {
                        position: self.position,
                        ground_y: self.feet_y,
                        sequence: self.jump.sequence,
                    });
                } else {
                    self.position = desired;
                    self.ground_y = floor;
                    self.feet_y = floor;
                }
            }
            if !self.jump.airborne {
                self.record_horizontal_velocity(previous);
                return;
            }
        }
        // A moving jump keeps its launch momentum. Only a standstill jump may
        // latch one later direction, at the reference's min(walk, run) speed.
        if allow_control && !self.air_direction_set && self.movement.length_squared() > 1e-8 {
            self.jump.horizontal_velocity =
                self.movement.normalized() * (self.hero_speed() * WALK_RATIO);
            self.air_direction_set = true;
        }
        let (velocity, mean) = fall_step(self.jump.vertical_speed, FIXED_DT);
        let next_y = self.feet_y + mean * FIXED_DT;
        let desired = self.boundary_return(self.collide(
            self.position,
            self.position + self.jump.horizontal_velocity * FIXED_DT,
            HERO_RADIUS,
        ));
        let floor = self.floor_below(desired, self.feet_y.max(next_y) + 1e-5);
        if let Some(floor) = floor {
            // A rising body cannot move into uphill ground higher than its feet.
            // Walls remain the existing solid planar blockers in this slice.
            if velocity <= 0.0 || floor <= next_y {
                self.position = desired;
                self.ground_y = floor;
            }
        }
        self.feet_y = next_y;
        self.jump.vertical_speed = velocity;
        self.jump.elapsed += FIXED_DT;
        if self.feet_y <= self.ground_y && velocity <= 0.0 {
            self.feet_y = self.ground_y;
            self.events.push(Event::Landed {
                position: self.position,
                ground_y: self.ground_y,
                impact_speed: -velocity,
                sequence: self.jump.sequence,
                falling_far: self.jump.falling_far,
                // Source arc.rs starts its clock on the first airborne frame.
                air_time: (self.jump.elapsed - FIXED_DT).max(0.0),
            });
            self.jump.height = 0.0;
            self.jump.vertical_speed = 0.0;
            self.jump.horizontal_velocity = Vec2::ZERO;
            self.jump.airborne = false;
            self.jump.elapsed = 0.0;
            self.jump.falling_far = false;
            self.air_direction_set = false;
        } else {
            self.jump.height = (self.feet_y - self.ground_y).max(0.0);
            let far = if self.jump.launch_speed != 0.0 {
                self.feet_y <= self.jump.launch_y - FALL_FAR_DROP
            } else {
                self.jump.elapsed - FIXED_DT >= FALL_FAR_TIME
            };
            self.jump.falling_far |= far;
        }
        self.record_horizontal_velocity(previous);
    }

    pub(super) fn boundary_return(&self, position: Vec2) -> Vec2 {
        if let Some(radius) = self.config.battlefield_radius {
            if position.length() > radius + 10.0 {
                let return_radius = radius + 6.0;
                let target = position.normalized() * return_radius;
                let safe = |candidate| {
                    !self.blocked(candidate, HERO_RADIUS)
                        && self.floor_below(candidate, self.feet_y + 1.0).is_some()
                };
                if safe(target) {
                    return target;
                }
                // Myth collision adaptation: the original radial return can
                // intersect an imported tree footprint. Search near that target
                // before committing; never insert the hero inside a blocker.
                for ring in 1..=64 {
                    let offset = ring as f32 * 0.5;
                    for index in 0..32 {
                        let angle = index as f32 * std::f32::consts::TAU / 32.0;
                        let mut candidate = target + Vec2::new(angle.cos(), angle.sin()) * offset;
                        if candidate.length() > return_radius {
                            candidate = candidate.normalized() * return_radius;
                        }
                        if safe(candidate) {
                            return candidate;
                        }
                    }
                }
                // No supported insertion near the radial target: retain the
                // last valid in-bounds position and allow a different direction.
                return self.position;
            }
        }
        position
    }

    pub(super) fn blocked(&self, point: Vec2, radius: f32) -> bool {
        self.config.obstacles.iter().any(|o| {
            let nearest = Vec2::new(
                point
                    .x
                    .clamp(o.center.x - o.half_size.x, o.center.x + o.half_size.x),
                point
                    .z
                    .clamp(o.center.z - o.half_size.z, o.center.z + o.half_size.z),
            );
            (point - nearest).length_squared() < radius * radius
        })
    }

    pub(super) fn collide(&self, old: Vec2, desired: Vec2, radius: f32) -> Vec2 {
        let limit = (self.config.arena_half_size - radius).max(0.0);
        let desired = Vec2::new(
            desired.x.clamp(-limit, limit),
            desired.z.clamp(-limit, limit),
        );
        let mut result = old;
        let x = Vec2::new(desired.x, old.z);
        if !self.blocked(x, radius) {
            result.x = x.x;
        }
        let z = Vec2::new(result.x, desired.z);
        if !self.blocked(z, radius) {
            result.z = z.z;
        }
        result.x = result.x.clamp(-limit, limit);
        result.z = result.z.clamp(-limit, limit);
        result
    }
}
