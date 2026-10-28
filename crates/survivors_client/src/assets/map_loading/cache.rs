//! Region assets are immutable after decoding. Reuse the Arc itself so published
//! prefab leases survive A -> B -> A; never cache a simulation or active effects.
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};
use survivors_core::RegionId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SourceKey {
    fingerprint: String,
    data: PathBuf,
}
impl SourceKey {
    pub fn new(fingerprint: &str, data: &Path) -> Self {
        Self {
            fingerprint: fingerprint.into(),
            data: data.into(),
        }
    }
    pub fn matches(&self, fingerprint: &str, data: &Path) -> bool {
        self.fingerprint == fingerprint && self.data == data
    }
}
struct Entry<T> {
    source: SourceKey,
    value: Arc<T>,
}
pub(super) struct RegionCache<T> {
    entries: BTreeMap<u8, Entry<T>>,
    order: VecDeque<u8>,
}
impl<T> Default for RegionCache<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }
}
impl<T> RegionCache<T> {
    pub fn insert(&mut self, region: RegionId, source: &SourceKey, value: Arc<T>) {
        let key = region.raw();
        self.entries.insert(
            key,
            Entry {
                source: source.clone(),
                value,
            },
        );
        self.touch(key);
        while self.order.len() > 2 {
            if let Some(old) = self.order.pop_front() {
                self.entries.remove(&old);
            }
        }
    }
    pub fn get(&mut self, region: RegionId, source: &SourceKey) -> Option<Arc<T>> {
        let key = region.raw();
        let entry = self.entries.get(&key)?;
        if &entry.source != source {
            self.entries.remove(&key);
            self.order.retain(|value| *value != key);
            return None;
        }
        let value = entry.value.clone();
        self.touch(key);
        Some(value)
    }
    fn touch(&mut self, key: u8) {
        self.order.retain(|old| *old != key);
        self.order.push_back(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(fingerprint: &str) -> SourceKey {
        SourceKey::new(fingerprint, Path::new("/assets/v1/data"))
    }
    struct RegionAssets {
        cpu: Vec<u8>,
        gpu_lease: Arc<()>,
    }
    #[test]
    fn returning_to_a_map_reuses_the_exact_cpu_and_gpu_owner() {
        let lease = Arc::new(());
        let a = Arc::new(RegionAssets {
            cpu: vec![1, 7, 9],
            gpu_lease: lease.clone(),
        });
        let b = Arc::new(RegionAssets {
            cpu: vec![2],
            gpu_lease: Arc::new(()),
        });
        let mut cache = RegionCache::default();
        cache.insert(RegionId::Elwynn, &key("bundle-a"), a.clone());
        cache.insert(RegionId::Duskwood, &key("bundle-a"), b);
        let hit = cache.get(RegionId::Elwynn, &key("bundle-a")).unwrap();
        assert!(Arc::ptr_eq(&a, &hit));
        assert!(Arc::ptr_eq(&hit.gpu_lease, &lease));
        assert_eq!(hit.cpu.as_ptr(), a.cpu.as_ptr());
        drop(a);
        assert_eq!(
            Arc::strong_count(&lease),
            2,
            "cached assets retain their GPU lease"
        );
    }
    #[test]
    fn changed_bundle_invalidates_the_entry_without_dropping_a_live_world() {
        let active = Arc::new(23);
        let mut cache = RegionCache::default();
        cache.insert(RegionId::Elwynn, &key("old-bundle"), active.clone());
        assert!(cache.get(RegionId::Elwynn, &key("new-bundle")).is_none());
        assert!(cache.get(RegionId::Elwynn, &key("old-bundle")).is_none());
        assert_eq!(*active, 23);
        assert_eq!(Arc::strong_count(&active), 1);
    }
    #[test]
    fn least_recent_region_is_evicted_but_not_a_live_scene() {
        let mut cache = RegionCache::default();
        let a = Arc::new(1);
        let b = Arc::new(2);
        cache.insert(RegionId::Elwynn, &key("bundle"), a.clone());
        cache.insert(RegionId::Duskwood, &key("bundle"), b.clone());
        cache.get(RegionId::Elwynn, &key("bundle")).unwrap();
        let third = RegionId::ALL
            .into_iter()
            .find(|v| *v != RegionId::Elwynn && *v != RegionId::Duskwood)
            .unwrap();
        cache.insert(third, &key("bundle"), Arc::new(3));
        assert!(cache.get(RegionId::Duskwood, &key("bundle")).is_none());
        assert!(Arc::ptr_eq(
            &cache.get(RegionId::Elwynn, &key("bundle")).unwrap(),
            &a
        ));
        assert_eq!(*b, 2);
        assert_eq!(Arc::strong_count(&b), 1);
    }
    #[test]
    fn moving_the_same_bundle_to_another_endpoint_invalidates_old_source_handles() {
        let mut cache = RegionCache::default();
        cache.insert(RegionId::Elwynn, &key("bundle"), Arc::new(7));
        let relocated = SourceKey::new("bundle", Path::new("/assets/v2/data"));
        assert!(cache.get(RegionId::Elwynn, &relocated).is_none());
        assert!(cache.get(RegionId::Elwynn, &key("bundle")).is_none());
    }
}
