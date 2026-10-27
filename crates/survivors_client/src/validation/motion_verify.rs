//! Reproducible movement input and telemetry. Uses public commands, never poses rules state.
use serde_json::{json, Value};
use survivors_core::{Event, Snapshot};

pub fn snapshot(s: &Snapshot) -> Value {
    json!({"sequence":s.hero.jump.sequence,"airborne":s.hero.jump.airborne,
        "ground_y":s.hero.ground_y,"feet_y":s.hero.ground_y+s.hero.jump.height,
        "height":s.hero.jump.height,"vertical_speed":s.hero.jump.vertical_speed,
        "arc_seconds":s.hero.jump.elapsed,"falling_far":s.hero.jump.falling_far,"launch_y":s.hero.jump.launch_y,"launch_speed":s.hero.jump.launch_speed,
        "horizontal_velocity":[s.hero.jump.horizontal_velocity.x,s.hero.jump.horizontal_velocity.z],
        "locomotion":crate::validation::locomotion_verify::snapshot(s)})
}

#[derive(Default)]
pub struct MotionTrace {
    pub jumps: u64,
    pub lands: u64,
    pub max_height: f32,
    pub air_casts: u64,
    pub events: Vec<Value>,
}
impl MotionTrace {
    pub fn record(&mut self, state: &Snapshot, events: &[Event]) {
        self.max_height = self.max_height.max(state.hero.jump.height);
        for event in events {
            let kind = match event {
                Event::Jumped { .. } => {
                    self.jumps += 1;
                    Some("jump")
                }
                Event::Landed { .. } => {
                    self.lands += 1;
                    Some("land")
                }
                Event::Cast { .. } if state.hero.jump.airborne => {
                    self.air_casts += 1;
                    None
                }
                _ => None,
            };
            if let Some(kind) = kind {
                println!(
                    "motion_event={}",
                    json!({"kind":kind,"time":state.elapsed,"motion":snapshot(state)})
                );
                if self.events.len() < 256 {
                    self.events
                        .push(json!({"kind":kind,"time":state.elapsed,"motion":snapshot(state)}));
                }
            }
        }
    }
    pub fn stats(&self) -> Value {
        json!({"jumps":self.jumps,"lands":self.lands,"max_height":self.max_height,
            "casts_while_airborne":self.air_casts,"events":self.events})
    }
}
