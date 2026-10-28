//! CPU-only body-dependent data prepared beside the dressed model, never by UI/GPU code.
use super::*;
use myth_wow_assets::{NativeAppearance, WowSource};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PreparedPortraitCamera {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub fov: f32,
    pub near_clip: f32,
    pub roll: f32,
}
impl From<benilla_formats::M2PortraitCamera> for PreparedPortraitCamera {
    fn from(camera: benilla_formats::M2PortraitCamera) -> Self {
        Self {
            position: camera.position,
            target: camera.target,
            fov: camera.fov,
            near_clip: camera.near_clip,
            roll: camera.roll,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PreparedFootstepKey {
    pub time: f32,
    pub bone: u16,
    pub offset: [f32; 3],
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PreparedFootstepClip {
    pub duration: f32,
    pub keys: Vec<PreparedFootstepKey>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct PreparedFootsteps {
    pub source_m2: String,
    pub class: u32,
    pub clips: BTreeMap<String, PreparedFootstepClip>,
}

/// One complete body contract. The pose, source event bones, attachments and
/// portrait camera are replaced together when the visible body changes.
pub struct PreparedAppearanceRig {
    fingerprint: String,
    key: String,
    pose: Arc<ActorPoseSource>,
    attachments: BTreeMap<u16, (usize, [f32; 3])>,
    pub portrait: Option<PreparedPortraitCamera>,
    footsteps: PreparedFootsteps,
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Serialize, Deserialize)]
struct RigWire {
    fingerprint: String,
    key: String,
    source: String,
    skeleton: Skeleton,
    globals: Vec<GlobalSeqBone>,
    // Only sequences used by this appearance cross the boundary, once each.
    animations: Vec<ModelAnimation>,
    clips: BTreeMap<String, usize>,
    attachments: BTreeMap<u16, (usize, [f32; 3])>,
    portrait: Option<PreparedPortraitCamera>,
    footsteps: PreparedFootsteps,
}

impl PreparedAppearanceRig {
    pub fn prepare(
        source: &WowSource,
        class: survivors_core::ClassId,
        appearance: &NativeAppearance,
    ) -> Result<Arc<Self>> {
        let path = appearance.model["source_m2"]
            .as_str()
            .context("appearance body source missing")?;
        let bytes = source.read_actor_source_bytes(path)?;
        let pose = ActorPoseSource::from_source_bytes(path, &appearance.model, class, &bytes)?;
        let footstep_class = source.with_chain(|chain| {
            let voices = benilla_formats::load_creature_voice_catalog(chain)?;
            Ok(appearance.model["display_id"]
                .as_u64()
                .and_then(|id| voices.for_display(id as u32))
                .map_or(0, |voice| voice.footstep_class))
        })?;
        let footsteps = PreparedFootsteps {
            source_m2: path.into(),
            class: footstep_class,
            clips: pose
                .clips
                .iter()
                .map(|(name, animation)| {
                    let keys = animation
                        .events
                        .iter()
                        .filter(|e| e.ident == *b"$FSD")
                        .filter_map(|e| {
                            let bone = pose.skeleton.bones.get(e.bone as usize)?;
                            let p = Vec3::from_array(e.position) - Vec3::from_array(bone.pivot);
                            Some(PreparedFootstepKey {
                                time: e.time,
                                bone: e.bone,
                                offset: [-p.y, p.z, -p.x],
                            })
                        })
                        .collect();
                    (
                        name.clone(),
                        PreparedFootstepClip {
                            duration: animation.duration,
                            keys,
                        },
                    )
                })
                .collect(),
        };
        let m2 = benilla_m2::parse_m2(&mut std::io::Cursor::new(bytes.as_slice()))?;
        let mut attachments = BTreeMap::new();
        for id in 0..m2.model().attach_lookup.len() {
            if let Some(point) = m2.model().attachment(id as u16) {
                if let Some(bone) = pose.skeleton.bones.get(point.bone as usize) {
                    let p = Vec3::from_array(point.position) - Vec3::from_array(bone.pivot);
                    attachments.insert(id as u16, (point.bone as usize, [-p.y, p.z, -p.x]));
                }
            }
        }
        let rig = Arc::new(Self {
            fingerprint: source.fingerprint.clone(),
            key: appearance.key.clone(),
            pose,
            attachments,
            portrait: benilla_formats::parse_m2_portrait_camera(&bytes).map(Into::into),
            footsteps,
        });
        rig.validate(appearance)?;
        Ok(rig)
    }

    pub fn validate(&self, appearance: &NativeAppearance) -> Result<()> {
        ensure!(
            self.key == appearance.key,
            "Prepared body rig belongs to another appearance"
        );
        ensure!(
            appearance.model["source_snapshot"] == self.fingerprint,
            "Prepared body rig belongs to another resource source"
        );
        ensure!(
            appearance.model["source_m2"]
                .as_str()
                .is_some_and(|source| source.eq_ignore_ascii_case(&self.pose.source)),
            "Prepared body rig source M2 differs from appearance"
        );
        ensure!(
            appearance.model["validation"]["bones"].as_u64()
                == Some(self.pose.skeleton.bones.len() as u64),
            "Prepared body rig bone count differs from decoded body"
        );
        for i in 0..self.pose.skeleton.bones.len() {
            ensure!(
                appearance
                    .decoded
                    .bones
                    .iter()
                    .any(|bone| bone.name == format!("m2_bone_{i}")),
                "Decoded appearance lacks prepared source bone {i}"
            );
        }
        Ok(())
    }

    pub(crate) fn pose(&self) -> Arc<ActorPoseSource> {
        self.pose.clone()
    }

    pub(crate) fn footsteps(&self) -> &PreparedFootsteps {
        &self.footsteps
    }

    pub fn attachment_frame(&self, scene: &Scene, root: NodeHandle, tag: u16) -> Option<Mat4> {
        if let Some(mixer) = scene.animation_mixers.get(root) {
            for candidate in [tag, 0x0f, 0x13] {
                if let Some(&(index, offset)) = self.attachments.get(&candidate) {
                    let name = format!("m2_bone_{index}");
                    if let Some(bone) = mixer
                        .rig()
                        .bones
                        .iter()
                        .copied()
                        .find(|&h| scene.name(h) == Some(name.as_str()))
                    {
                        return Some(
                            Mat4::from(*scene.node(bone)?.world_matrix())
                                * Mat4::from_translation(Vec3::from_array(offset)),
                        );
                    }
                }
            }
        }
        Some(Mat4::from(*scene.node(root)?.world_matrix()))
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn encode_worker(&self) -> Result<Vec<u8>> {
        let clips = self
            .pose
            .clips
            .iter()
            .map(|(name, clip)| (name.clone(), clip.seq_index))
            .collect();
        let sequences = self
            .pose
            .clips
            .values()
            .map(|clip| (clip.seq_index, clip.as_ref().clone()))
            .collect::<BTreeMap<_, _>>();
        myth_wow_assets::wire::encode(&RigWire {
            fingerprint: self.fingerprint.clone(),
            key: self.key.clone(),
            source: self.pose.source.clone(),
            skeleton: self.pose.skeleton.clone(),
            globals: self.pose.globals.clone(),
            animations: sequences.into_values().collect(),
            clips,
            attachments: self.attachments.clone(),
            portrait: self.portrait,
            footsteps: self.footsteps.clone(),
        })
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn decode_worker(bytes: &[u8]) -> Result<Arc<Self>> {
        let wire: RigWire = myth_wow_assets::wire::decode(bytes)?;
        ensure!(
            !wire.skeleton.bones.is_empty(),
            "empty prepared actor skeleton"
        );
        for (i, bone) in wire.skeleton.bones.iter().enumerate() {
            ensure!(
                bone.parent < 0 || (bone.parent as usize) < i,
                "prepared actor parent order invalid"
            );
        }
        let animations = Arc::new(
            wire.animations
                .into_iter()
                .map(Arc::new)
                .collect::<Vec<_>>(),
        );
        let mut clips = BTreeMap::new();
        for (name, sequence) in wire.clips {
            let clip = animations
                .iter()
                .find(|clip| clip.seq_index == sequence)
                .context("prepared actor sequence missing")?;
            // M2 tracks are sparse: unkeyed bones deliberately remain absent.
            ensure!(
                clip.bones
                    .iter()
                    .all(|track| (track.bone as usize) < wire.skeleton.bones.len()),
                "prepared actor clip references another rig"
            );
            clips.insert(name, clip.clone());
        }
        ensure!(clips.contains_key("cast"), "prepared actor cast missing");
        ensure!(
            wire.attachments
                .values()
                .all(|(index, offset)| *index < wire.skeleton.bones.len()
                    && offset.iter().all(|v| v.is_finite())),
            "prepared actor attachment is invalid"
        );
        ensure!(
            wire.footsteps.source_m2.eq_ignore_ascii_case(&wire.source),
            "prepared footsteps belong to another body"
        );
        ensure!(
            wire.footsteps
                .clips
                .values()
                .all(|clip| clip.duration.is_finite()
                    && clip
                        .keys
                        .iter()
                        .all(|key| (key.bone as usize) < wire.skeleton.bones.len()
                            && key.time.is_finite()
                            && key.offset.iter().all(|v| v.is_finite()))),
            "prepared footstep marker is invalid"
        );
        let upper_root = wire
            .skeleton
            .bones
            .iter()
            .position(|b| b.key_bone == 4)
            .or_else(|| wire.skeleton.bones.iter().position(|b| b.key_bone == 6));
        let upper_mask = (0..wire.skeleton.bones.len())
            .map(|i| upper_root.is_some_and(|root| in_subtree(&wire.skeleton, i, root)))
            .collect();
        Ok(Arc::new(Self {
            fingerprint: wire.fingerprint,
            key: wire.key,
            pose: Arc::new(ActorPoseSource {
                source: wire.source,
                skeleton: wire.skeleton,
                globals: wire.globals,
                clips,
                animations,
                upper_root,
                upper_mask,
            }),
            attachments: wire.attachments,
            portrait: wire.portrait,
            footsteps: wire.footsteps,
        }))
    }

    #[cfg(test)]
    pub(crate) fn scheduler_fixture() -> Arc<Self> {
        Arc::new(Self {
            fingerprint: String::new(),
            key: String::new(),
            pose: Arc::new(ActorPoseSource {
                source: String::new(),
                skeleton: Skeleton::default(),
                globals: vec![],
                clips: BTreeMap::new(),
                animations: Arc::new(vec![]),
                upper_root: None,
                upper_mask: vec![],
            }),
            attachments: BTreeMap::new(),
            portrait: None,
            footsteps: PreparedFootsteps::default(),
        })
    }

    #[cfg(test)]
    pub(super) fn test_from_pose(pose: Arc<ActorPoseSource>) -> Arc<Self> {
        let footsteps = PreparedFootsteps {
            source_m2: pose.source.clone(),
            ..Default::default()
        };
        Arc::new(Self {
            fingerprint: "fixture-source".into(),
            key: "fixture-key".into(),
            pose,
            attachments: BTreeMap::from([(0x15, (2, [0., 0., 0.5]))]),
            portrait: None,
            footsteps,
        })
    }
}
