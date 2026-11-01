//! Serial source decoding; browsers use isolated, cancellable asset Workers.
use crate::assets::content::WowSource;
use crate::presentation::wow_actor_pose::PreparedAppearanceRig;
use menilla_assets::{CharacterAppearanceRequest, NativeAppearance};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc,
};
use survivors_core::ClassId;
#[cfg(test)]
use survivors_core::GearId;

#[cfg(any(target_arch = "wasm32", test))]
pub(super) mod worker_contract;

pub struct AppearanceReady {
    pub class_id: ClassId,
    /// Complete world identity. Preview only changes weapon_sheathed to false.
    /// Callers must compare this again before submitting GPU work.
    pub request: CharacterAppearanceRequest,
    pub display_ids: [u32; 10],
    pub show_helmet: bool,
    pub world: NativeAppearance,
    pub preview: NativeAppearance,
    pub rig: Arc<PreparedAppearanceRig>,
    pub native_effects: Arc<menilla_world::effects::native::NativeEffectAssets>,
}

struct Reply {
    look: Look,
    result: Result<AppearanceReady, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    revision: u64,
    class_id: ClassId,
    request: CharacterAppearanceRequest,
}

pub struct AppearanceRuntime {
    requests: Sender<Look>,
    replies: Receiver<Reply>,
    desired: Option<Look>,
    error: Option<String>,
    requested: u64,
    completed: u64,
    discarded: u64,
    #[cfg(target_arch = "wasm32")]
    browser: BrowserWorker,
}

#[cfg(target_arch = "wasm32")]
struct BrowserWorker {
    source: Arc<WowSource>,
    work: Receiver<Look>,
    done: Sender<Reply>,
    current: Option<(Look, super::web_worker::AppearanceJob)>,
}

/// Native threads and isolated WASM Workers use the same pair decoder.
pub(super) fn decode_appearance(
    source: &WowSource,
    class_id: ClassId,
    request: CharacterAppearanceRequest,
) -> anyhow::Result<AppearanceReady> {
    let world = source.character_appearance_with_identity(class_id.raw(), request)?;
    let preview = source.character_appearance_with_identity(
        class_id.raw(),
        CharacterAppearanceRequest {
            weapon_sheathed: false,
            ..request
        },
    )?;
    let rig =
        crate::presentation::wow_actor_pose::prepare_appearance_rig(source, class_id, &world)?;
    let native_effects = super::wow_assets::load_native_effects(
        source,
        [world.decoded.as_ref(), preview.decoded.as_ref()],
    )?;
    Ok(AppearanceReady {
        class_id,
        request,
        display_ids: request.display_ids,
        show_helmet: request.show_helmet,
        world,
        preview,
        rig,
        native_effects,
    })
}

impl AppearanceRuntime {
    pub fn new(source: Arc<WowSource>) -> Self {
        let (requests, work) = mpsc::channel::<Look>();
        let (done, replies) = mpsc::channel::<Reply>();
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("myth-wardrobe".into())
            .spawn(move || {
                while let Ok(mut look) = work.recv() {
                    // Collapse changes made during a previous conversion. A single
                    // worker decodes source models; never spawn per frame/equip click.
                    while let Ok(newer) = work.try_recv() {
                        look = newer;
                    }
                    let result = decode_appearance(&source, look.class_id, look.request)
                        .map_err(|error| format!("Equipped character appearance: {error:#}"));
                    if done.send(Reply { look, result }).is_err() {
                        break;
                    }
                }
            })
            .expect("starting wardrobe worker");
        Self {
            requests,
            replies,
            desired: None,
            error: None,
            requested: 0,
            completed: 0,
            discarded: 0,
            #[cfg(target_arch = "wasm32")]
            browser: BrowserWorker {
                source,
                work,
                done,
                current: None,
            },
        }
    }
    /// Safe to call every frame. A failed request is not retried until equipment
    /// or visibility changes, so unavailable art never creates a busy retry loop.
    #[cfg(test)]
    pub fn request(&mut self, equipped: &[Option<GearId>; 10], show_helmet: bool) {
        self.request_for_class(ClassId::Mage, equipped, show_helmet);
    }
    #[cfg(test)]
    pub fn request_for_class(
        &mut self,
        class_id: ClassId,
        equipped: &[Option<GearId>; 10],
        show_helmet: bool,
    ) {
        let displays = equipped.map(|id| id.map_or(0, |id| id.definition().display_id));
        self.request_for_identity(
            class_id,
            menilla_assets::CharacterAppearanceRequest {
                race_id: 1,
                sex: 1,
                skin: 0,
                face: 0,
                hair_style: 0,
                hair_color: 0,
                facial_hair: 0,
                display_ids: displays,
                weapon_sheathed: crate::presentation::class_presentation::weapon_sheathed(class_id),
                show_helmet,
            },
        );
    }
    /// Full identity supplied by a caller that owns its race/customization
    /// selection. This does not select or unlock a race on behalf of the UI.
    pub fn request_for_identity(&mut self, class_id: ClassId, request: CharacterAppearanceRequest) {
        if self
            .desired
            .is_some_and(|look| look.class_id == class_id && look.request == request)
        {
            return;
        }
        self.requested += 1;
        let look = Look {
            revision: self.requested,
            class_id,
            request,
        };
        self.desired = Some(look);
        self.error = None;
        if self.requests.send(look).is_err() {
            self.error = Some("Character appearance worker stopped".into());
            eprintln!("{}", self.error.as_deref().unwrap());
        }
        #[cfg(target_arch = "wasm32")]
        self.dispatch_browser();
    }

    #[cfg(target_arch = "wasm32")]
    fn dispatch_browser(&mut self) {
        let Ok(mut look) = self.browser.work.try_recv() else {
            return;
        };
        while let Ok(newer) = self.browser.work.try_recv() {
            look = newer;
        }
        // A newer loadout invalidates and terminates the previous decoder. Its
        // transferred payloads can never publish after this selection change.
        self.browser.current = None;
        match super::web_worker::AppearanceJob::start(
            &self.browser.source,
            look.class_id,
            look.request,
        ) {
            Ok(job) => self.browser.current = Some((look, job)),
            Err(error) => {
                let _ = self.browser.done.send(Reply {
                    look,
                    result: Err(format!("{error:#}")),
                });
            }
        }
    }
    /// The caller queues both returned prefabs and retains old actors until
    /// their asset handles resolve. Superseded requests never reach the view.
    pub fn poll(&mut self) -> Option<AppearanceReady> {
        #[cfg(target_arch = "wasm32")]
        if let Some((look, job)) = &mut self.browser.current {
            if let Some(result) = job.poll() {
                let look = *look;
                let result = result
                    .map(|(world, preview, rig, native_effects)| AppearanceReady {
                        class_id: look.class_id,
                        request: look.request,
                        display_ids: look.request.display_ids,
                        show_helmet: look.request.show_helmet,
                        world,
                        preview,
                        rig,
                        native_effects,
                    })
                    .map_err(|e| format!("{e:#}"));
                let _ = self.browser.done.send(Reply { look, result });
                self.browser.current = None;
            }
        }
        let mut ready = None;
        while let Ok(reply) = self.replies.try_recv() {
            if self.desired != Some(reply.look) {
                self.discarded += 1;
                continue;
            }
            match reply.result {
                Ok(value) => {
                    self.completed += 1;
                    self.error = None;
                    ready = Some(value);
                }
                Err(error) => {
                    eprintln!("{error}");
                    self.error = Some(error);
                }
            }
        }
        ready
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    /// Source decoding succeeded, but publishing the result to a renderer failed.
    /// Keep the failed request deduplicated until the user explicitly retries.
    pub fn fail(&mut self, error: String) {
        self.error = Some(error);
    }
    /// Explicit retry only. Normal per-frame requests deliberately remain
    /// deduplicated after errors to avoid continuously hammering source assets.
    pub fn retry_failed(&mut self) {
        if self.error.take().is_some() {
            self.desired = None;
        }
    }
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({
            "desired":self.desired.map(|look| serde_json::json!({"revision":look.revision,"class_id":look.class_id.raw(),"request":look.request,"display_ids":look.request.display_ids,"show_helmet":look.request.show_helmet})),"requested":self.requested,"completed":self.completed,
            "discarded":self.discarded,"error":self.error,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn scheduler() -> (AppearanceRuntime, Receiver<Look>, Sender<Reply>) {
        let (requests, work) = mpsc::channel();
        let (done, replies) = mpsc::channel();
        (
            AppearanceRuntime {
                requests,
                replies,
                desired: None,
                error: None,
                requested: 0,
                completed: 0,
                discarded: 0,
            },
            work,
            done,
        )
    }
    fn base_request() -> CharacterAppearanceRequest {
        menilla_assets::CharacterAppearanceRequest {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            display_ids: [0; 10],
            weapon_sheathed: true,
            show_helmet: true,
        }
    }
    fn ready(look: Look) -> AppearanceReady {
        let decoded = Arc::new(menilla_assets::DecodedModel {
            meshes: vec![],
            textures: Default::default(),
            bones: vec![],
            clips: vec![],
            source_rig: None,
            source_info: None,
            metadata: serde_json::json!({}),
        });
        let appearance = NativeAppearance {
            key: "scheduler-fixture".into(),
            model: serde_json::json!({}),
            decoded,
        };
        AppearanceReady {
            class_id: look.class_id,
            request: look.request,
            display_ids: look.request.display_ids,
            show_helmet: look.request.show_helmet,
            world: appearance.clone(),
            preview: appearance,
            rig: PreparedAppearanceRig::scheduler_fixture(),
            native_effects: Arc::new(Default::default()),
        }
    }

    #[test]
    fn all_identity_fields_participate_in_deduplication_and_stale_success_filtering() {
        let (mut runtime, work, done) = scheduler();
        let base = base_request();
        runtime.request_for_identity(ClassId::Mage, base);
        let old = work.try_recv().unwrap();
        runtime.request_for_identity(ClassId::Mage, base);
        assert!(work.try_recv().is_err());
        for field in 0..19 {
            let mut next = base;
            match field {
                0 => next.race_id = 2,
                1 => next.sex = 0,
                2 => next.skin = 1,
                3 => next.face = 1,
                4 => next.hair_style = 1,
                5 => next.hair_color = 1,
                6 => next.facial_hair = 1,
                7..=16 => next.display_ids[field - 7] = 563,
                17 => next.weapon_sheathed = false,
                _ => next.show_helmet = false,
            }
            runtime.request_for_identity(ClassId::Mage, next);
            let changed = work.try_recv().unwrap();
            assert_eq!(changed.request, next);
            runtime.request_for_identity(ClassId::Mage, next);
            assert!(work.try_recv().is_err());
        }
        done.send(Reply {
            look: old,
            result: Ok(ready(old)),
        })
        .unwrap();
        assert!(runtime.poll().is_none());
        assert_eq!(runtime.discarded, 1);
        let latest = runtime.desired.unwrap();
        done.send(Reply {
            look: latest,
            result: Ok(ready(latest)),
        })
        .unwrap();
        let accepted = runtime.poll().unwrap();
        assert_eq!(accepted.request, latest.request);
        assert_eq!(accepted.display_ids, accepted.request.display_ids);
        assert_eq!(accepted.show_helmet, accepted.request.show_helmet);
    }

    #[test]
    fn returning_to_identical_appearance_does_not_accept_an_older_generation() {
        let (mut runtime, work, done) = scheduler();
        let first = base_request();
        runtime.request_for_identity(ClassId::Mage, first);
        let old = work.try_recv().unwrap();
        runtime.request_for_identity(
            ClassId::Mage,
            CharacterAppearanceRequest { face: 1, ..first },
        );
        let _middle = work.try_recv().unwrap();
        runtime.request_for_identity(ClassId::Mage, first);
        let current = work.try_recv().unwrap();
        assert_eq!(old.request, current.request);
        assert_ne!(old.revision, current.revision);
        done.send(Reply {
            look: old,
            result: Err("old same-identity error".into()),
        })
        .unwrap();
        done.send(Reply {
            look: old,
            result: Ok(ready(old)),
        })
        .unwrap();
        assert!(runtime.poll().is_none());
        assert!(runtime.error().is_none());
        assert_eq!(runtime.discarded, 2);
        done.send(Reply {
            look: current,
            result: Ok(ready(current)),
        })
        .unwrap();
        assert_eq!(runtime.poll().unwrap().request, first);
    }

    #[test]
    fn legacy_and_explicit_human_fixture_share_one_scheduled_identity() {
        let (mut runtime, work, _done) = scheduler();
        runtime.request_for_class(ClassId::Mage, &[None; 10], true);
        let legacy = work.try_recv().unwrap();
        assert_eq!((legacy.request.race_id, legacy.request.sex), (1, 1));
        runtime.request_for_identity(ClassId::Mage, legacy.request);
        assert!(work.try_recv().is_err());
        assert_eq!(runtime.requested, 1);
    }

    #[test]
    fn changing_class_invalidates_an_identical_empty_loadout_and_stale_reply() {
        let (requests, work) = mpsc::channel();
        let (done, replies) = mpsc::channel();
        let mut runtime = AppearanceRuntime {
            requests,
            replies,
            desired: None,
            error: None,
            requested: 0,
            completed: 0,
            discarded: 0,
        };
        runtime.request_for_class(ClassId::Mage, &[None; 10], true);
        let mage = work.try_recv().unwrap();
        runtime.request_for_class(ClassId::Warrior, &[None; 10], true);
        let warrior = work.try_recv().unwrap();
        assert_eq!(mage.request.display_ids, warrior.request.display_ids);
        assert_ne!(mage, warrior);
        done.send(Reply {
            look: mage,
            result: Err("stale Mage".into()),
        })
        .unwrap();
        assert!(runtime.poll().is_none());
        assert_eq!(runtime.discarded, 1);
        assert!(runtime.error().is_none());
        runtime.request_for_class(ClassId::Warrior, &[None; 10], true);
        assert!(work.try_recv().is_err());
    }

    #[test]
    fn hiding_helmet_requests_a_new_look_and_rejects_old_visibility_reply() {
        let (requests, work) = mpsc::channel();
        let (done, replies) = mpsc::channel();
        let mut runtime = AppearanceRuntime {
            requests,
            replies,
            desired: None,
            error: None,
            requested: 0,
            completed: 0,
            discarded: 0,
        };
        let mut equipped = [None; 10];
        equipped[0] = GearId::from_parts(0, 4);
        runtime.request(&equipped, true);
        let visible = work.try_recv().unwrap();
        runtime.request(&equipped, false);
        let hidden = work.try_recv().unwrap();
        assert_eq!(visible.request.display_ids, hidden.request.display_ids);
        assert_eq!(equipped[0], GearId::from_parts(0, 4));
        assert!(visible.request.show_helmet);
        assert!(!hidden.request.show_helmet);
        runtime.request(&equipped, false);
        assert!(
            work.try_recv().is_err(),
            "unchanged visibility must not restart decoding"
        );
        done.send(Reply {
            look: visible,
            result: Err("superseded visible look".into()),
        })
        .unwrap();
        done.send(Reply {
            look: hidden,
            result: Err("current hidden look".into()),
        })
        .unwrap();
        assert!(runtime.poll().is_none());
        assert_eq!(runtime.discarded, 1);
        assert_eq!(runtime.error(), Some("current hidden look"));
        runtime.request(&equipped, false);
        assert!(
            work.try_recv().is_err(),
            "a failure must not retry every frame"
        );
        runtime.retry_failed();
        assert!(runtime.error().is_none());
        runtime.request(&equipped, false);
        assert_eq!(work.try_recv().unwrap().request, hidden.request);
        runtime.retry_failed();
        runtime.request(&equipped, false);
        assert!(
            work.try_recv().is_err(),
            "retry without a failure must not decode again"
        );
        runtime.request(&equipped, true);
        assert_eq!(work.try_recv().unwrap().request, visible.request);
        assert!(runtime.error().is_none());
        runtime.fail("prefab publication failed".into());
        runtime.request(&equipped, true);
        assert!(work.try_recv().is_err());
        runtime.retry_failed();
        runtime.request(&equipped, true);
        assert_eq!(work.try_recv().unwrap().request, visible.request);
    }
}
