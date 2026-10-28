//! Serial source decoding; browsers use isolated, cancellable asset Workers.
use myth_wow_assets::{MageAppearanceRequest, NativeAppearance, WowSource};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc,
};
use survivors_core::{ClassId, GearId};

pub struct AppearanceReady {
    pub class_id: ClassId,
    pub display_ids: [u32; 10],
    pub show_helmet: bool,
    pub world: NativeAppearance,
    pub preview: NativeAppearance,
}

struct Reply {
    look: Look,
    result: Result<AppearanceReady, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    class_id: ClassId,
    display_ids: [u32; 10],
    show_helmet: bool,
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

fn decode_appearance(source: &WowSource, look: Look) -> Result<AppearanceReady, String> {
    (|| -> anyhow::Result<AppearanceReady> {
        let world = source.character_appearance(
            look.class_id.raw(),
            MageAppearanceRequest {
                display_ids: look.display_ids,
                weapon_sheathed: crate::presentation::class_presentation::weapon_sheathed(
                    look.class_id,
                ),
                show_helmet: look.show_helmet,
            },
        )?;
        let preview = source.character_appearance(
            look.class_id.raw(),
            MageAppearanceRequest {
                display_ids: look.display_ids,
                weapon_sheathed: false,
                show_helmet: look.show_helmet,
            },
        )?;
        Ok(AppearanceReady {
            class_id: look.class_id,
            display_ids: look.display_ids,
            show_helmet: look.show_helmet,
            world,
            preview,
        })
    })()
    .map_err(|error| format!("Equipped character appearance: {error:#}"))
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
                    let result = decode_appearance(&source, look);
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
    pub fn request_for_class(
        &mut self,
        class_id: ClassId,
        equipped: &[Option<GearId>; 10],
        show_helmet: bool,
    ) {
        let displays = equipped.map(|id| id.map_or(0, |id| id.definition().display_id));
        let look = Look {
            class_id,
            display_ids: displays,
            show_helmet,
        };
        if self.desired == Some(look) {
            return;
        }
        self.desired = Some(look);
        self.error = None;
        self.requested += 1;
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
            look.display_ids,
            look.show_helmet,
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
                    .map(|(world, preview)| AppearanceReady {
                        class_id: look.class_id,
                        display_ids: look.display_ids,
                        show_helmet: look.show_helmet,
                        world,
                        preview,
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
            "desired":self.desired.map(|look| serde_json::json!({"class_id":look.class_id.raw(),"display_ids":look.display_ids,"show_helmet":look.show_helmet})),"requested":self.requested,"completed":self.completed,
            "discarded":self.discarded,"error":self.error,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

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
        assert_eq!(mage.display_ids, warrior.display_ids);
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
        assert_eq!(visible.display_ids, hidden.display_ids);
        assert_eq!(equipped[0], GearId::from_parts(0, 4));
        assert!(visible.show_helmet);
        assert!(!hidden.show_helmet);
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
        assert_eq!(work.try_recv().unwrap(), hidden);
        runtime.retry_failed();
        runtime.request(&equipped, false);
        assert!(
            work.try_recv().is_err(),
            "retry without a failure must not decode again"
        );
        runtime.request(&equipped, true);
        assert_eq!(work.try_recv().unwrap(), visible);
        assert!(runtime.error().is_none());
        runtime.fail("prefab publication failed".into());
        runtime.request(&equipped, true);
        assert!(work.try_recv().is_err());
        runtime.retry_failed();
        runtime.request(&equipped, true);
        assert_eq!(work.try_recv().unwrap(), visible);
    }
}
