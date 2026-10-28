//! Asynchronous browser sound-file prefetch. Loading never replays a stale hit:
//! voices still originate only from the next committed presentation event.
use std::{cell::RefCell, collections::HashSet, rc::Rc};
type Loaded = (String, Result<Vec<u8>, String>);
#[derive(Default)]
pub(super) struct PendingClips {
    pending: HashSet<String>,
    completed: Rc<RefCell<Vec<Loaded>>>,
}
impl PendingClips {
    pub(super) fn request(&mut self, key: String, url: String) {
        if !self.pending.insert(key.clone()) {
            return;
        }
        let completed = Rc::downgrade(&self.completed);
        wasm_bindgen_futures::spawn_local(async move {
            let result = super::music::fetch_browser_audio(&url, super::MAX_ENCODED_BYTES).await;
            if let Some(completed) = completed.upgrade() {
                completed.borrow_mut().push((key, result));
            }
        });
    }
    pub(super) fn drain(&mut self) -> Vec<Loaded> {
        let mut results = self.completed.borrow_mut();
        // Bounded admissions keep many simultaneously completed HTTP requests
        // from becoming another long main-thread header/IPC burst.
        let count = results.len().min(8);
        let completed: Vec<_> = results.drain(..count).collect();
        for (key, _) in &completed {
            self.pending.remove(key);
        }
        completed
    }
}
