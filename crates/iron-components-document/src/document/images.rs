//! Images of the `![alt](source)` blocks in `Md3DocumentEditor`, through the
//! same resolution function as `Md3Markdown` ([`ImageResolver`]) and at the same
//! size. The image sits above the alternative text, which remains editable
//! as a caption; without resolution (or without a resolver) the block is just text.
//!
//! [`ImageResolver`]: crate::rich_text::ImageResolver

use super::*;
use iron_controls::image::ImageSource;

/// Space between the image and the caption.
pub(super) const IMAGE_GAP: f32 = 8.0;

impl Md3DocumentEditor {
    /// Function that turns an image's source into pixels (the
    /// same as [`Md3Markdown::with_image_resolver`]). Resolved image blocks
    /// show the image above the alternative text.
    ///
    /// [`Md3Markdown::with_image_resolver`]: crate::rich_text::Md3Markdown::with_image_resolver
    pub fn with_image_resolver(
        mut self,
        resolver: impl Fn(&str) -> Option<ImageSource> + 'static,
    ) -> Self {
        self.resolver = Some(Rc::new(resolver));
        self.images.borrow_mut().clear();
        self.reset_cache();
        self
    }

    /// Size of the image of block `index` (resolved and stored the first
    /// time), limited to the width `width`.
    pub(super) fn image_size(&self, index: usize, width: f32) -> Option<(f32, f32)> {
        let block = self.model.block(index)?;
        let src = block.image_src()?;
        let resolver = self.resolver.as_ref()?;
        let found = self
            .images
            .borrow()
            .get(src)
            .map(|entry| entry.as_ref().map(|(_, size)| *size));
        let (w, h) = match found {
            Some(size) => size?,
            None => {
                // Once per source, with or without an image.
                let entry = resolver(src).map(|source| {
                    let (mut image, size) = crate::rich_text::markdown_image(block, source);
                    if let Some(wake) = &self.wake {
                        image.set_wakeup_notifier(wake.clone());
                    }
                    (image, size)
                });
                let size = entry.as_ref().map(|(_, size)| *size);
                self.images.borrow_mut().insert(src.to_owned(), entry);
                size?
            }
        };
        let scale = (width / w.max(1.0)).min(1.0);
        Some((w * scale, h * scale))
    }

    /// Paints the image of block `index` with top at `y` (the loading
    /// marker until the texture arrives) and stores the rectangle for the
    /// texture of `ordered_paint`.
    pub(super) fn paint_image(
        &self,
        index: usize,
        x: f32,
        y: f32,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(src) = self.model.block(index).and_then(Block::image_src) else {
            return;
        };
        let width = self.cache.borrow().width;
        let Some((w, h)) = self.image_size(index, width) else {
            return;
        };
        let rect = LayoutRect::new(x, y, w, h);
        if let Some(Some((image, _))) = self.images.borrow().get(src) {
            image.render(rect, clip, theme, out);
        }
        self.painted_images
            .borrow_mut()
            .push((src.to_owned(), rect));
    }
}
