//! Visual-only adaptation of benilla's GO → live release-marker queue.
//! Damage remains on the core's original distance/40 clock.
use super::*;

pub(in super::super) struct Pending {
    pub id: u64,
    pub target: u64,
    pub target_tag: Option<u16>,
    pub origin: Vec3,
    pub endpoint: Vec3,
    pub total: f32,
    pub go_time: f32,
    pub bindings: Vec<Binding>,
}

pub(in super::super) type ReleaseQueue = menilla_world::effects::release::ReleaseQueue<Pending>;

/// Preserve the GO deadline where possible; the source bounds visual catch-up
/// to 100 yards/s when its animation has already exhausted that deadline.
fn flight_duration(distance: f32, total: f32, queued: f32) -> f32 {
    menilla_world::effects::release::catchup_duration(distance, total - queued).max(0.001)
}

pub(in super::super) fn enqueue(
    fx: &mut BenillaEffects,
    snapshot: &Snapshot,
    projectile: &survivors_core::ProjectileSnapshot,
    ground: &dyn Fn(Vec2) -> f32,
    attachments: &dyn Fn(Option<u64>, Endpoint) -> Option<Mat4>,
) {
    let target_tag = fx.spells[index(SkillId::AutoShot)]
        .definition
        .as_deref()
        .and_then(|definition| definition.missile_attach);
    let endpoint = attachments(Some(projectile.target), Endpoint::MissileTarget(target_tag))
        .map(|m| m.w_axis.truncate())
        .unwrap_or_else(|| at(projectile.target_position, ground));
    let origin = spatial_endpoint(
        attachments,
        None,
        Endpoint::MissileLaunch,
        at(projectile.origin, ground),
    );
    let pending = Pending {
        id: projectile.id,
        target: projectile.target,
        target_tag,
        origin,
        endpoint,
        total: projectile.total,
        go_time: snapshot.elapsed - (projectile.total - projectile.remaining).max(0.),
        bindings: fx.spells[index(SkillId::AutoShot)].bindings.clone(),
    };
    let (origin, go_time) = (pending.origin, pending.go_time);
    fx.ranged_release.push(pending, origin, go_time);
}

pub(in super::super) fn launch(
    fx: &mut BenillaEffects,
    snapshot: &Snapshot,
    _ground: &dyn Fn(Vec2) -> f32,
    attachments: &dyn Fn(Option<u64>, Endpoint) -> Option<Mat4>,
) {
    for (pending, origin) in fx
        .ranged_release
        .release(snapshot.elapsed, snapshot.phase == Phase::Playing)
    {
        // Keep the confirmed GO target, even if it has died while waiting. Never
        // replace it with the nearest enemy (including coincident enemies).
        let endpoint = attachments(
            Some(pending.target),
            Endpoint::MissileTarget(pending.target_tag),
        )
        .map(|m| m.w_axis.truncate())
        .unwrap_or(pending.endpoint);
        let duration = flight_duration(
            origin.distance(endpoint),
            pending.total,
            (snapshot.elapsed - pending.go_time).max(0.),
        );
        let position = Vec2::new(origin.x, origin.z);
        let target_position = Vec2::new(endpoint.x, endpoint.z);
        let source = Flight {
            launch: origin,
            origin: [position.x, position.z],
            initial_remaining: duration,
            target_actor: Some(pending.target),
            target_tag: pending.target_tag,
            last_target: endpoint,
        };
        let transform = source.place(
            [position.x, position.z],
            [target_position.x, target_position.z],
            duration,
            endpoint,
        );
        let sound = fx.spells[index(SkillId::AutoShot)]
            .definition
            .as_deref()
            .and_then(|definition| definition.sounds.missile);
        fx.flights.start_visual(
            pending.id,
            source,
            [target_position.x, target_position.z],
            duration,
            true,
            sound,
            None,
            None,
        );
        for binding in pending
            .bindings
            .into_iter()
            .filter(|binding| binding.stage == Stage::Missile)
        {
            fx.spawn(
                binding.model,
                Stage::Missile,
                transform,
                duration,
                None,
                Some(pending.id),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menilla_world::runtime::actor_pose::MissileReleaseFrame;
    use myth::prelude::{Node, Scene};

    fn queue() -> ReleaseQueue {
        let mut scene = Scene::new();
        let owner = scene.add_node(Node::new());
        let mut queue = ReleaseQueue::default();
        queue.frame = MissileReleaseFrame {
            owner: Some(owner),
            instance: 1,
            has_animation: true,
            live: true,
            fallback: Some(Vec3::Y),
            ..Default::default()
        };
        queue.prepare(Some(2786), true);
        queue
    }
    fn pending(id: u64, go_time: f32) -> Pending {
        Pending {
            id,
            target: id + 10,
            target_tag: None,
            origin: Vec3::ZERO,
            endpoint: Vec3::new(10., 2., 0.),
            total: 0.5,
            go_time,
            bindings: Vec::new(),
        }
    }
    #[test]
    fn marker_releases_full_original_volley_once_and_never_consumes_audio() {
        let mut queue = queue();
        queue.push(pending(1, 0.), Vec3::ZERO, 0.);
        queue.push(pending(2, 0.), Vec3::ZERO, 0.);
        assert!(queue.release(0.1, true).is_empty());
        queue.frame.markers.push(Vec3::new(2., 3., 4.));
        let volley = queue.release(0.2, true);
        assert_eq!(
            volley.iter().map(|p| p.0.target).collect::<Vec<_>>(),
            vec![11, 12]
        );
        assert!(volley.iter().all(|p| p.1 == Vec3::new(2., 3., 4.)));
        queue.push(pending(3, 0.2), Vec3::ZERO, 0.2);
        assert!(
            queue.release(0.21, true).is_empty(),
            "same marker cannot release a later GO"
        );
        assert_eq!(
            queue.frame.markers.len(),
            0,
            "only the independent visual readback is consumed"
        );
    }
    #[test]
    fn no_kit_is_immediate_natural_end_and_never_started_have_source_fallbacks() {
        let mut queue = queue();
        queue.frame.has_animation = false;
        queue.push(pending(1, 0.), Vec3::ZERO, 0.);
        assert_eq!(queue.release(0., true).len(), 1);
        queue.frame.has_animation = true;
        queue.push(pending(2, 0.), Vec3::ZERO, 0.);
        queue.frame.live = false;
        assert_eq!(
            queue.release(0.1, true).len(),
            1,
            "one-shot ended without release tag"
        );
        queue.push(pending(3, 1.), Vec3::ZERO, 1.);
        assert!(queue.release(1.24, true).is_empty());
        assert!(queue.release(1.25, true).is_empty());
        assert_eq!(queue.release(1.251, true).len(), 1);
    }
    #[test]
    fn paused_release_and_equipment_owner_or_run_change_do_not_replay() {
        let mut queue = queue();
        queue.push(pending(1, 0.), Vec3::ZERO, 0.);
        queue.frame.markers.push(Vec3::X);
        assert!(queue.release(0., false).is_empty());
        assert_eq!(queue.release(0., true).len(), 1);
        queue.push(pending(2, 0.), Vec3::ZERO, 0.);
        queue.prepare(Some(6606), true);
        assert!(queue.release(1., true).is_empty());
        queue.push(pending(3, 0.), Vec3::ZERO, 0.);
        queue.frame.owner = None;
        queue.prepare(Some(6606), true);
        assert!(queue.release(1., true).is_empty());
        queue.push(pending(4, 0.), Vec3::ZERO, 0.);
        queue.prepare(Some(6606), false);
        assert!(queue.release(1., true).is_empty());
        queue.push(pending(5, 0.), Vec3::ZERO, 0.);
        queue.clear();
        assert!(queue.release(1., true).is_empty());
    }
    #[test]
    fn queue_consumes_only_visual_deadline_and_preserves_confirmed_dead_target() {
        assert!((flight_duration(20., 0.5, 0.2) - 0.3).abs() < 1e-6);
        assert!((flight_duration(20., 0.5, 0.7) - 0.2).abs() < 1e-6);
        let mut queue = queue();
        queue.push(pending(4, 0.), Vec3::ZERO, 0.);
        queue.frame.markers.push(Vec3::X);
        let (pending, _) = queue.release(0.3, true).remove(0);
        assert_eq!(pending.target, 14);
        assert_eq!(pending.endpoint, Vec3::new(10., 2., 0.));
        assert_eq!(pending.total, 0.5, "never rewrites core damage clock");
    }

    #[test]
    fn sync_keeps_go_targets_and_marker_pose_after_core_missiles_and_targets_disappear() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(Model {
            path: "fixture".into(),
            bounds: None,
            owner_reach: 0.,
            idle_seq: None,
            meshes: vec![],
            skeleton: Skeleton { bones: vec![] },
            globals: vec![],
            animations: vec![],
            emitters: vec![],
            ribbons: vec![],
        });
        fx.spells[index(SkillId::AutoShot)].bindings.push(Binding {
            effect_id: 0,
            stage: Stage::Missile,
            model: 0,
            attachment: u16::MAX,
        });
        let simulation = survivors_core::Simulation::new(42);
        let hash = simulation.state_hash();
        let mut snapshot = simulation.snapshot();
        snapshot.class_id = survivors_core::ClassId::Hunter;
        snapshot.phase = Phase::Playing;
        snapshot.projectiles = [11, 12]
            .into_iter()
            .map(|target| survivors_core::ProjectileSnapshot {
                id: target + 100,
                caster: survivors_core::ProjectileCaster::Hero,
                skill: SkillId::AutoShot,
                target,
                origin: Vec2::ZERO,
                total: 0.5,
                position: Vec2::ZERO,
                target_position: Vec2::new(10., 0.),
                remaining: 0.5,
            })
            .collect();
        let mut frame = queue().frame;
        fx.set_missile_release_frame(frame.clone());
        let initial_target = |actor: Option<u64>, _: Endpoint| {
            actor.map(|_| Mat4::from_translation(Vec3::new(10., 2., 0.)))
        };
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &initial_target, None);
        assert!(
            fx.instances.is_empty(),
            "must wait for actual release marker"
        );
        snapshot.projectiles.clear();
        snapshot.enemies.clear();
        snapshot.elapsed = 0.2;
        snapshot.phase = Phase::Paused;
        frame.markers.push(Vec3::new(1., 3., 0.));
        fx.set_missile_release_frame(frame.clone());
        fx.sync(&snapshot, &[], 1., &|_| 0., &|_, _| None, None);
        assert!(fx.instances.is_empty());
        snapshot.phase = Phase::Playing;
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &|_, _| None, None);
        assert_eq!(fx.instances.len(), 2);
        let mut targets = Vec::new();
        for instance in &fx.instances {
            let flight = fx.flights.get(&instance.projectile.unwrap()).unwrap();
            targets.push(flight.source.target_actor.unwrap());
            assert_eq!(instance.transform.w_axis.truncate(), Vec3::new(1., 3., 0.));
            assert_eq!(flight.target_position, [10., 0.]);
            assert_eq!(flight.source.last_target, Vec3::new(10., 2., 0.));
            assert!((flight.remaining - 0.3).abs() < 1e-6);
        }
        assert_eq!(
            targets,
            vec![11, 12],
            "coincident positions cannot replace GO identity"
        );
        snapshot.elapsed = 0.22;
        fx.set_missile_release_frame(frame);
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &|_, _| None, None);
        assert_eq!(fx.instances.len(), 2, "drained GO cannot replay");
        fx.clear_run();
        snapshot.phase = Phase::Menu;
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &|_, _| None, None);
        assert!(fx.instances.is_empty());
        assert_eq!(simulation.state_hash(), hash);
    }
}
