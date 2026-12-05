use futures_util::future::Shared;
use futures_util::FutureExt;
use gpui::{
    App, AppContext, Asset, AssetLogger, Entity, ImageAssetLoader, ImageCache, ImageCacheError,
    RenderImage, Resource, Task, Window,
};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

enum CachedSlot {
    Loading(Shared<Task<Result<Arc<RenderImage>, ImageCacheError>>>),
    Loaded(Result<Arc<RenderImage>, ImageCacheError>),
}

impl CachedSlot {
    fn poll_ready(&mut self) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        match self {
            CachedSlot::Loading(task) => {
                let res = task.now_or_never()?;
                *self = CachedSlot::Loaded(res.clone());
                Some(res)
            }
            CachedSlot::Loaded(res) => Some(res.clone()),
        }
    }
}

/// Bounded LRU GPU texture cache so scrolling thousands of tracks never bloats RAM/VRAM.
/// Evicts the least-recently-used GPU texture via `cx.drop_image` once `capacity` is exceeded.
pub struct BoundedLruImageCache {
    capacity: usize,
    map: HashMap<u64, CachedSlot>,
    order: VecDeque<u64>,
}

impl BoundedLruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self {
            capacity: capacity.max(16),
            map: HashMap::new(),
            order: VecDeque::new(),
        });
        cx.observe_release(&entity, |cache, cx| {
            for (_, mut slot) in std::mem::take(&mut cache.map) {
                if let Some(Ok(image)) = slot.poll_ready() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        entity
    }

    fn touch(&mut self, key: u64) {
        if let Some(pos) = self.order.iter().position(|&k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }

    fn evict_if_needed(&mut self, window: &mut Window, cx: &mut App) {
        while self.map.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(mut slot) = self.map.remove(&oldest) {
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

        let fut = AssetLogger::<ImageAssetLoader>::load(resource.clone(), cx);
        let task = cx.background_executor().spawn(fut).shared();
        self.map.insert(key, CachedSlot::Loading(task.clone()));
        self.order.push_back(key);

        let entity = window.current_view();
        window
            .spawn(cx, async move |cx| {
                let _ = task.await;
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
