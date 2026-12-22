use futures_util::future::Shared;
use futures_util::FutureExt;
use gpui::{
    App, AppContext, Asset, AssetLogger, Entity, ImageAssetLoader, ImageCache, ImageCacheError,
    RenderImage, Resource, Task, Window,
};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

enum SlotState {
    Loading(Shared<Task<Result<Arc<RenderImage>, ImageCacheError>>>),
    Loaded(Result<Arc<RenderImage>, ImageCacheError>),
}

struct CachedSlot {
    state: SlotState,
    last_used: u64,
    alive: Arc<AtomicBool>,
}

impl CachedSlot {
    fn poll_ready(&mut self) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        match &mut self.state {
            SlotState::Loading(task) => {
                let res = task.now_or_never()?;
                self.state = SlotState::Loaded(res.clone());
                Some(res)
            }
            SlotState::Loaded(res) => Some(res.clone()),
        }
    }
}

/// Bounded O(1) LRU GPU texture cache so scrolling thousands of tracks never bloats RAM/VRAM.
/// Evicts the least-recently-used GPU texture via `cx.drop_image` once `capacity` is exceeded,
/// including in-flight `Loading` slots that finish after eviction.
pub struct BoundedLruImageCache {
    capacity: usize,
    seq: u64,
    map: HashMap<u64, CachedSlot>,
    order: VecDeque<(u64, u64)>,
}

impl BoundedLruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self {
            capacity: capacity.max(16),
            seq: 0,
            map: HashMap::new(),
            order: VecDeque::new(),
        });
        cx.observe_release(&entity, |cache, cx| {
            for (_, mut slot) in std::mem::take(&mut cache.map) {
                slot.alive.store(false, Ordering::Relaxed);
                if let Some(Ok(image)) = slot.poll_ready() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        entity
    }

    fn touch(&mut self, key: u64) {
        self.seq = self.seq.wrapping_add(1);
        let stamp = self.seq;
        if let Some(slot) = self.map.get_mut(&key) {
            slot.last_used = stamp;
            self.order.push_back((key, stamp));
        }
        if self.order.len() > self.capacity.saturating_mul(4) {
            self.order
                .retain(|(k, s)| self.map.get(k).map(|slot| slot.last_used == *s).unwrap_or(false));
        }
    }

    fn evict_if_needed(&mut self, window: &mut Window, cx: &mut App) {
        while self.map.len() >= self.capacity {
            let Some((oldest_key, stamp)) = self.order.pop_front() else {
                break;
            };
            let is_current = self
                .map
                .get(&oldest_key)
                .map(|slot| slot.last_used == stamp)
                .unwrap_or(false);
            if !is_current {
                continue;
            }
            if let Some(mut slot) = self.map.remove(&oldest_key) {
                slot.alive.store(false, Ordering::Relaxed);
                if let Some(Ok(image)) = slot.poll_ready() {
                    cx.drop_image(image, Some(window));
                }
            }
        }
    }
}

impl ImageCache for BoundedLruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let key = hash_resource(resource);

        if self.map.contains_key(&key) {
            self.touch(key);
            return self.map.get_mut(&key).and_then(CachedSlot::poll_ready);
        }

        self.evict_if_needed(window, cx);

        self.seq = self.seq.wrapping_add(1);
        let stamp = self.seq;
        let alive = Arc::new(AtomicBool::new(true));
        let fut = AssetLogger::<ImageAssetLoader>::load(resource.clone(), cx);
        let task = cx.background_executor().spawn(fut).shared();
        self.map.insert(
            key,
            CachedSlot {
                state: SlotState::Loading(task.clone()),
                last_used: stamp,
                alive: alive.clone(),
            },
        );
        self.order.push_back((key, stamp));

        let entity = window.current_view();
        window
            .spawn(cx, async move |cx| {
                let res = task.await;
                if !alive.load(Ordering::Relaxed) {
                    if let Ok(image) = res {
                        let _ = cx.update(|_, cx| {
                            cx.drop_image(image, None);
                        });
                    }
                    return;
                }
                cx.on_next_frame(move |_, cx| {
                    cx.notify(entity);
                });
            })
            .detach();

        None
    }
}

fn hash_resource(r: &Resource) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    r.hash(&mut h);
    h.finish()
}
