//! "Media" page: raster image and texture, meter group and timeline, and
//! avatars, composed from the media demos.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::demos::media::avatars::avatar_demo;
use crate::demos::media::image::image_demo;
use crate::demos::media::meters_timeline::meters_timeline_demo;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, section, Playground};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::Md3Deferred;

pub const PAGE: Page = Page::new("media_r9",build_media_r9_demo,GallerySection::Components,"Media and icons","Images, avatars and timeline","PNG and BMP images decoded off the UI thread, with preview, zoom and avatars.","let photo = Md3Image::new(ImageSource::png(bytes)).with_alt(\"Photo\").with_preview(true);\nlet meters = Md3MeterGroup::new(vec![Meter::new(\"Docs\", 42.0)]);\nlet avatars = Md3AvatarGroup::new(vec![Md3Avatar::initials(\"Anna Smith\")]).with_max(4);").with_playground(build_media_playground);

/// Media components chosen by the playground.
const MEDIA_COMPONENTS: [&str; 3] = ["Image and texture", "Meters and timeline", "Avatars"];

/// Playground: one media component at a time.
pub fn build_media_playground() -> Box<dyn Widget> {
    let which = Signal::new(0usize);
    let key = move || which.try_get().unwrap_or(0);
    Playground::new(key, |&which| match which {
        1 => meters_timeline_demo(),
        2 => avatar_demo(),
        _ => image_demo(),
    })
    .select(
        tr("Component"),
        &[
            tr(MEDIA_COMPONENTS[0]),
            tr(MEDIA_COMPONENTS[1]),
            tr(MEDIA_COMPONENTS[2]),
        ],
        which,
    )
    .code(move || {
        let text = match key() {
            1 => "let meters = Md3MeterGroup::new(vec![Meter::new(\"Docs\", 42.0)]);",
            2 => "let avatars = Md3AvatarGroup::new(vec![Md3Avatar::initials(\"Anna Smith\")]).with_max(4);",
            _ => "let photo = Md3Image::new(ImageSource::png(bytes)).with_alt(\"Photo\").with_preview(true);",
        };
        text.to_string()
    })
    .build()
}

/// A column with images, meters, timeline and avatars.
pub fn build_media_r9_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(
        tr("Media: PNG/BMP images decoded off the UI thread, application texture, meters, timeline and avatars."),
    ));

    col.add_child(section(tr("Image and texture"), "", boxed(image_demo())));

    col.add_child(section(
        tr("Meter group and timeline"),
        "",
        boxed(meters_timeline_demo()),
    ));

    // Below the fold on first visit: mounted when it scrolls into view, one
    // heavy block per frame.
    col.add_child(section(
        tr("Avatars"),
        "",
        Md3Deferred::new(|| Box::new(boxed(avatar_demo())) as Box<dyn Widget>)
            .with_placeholder_height(360.0)
            .with_staggered(true),
    ));

    Box::new(col)
}

/// Content box of a section: an already built widget inside a column.
fn boxed(child: Box<dyn Widget>) -> FlexContainer {
    let mut body = column(0.0);
    body.add_child_box(child);
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_media_builds_every_component() -> Result<(), String> {
        for which in 0..MEDIA_COMPONENTS.len() {
            let mut root = match which {
                1 => meters_timeline_demo(),
                2 => avatar_demo(),
                _ => image_demo(),
            };
            let mut f = Frame::default();
            f.draw(&mut root);
            assert!(!f.boxes.is_empty(), "component {which} did not mount");
        }
        let mut root = build_media_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(!f.boxes.is_empty());
        Ok(())
    }
}
