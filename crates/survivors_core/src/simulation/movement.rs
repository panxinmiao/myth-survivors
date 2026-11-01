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
        self.swim_control = Default::default();
        self.movement = Vec2::ZERO;
        self.locomotion.forward = 0.0;
        self.locomotion.strafe = 0.0;
        self.locomotion.turn = 0.0;
        self.locomotion.turning = false;
        self.locomotion.velocity = Vec2::ZERO;
        self.locomotion.speed = 0.0;
    }

    pub(super) fn update_locomotion(&mut self) {
        if !self.locomotion.active {
            return;
        }
        let step = menilla_movement::locomotion_step(
            menilla_movement::LocomotionInput {
                facing: self.locomotion.facing,
                forward: self.locomotion.forward,
                strafe: self.locomotion.strafe,
                turn: self.locomotion.turn,
                walking: self.locomotion.walking,
                airborne: self.jump.airborne,
            },
            FIXED_DT,
        );
        self.locomotion.facing = step.facing;
        self.movement = Vec2::new(step.movement[0], step.movement[1]);
    }

    pub(super) fn record_horizontal_velocity(&mut self, previous: Vec2) {
        self.locomotion.velocity = (self.position - previous) / FIXED_DT;
        self.locomotion.speed = self.locomotion.velocity.length();
    }

    /// Core owns the fixed step and commits the shared source mover's result.
    /// Game arena return, encounter time, combat and RNG remain outside the mover.
    pub(super) fn move_hero(&mut self, allow_control: bool) {
        let previous = self.position;
        let launch_y = self.feet_y;
        let previous_vertical = self.jump.vertical_speed;
        let previous_far = self.jump.falling_far;
        if allow_control {
            self.update_locomotion();
        }
        self.mover_ticks = self.mover_ticks.wrapping_add(1);
        let now = (self.mover_ticks as f64 / 60.) as f32;
        // Game-owned teleports/knockbacks and terminal outcomes commit before
        // the next source step; no presentation state can move this body.
        self.mover.pos = menilla_movement::Vec3::new(self.position.x, self.feet_y, self.position.z);
        self.mover.vel_y = self.jump.vertical_speed;
        if self.jump.airborne {
            self.mover.horiz_vel = menilla_movement::Vec3::new(
                self.jump.horizontal_velocity.x,
                0.,
                self.jump.horizontal_velocity.z,
            );
        }
        self.mover.arc_dirs_set = self.air_direction_set;
        let want_jump = allow_control && self.jump_pending;
        self.jump_pending = false;
        let direction = menilla_movement::Vec3::new(self.movement.x, 0., self.movement.z);
        let moving = direction.length_squared() > 1e-8;
        let run_speed = self.hero_speed();
        let speed = run_speed * self.movement.length();
        let swim_multiplier = self.bonuses().movement_multiplier();
        // Source controller order: room-scoped liquid -> swim latch/breach ->
        // pitch emitter/integration -> per-motion mouse handoff -> selected mover.
        let height = menilla_movement::mover::CAPSULE_HEIGHT;
        let liquids = &self.config.body_geometry.liquids;
        let surface = liquids.surface_at(
            self.mover.pos.to_array(),
            &mut self.liquid_subject,
            self.hero_room_reach.unwrap_or(0.),
        );
        self.swim_state.liquid_surface = surface;
        let swimming = menilla_movement::swim::update_swimming(
            &mut self.mover,
            &mut self.swim_state,
            surface,
            height,
            now,
        );
        let breach = swimming && want_jump && !self.mover.modes.hover;
        if breach {
            self.mover.swimming = false;
        }
        let swimming = swimming && !breach;
        let amounts = if allow_control && swimming && self.locomotion.active {
            (self.locomotion.forward, self.locomotion.strafe)
        } else if allow_control && swimming {
            let (sin, cos) = self.locomotion.facing.sin_cos();
            (
                -sin * self.movement.x - cos * self.movement.z,
                cos * self.movement.x - sin * self.movement.z,
            )
        } else {
            (0., 0.)
        };
        menilla_movement::swim::pitch_emitter(
            &mut self.swim_state,
            self.swim_control,
            allow_control,
            swimming,
        );
        let pitch_moving = if swimming {
            amounts.0 != 0. || amounts.1 != 0.
        } else {
            moving || self.mover.airborne_since.is_some()
        };
        menilla_movement::swim::integrate_pitch_keys(
            &mut self.mover,
            &self.swim_state,
            TURN_RATE,
            pitch_moving,
            FIXED_DT,
        );
        if let Some(pitch) = self
            .swim_control
            .mouse_pitch
            .take()
            .filter(|_| allow_control)
        {
            menilla_movement::swim::hand_off_pitch(&mut self.mover, &mut self.swim_state, pitch);
        }
        let outcome = if breach {
            menilla_movement::swim::breach_step(
                &mut self.mover,
                FIXED_DT,
                &self.body_world,
                &self.capsule,
            )
        } else if swimming {
            let (sin, cos) = self.locomotion.facing.sin_cos();
            menilla_movement::swim::drive_step(
                &mut self.mover,
                &mut self.swim_state,
                FIXED_DT,
                &self.body_world,
                &self.capsule,
                surface,
                height,
                (
                    menilla_movement::Vec3::new(-sin, 0., -cos),
                    menilla_movement::Vec3::new(cos, 0., -sin),
                ),
                amounts,
                menilla_movement::swim::SwimSpeeds {
                    forward: menilla_movement::swim::SWIM_SPEED * swim_multiplier,
                    backward: menilla_movement::swim::SWIM_BACK_SPEED * swim_multiplier,
                },
                |feet| liquids.surface_in_claim(feet.to_array(), &self.liquid_subject),
            )
        } else {
            self.swim_state.pitch = 0.;
            self.swim_state.stroke_speed = 0.;
            let water_floor = menilla_movement::mover::water_floor(
                self.mover.modes.water_walking,
                self.mover.swimming,
                self.mover.mover_pitch,
                surface,
            );
            menilla_movement::mover::step(
                &mut self.mover,
                FIXED_DT,
                &self.body_world,
                &self.capsule,
                moving,
                direction,
                speed,
                want_jump,
                false,
                None,
                water_floor,
                run_speed * WALK_RATIO,
            )
        };
        if outcome.gated {
            self.mover.skip_arc_time(FIXED_DT);
        }
        let edges = self.mover.advance_airborne_arc(
            self.mover.airborne_prev,
            outcome.jumped,
            now,
            launch_y,
        );
        self.position = Vec2::new(self.mover.pos.x, self.mover.pos.z);
        self.feet_y = self.mover.pos.y;
        // The rectangular/circular arena limits are intentional Survivors rules.
        let limit = (self.config.arena_half_size - HERO_RADIUS).max(0.);
        let bounded = self.boundary_return(Vec2::new(
            self.position.x.clamp(-limit, limit),
            self.position.z.clamp(-limit, limit),
        ));
        if bounded != self.position {
            self.position = bounded;
            if !self.mover.airborne_prev {
                if let Some(floor) = self.floor(self.position) {
                    self.feet_y = floor;
                }
            }
            self.mover.pos =
                menilla_movement::Vec3::new(self.position.x, self.feet_y, self.position.z);
            self.mover.rest = None;
        }
        self.ground_y = if self.mover.airborne_prev {
            self.floor_below(self.position, launch_y.max(self.feet_y) + 1e-5)
                .unwrap_or(self.feet_y)
        } else {
            self.feet_y
        };
        if edges.new_arc {
            self.jump.sequence = self.jump.sequence.wrapping_add(1);
            self.jump.launch_y = self.mover.fall_start_y;
            self.jump.launch_speed = self.mover.jump_zspeed;
            let position = previous;
            let ground_y = launch_y;
            let sequence = self.jump.sequence;
            self.events.push(if outcome.jumped {
                Event::Jumped {
                    position,
                    ground_y,
                    sequence,
                }
            } else {
                Event::Fell {
                    position,
                    ground_y,
                    sequence,
                }
            });
        }
        if edges.landed {
            self.events.push(Event::Landed {
                position: self.position,
                ground_y: self.ground_y,
                impact_speed: (-previous_vertical).max(0.),
                sequence: self.jump.sequence,
                falling_far: previous_far,
                air_time: (self.jump.elapsed - FIXED_DT).max(0.),
            });
        }
        self.jump.airborne = self.mover.airborne_prev;
        self.jump.height = (self.feet_y - self.ground_y).max(0.);
        self.jump.vertical_speed = self.mover.vel_y;
        self.jump.horizontal_velocity = if self.jump.airborne {
            Vec2::new(self.mover.horiz_vel.x, self.mover.horiz_vel.z)
        } else {
            Vec2::ZERO
        };
        if !outcome.gated {
            self.jump.elapsed = self
                .mover
                .airborne_since
                .map_or(0., |t0| (now - t0).max(0.) + FIXED_DT);
        }
        self.jump.falling_far = self.jump.airborne && self.mover.fall_far;
        self.air_direction_set = self.mover.arc_dirs_set;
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
