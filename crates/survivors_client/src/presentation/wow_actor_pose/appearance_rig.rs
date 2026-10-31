//! CPU-only body-dependent data prepared beside the dressed model, never by UI/GPU code.
use super::*;
use crate::assets::content::WowSource;
use menilla_assets::NativeAppearance;
use serde::{Deserialize, Serialize};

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

#[cfg(target_arch = "wasm32")]
#[derive(Serialize, Deserialize)]
struct RigWire {
    fingerprint: String,
    key: String,
    source: String,
    cast_alias: Option<String>,
    attachments: BTreeMap<u16, (usize, [f32; 3])>,
    portrait: Option<PreparedPortraitCamera>,
    footsteps: PreparedFootsteps,
}

impl PreparedAppearanceRig {
    pub fn sound_kit_ids(&self) -> Vec<u32> {
        self.pose.sound_kit_ids()
    }
    pub fn prepare(
        source: &WowSource,
        class: survivors_core::ClassId,
        appearance: &NativeAppearance,
    ) -> Result<Arc<Self>> {
        let path = appearance.model["source_m2"]
            .as_str()
            .context("appearance body source missing")?;
        let bytes = source.read_actor_source_bytes(path)?;
        let pose = source_from_metadata(&appearance.model, &appearance.decoded, class)?;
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

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn encode_worker(&self) -> Result<Vec<u8>> {
        menilla_assets::wire::encode(&RigWire {
            fingerprint: self.fingerprint.clone(),
            key: self.key.clone(),
            source: self.pose.source.clone(),
            cast_alias: self.pose.clips.get("cast").and_then(|cast| {
                self.pose
                    .clips
                    .iter()
                    .find(|(name, clip)| {
                        name.as_str() != "cast" && clip.seq_index == cast.seq_index
                    })
                    .map(|(name, _)| name.clone())
            }),
            attachments: self.attachments.clone(),
            portrait: self.portrait,
            footsteps: self.footsteps.clone(),
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn decode_worker_with_model(
        bytes: &[u8],
        appearance: &NativeAppearance,
    ) -> Result<Arc<Self>> {
        let wire: RigWire = menilla_assets::wire::decode(bytes)?;
        let rig = appearance
            .decoded
            .source_rig
            .as_deref()
            .context("canonical appearance rig missing")?;
        let pose = ActorPoseSource::from_prepared_rig(
            &wire.source,
            &appearance.model,
            wire.cast_alias.as_deref(),
            rig,
        )?;
        ensure!(
            wire.attachments
                .values()
                .all(|(index, offset)| *index < pose.skeleton.bones.len()
                    && offset.iter().all(|v| v.is_finite())),
            "prepared actor attachment is invalid"
        );
        let result = Arc::new(Self {
            fingerprint: wire.fingerprint,
            key: wire.key,
            pose,
            attachments: wire.attachments,
            portrait: wire.portrait,
            footsteps: wire.footsteps,
        });
        result.validate(appearance)?;
        Ok(result)
    }

    #[cfg(test)]
    pub(crate) fn scheduler_fixture() -> Arc<Self> {
        Arc::new(Self {
            fingerprint: String::new(),
            key: String::new(),
            pose: Arc::new(ActorPoseSource {
                source: String::new(),
                skeleton: benilla_formats::Skeleton::default(),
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
}
