//! Melee markers for a native creature-form mixer, using its authored clock.
use super::CastAnimationEvent;
use myth::animation::{
    sample_animation_events, AnimationEvent, EventContext, EventInterval, LoopMode,
};
use myth::prelude::Vec3;

pub struct NativeAttackEvents {
    events: Vec<(benilla_formats::AnimEvent, [f32; 3])>,
    timeline: Vec<AnimationEvent>,
    duration: f32,
    instance: u64,
    attack: Option<u64>,
    cursor: Option<f32>,
}
impl NativeAttackEvents {
    pub fn new(model: &myth_wow_assets::DecodedModel) -> Self {
        let clip = model.clips.iter().find(|clip| clip.name == "attack");
        let events = clip
            .into_iter()
            .flat_map(|clip| &clip.events)
            .filter_map(|event| {
                let bone = model.bones.get(event.bone as usize)?;
                let [x, y, z] = event.position;
                let pivot = bone.inverse_bind.inverse().transform_point3(Vec3::ZERO);
                Some((*event, (Vec3::new(-y, z, -x) - pivot).to_array()))
            })
            .collect::<Vec<_>>();
        let timeline = events
            .iter()
            .map(|(event, _)| {
                AnimationEvent::new(event.time, String::from_utf8_lossy(&event.ident))
            })
            .collect();
        Self {
            events,
            timeline,
            duration: clip.map_or(0., |clip| *clip.times.last().unwrap_or(&0.)),
            instance: 0,
            attack: None,
            cursor: None,
        }
    }
    pub fn bind(&mut self, attack: u64) {
        self.instance += 1;
        self.attack = Some(attack);
        self.cursor = None;
    }
    pub fn sample(&mut self, time: f32, audible: bool) -> Vec<CastAnimationEvent> {
        let Some(attack_id) = self.attack else {
            return Vec::new();
        };
        let previous = self.cursor.replace(time);
        if !audible || !time.is_finite() || previous.is_some_and(|p| time < p) {
            return Vec::new();
        }
        let mut fired = Vec::new();
        sample_animation_events(
            &self.timeline,
            "attack",
            EventInterval {
                previous: previous.unwrap_or(0.) as f64,
                current: time as f64,
                duration: self.duration,
                loop_mode: LoopMode::Once,
                include_start: previous.is_none(),
            },
            EventContext {
                action: None,
                layer: 0,
                instance: self.instance,
            },
            &mut fired,
        );
        fired
            .into_iter()
            .map(|event| {
                let (source, offset) = &self.events[event.event_index];
                CastAnimationEvent {
                    attack_id,
                    instance: self.instance,
                    ident: source.ident,
                    bone: source.bone,
                    offset: *offset,
                    #[cfg(test)]
                    time: source.time,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_form_clock_emits_contacts_once_and_never_replays_muted_intervals() {
        let source = benilla_formats::AnimEvent {
            ident: *b"$AH0",
            time: 0.3,
            data: 0,
            bone: 0,
            position: [0., 0., 0.],
        };
        let mut events = NativeAttackEvents {
            events: vec![(source, [0., 1., 0.])],
            timeline: vec![AnimationEvent::new(0.3, "$AH0")],
            duration: 1.,
            instance: 0,
            attack: None,
            cursor: None,
        };
        events.bind(7);
        assert!(events.sample(0.1, true).is_empty());
        let contact = events.sample(0.4, true);
        assert_eq!(contact.len(), 1);
        assert_eq!(contact[0].attack_id, 7);
        assert_eq!(contact[0].offset, [0., 1., 0.]);
        assert!(events.sample(0.4, true).is_empty());
        events.bind(9);
        assert!(events.sample(0.4, false).is_empty());
        assert!(events.sample(0.5, true).is_empty());
        events.bind(11);
        assert_eq!(events.sample(0.4, true)[0].attack_id, 11);
    }
}
