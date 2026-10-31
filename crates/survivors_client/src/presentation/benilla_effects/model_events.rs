//! Actual GameObject/DynamicObject identities, sharing the source model clock.
use super::*;
use menilla_world::runtime::source_model_shakes::{ModelEntityKind, ModelShakeEvent};

fn kind(instance: &Instance) -> Option<ModelEntityKind> {
    match instance.world_object {
        Some(world_objects::Key::Scene(_)) => None, // authored map doodad, not a GO
        Some(_) => Some(ModelEntityKind::GameObject),
        None if instance.area.is_some() || instance.enemy_hazard.is_some() => {
            Some(ModelEntityKind::DynamicObject)
        }
        _ => None,
    }
}
pub(super) fn sample(instance: &mut Instance, model: &Model, exposed: bool) -> Vec<bf::AnimEvent> {
    if kind(instance).is_none() {
        return Vec::new();
    }
    let owner = instance.source();
    instance.model_events.sample(model, &owner, exposed)
}
pub(super) fn world_events(
    instance: &Instance,
    palette: &[Mat4],
    markers: &[bf::AnimEvent],
) -> Vec<ModelShakeEvent> {
    let Some(kind) = kind(instance) else {
        return Vec::new();
    };
    let unit_position = instance.transform.w_axis.truncate();
    markers
        .iter()
        .map(|event| {
            // palette deforms original M2 coordinates; missing bone retains the
            // authored model point, exactly as source EventFrame's fallback.
            let bone = palette
                .get(event.bone as usize)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            let point = (instance.transform * pose::basis() * bone)
                .transform_point3(Vec3::from_array(event.position));
            ModelShakeEvent {
                kind,
                ident: event.ident,
                data: event.data,
                point,
                unit_position,
                display: None,
                hover: false,
                stealth: false,
                ghost: false,
            }
        })
        .collect()
}
impl BenillaEffects {
    pub(crate) fn consume_model_shakes(&mut self, events: &[ModelShakeEvent], eye: Vec3) {
        self.camera_shakes.consume_model_events(
            events,
            &self.shake_data,
            eye,
            self.presentation_time,
        );
    }
}
