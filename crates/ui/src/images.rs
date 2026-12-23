//! Decoded images, with a limit. GPUI keeps every image it has drawn unless told otherwise.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource, Window};

/// Drops the images unused for longest once they take up more than `limit` bytes.
pub struct RecentImages {
    limit: usize,
    items: HashMap<u64, (ImageCacheItem, Instant)>,
}

/// Images drawn this recently are on screen, or just about to be again.
const IN_USE: Duration = Duration::from_secs(1);

impl RecentImages {
    pub fn new(limit: usize) -> Self {
        Self { limit, items: HashMap::new() }
    }

    fn make_room(&mut self, window: &mut Window, cx: &mut App) {
        let mut total: usize = self.items.values().map(|(i, _)| bytes(i)).sum();
        if total <= self.limit {
            return;
        }
        let mut old: Vec<_> = self
            .items
            .iter()
            .filter(|(_, (_, used))| used.elapsed() > IN_USE)
            .map(|(k, (_, used))| (*used, *k))
            .collect();
        old.sort_unstable();
        for (_, key) in old {
            if total <= self.limit {
                break;
            }
            let Some((item, _)) = self.items.remove(&key) else { continue };
            total -= bytes(&item);
            if let Some(Ok(image)) = item.get() {
                cx.drop_image(image, Some(window));
            }
        }
    }
}

fn bytes(item: &ImageCacheItem) -> usize {
    let Some(Ok(image)) = item.get() else { return 0 };
    (0..image.frame_count()).map(|f| image.size(f)).map(|s| s.width.0 as usize * s.height.0 as usize * 4).sum()
}

impl ImageCache for RecentImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let mut hasher = DefaultHasher::new();
        resource.hash(&mut hasher);
        let key = hasher.finish();
        if !self.items.contains_key(&key) {
            self.make_room(window, cx);
            self.items.insert(key, (ImageCacheItem::new(resource, cx), Instant::now()));
        }
        let (item, used) = self.items.get_mut(&key)?;
        *used = Instant::now();
        item.use_image(window)
    }
}
