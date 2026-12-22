//! The visual profiles on the list, empty state, skeleton, loading
//! indicator and image preview: each takes its sizes from the theme, follows
//! a change of profile on a mounted instance and paints the first picture
//! again when the built-in profile comes back.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "support/state_contract.rs"]
mod state_contract;

use iron_controls::empty_state::Md3EmptyState;
use iron_controls::image::{ImageSource, Md3Image};
use iron_controls::list::{ListItem, ListLeading, Md3List};
use iron_controls::loading_indicator::Md3LoadingIndicator;
use iron_controls::skeleton::Md3Skeleton;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::paint_overlay;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

type Make = fn() -> Box<dyn Widget>;

fn list() -> Md3List {
    Md3List::new(
        "Messages",
        vec![
            ListItem::new("One line").with_leading(ListLeading::Avatar("A".to_owned())),
            ListItem::new("Two lines")
                .with_supporting("Supporting text")
                .with_leading(ListLeading::Avatar("B".to_owned())),
            ListItem::new("Three lines")
                .with_overline("Overline")
                .with_supporting("Supporting text")
                .with_leading(ListLeading::Avatar("C".to_owned())),
        ],
    )
}

fn image_with_preview() -> Md3Image {
    let mut image =
        Md3Image::new(ImageSource::rgba(4, 4, vec![200u8; 4 * 4 * 4])).with_preview(true);
    image.open_preview();
    image
}

const ALL: [(&str, Make); 8] = [
    ("list", || Box::new(list())),
    ("empty state", || {
        Box::new(
            Md3EmptyState::new("Nothing here")
                .with_text("Create the first item.")
                .with_primary_action("Create", || {})
                .with_secondary_action("Import", || {}),
        )
    }),
    ("skeleton text", || {
        Box::new(Md3Skeleton::text(3).with_animation(false))
    }),
    ("skeleton list item", || {
        Box::new(Md3Skeleton::list_item().with_animation(false))
    }),
    ("loading", || {
        Box::new(Md3LoadingIndicator::determinate("Loading", 0.5))
    }),
    ("image", || {
        Box::new(Md3Image::new(ImageSource::rgba(
            4,
            4,
            vec![200u8; 4 * 4 * 4],
        )))
    }),
    ("image preview", || Box::new(image_with_preview())),
    ("loading at zero", || {
        Box::new(Md3LoadingIndicator::determinate("Loading", 0.0))
    }),
];

/// The view the overlay pass paints into.
fn view() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 800.0, 600.0)
}

/// Lays `root` out under `theme`. An image decodes in the background, so the
/// pictures wait until it has been adopted: they differ only by theme.
fn staged(name: &str, root: Box<dyn Widget>, theme: &ThemeManager) -> Stage {
    let stage = Stage::boxed(root, theme);
    if name.starts_with("image") {
        for _ in 0..4 {
            let _ = stage.paint_all(theme);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    stage
}

/// Box and primitives of `make()` laid out for the first time with `theme`.
fn fresh(
    name: &str,
    make: Make,
    theme: &ThemeManager,
) -> (
    LayoutRect,
    Vec<GpuPrimitiveInstance>,
    Vec<GpuPrimitiveInstance>,
) {
    let stage = staged(name, make(), theme);
    let overlay = paint_overlay(&*stage.root, view(), theme);
    (stage.rect, stage.paint_all(theme), overlay)
}

fn same_bounds(a: &[GpuPrimitiveInstance], b: &[GpuPrimitiveInstance], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (x, y) in a.iter().zip(b) {
        assert_eq!(x.bounds, y.bounds, "{what}");
    }
}

#[test]
fn a_mounted_component_follows_the_profile_and_comes_back() {
    let first = theme_of(ProfileKind::Md3Default);
    for (name, make) in ALL {
        let stage = staged(name, make(), &first);
        let (rect, picture) = (stage.rect, stage.paint_all(&first));
        let overlay = paint_overlay(&*stage.root, view(), &first);
        let mut root = stage.root;
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            let stage = staged(name, root, &theme);
            let (new_rect, born, born_overlay) = fresh(name, make, &theme);
            assert_eq!(stage.rect, new_rect, "{name} in {kind:?}");
            let what = format!("{name} in {kind:?}");
            same_bounds(&stage.paint_all(&theme), &born, &what);
            let overlay_now = paint_overlay(&*stage.root, view(), &theme);
            same_bounds(&overlay_now, &born_overlay, &format!("{what} (overlay)"));
            root = stage.root;
        }
        let back = staged(name, root, &first);
        assert_eq!(back.rect, rect, "{name}");
        assert_eq!(back.paint_all(&first), picture, "{name}");
        assert_eq!(
            paint_overlay(&*back.root, view(), &first),
            overlay,
            "{name}"
        );
    }
}

#[test]
fn the_profiles_change_the_sizes_of_the_content_components() {
    let default = theme_of(ProfileKind::Md3Default);
    let differs = |make: Make| {
        ProfileKind::FACTORY
            .iter()
            .any(|kind| fresh("", make, &theme_of(*kind)).0 != fresh("", make, &default).0)
    };
    for (name, make) in ALL.iter().take(5) {
        // The empty state and the plain loading box may keep one size in
        // every profile; the others must move.
        if matches!(*name, "skeleton text" | "skeleton list item" | "list") {
            assert!(differs(*make), "{name} follows the profile");
        }
    }
}

#[test]
fn the_skeleton_takes_its_height_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let s = theme.component_metrics().skeleton;
        let text = Stage::new(Md3Skeleton::text(3).with_animation(false), &theme);
        assert_eq!(
            text.rect.height,
            3.0 * s.line + 2.0 * s.line_gap,
            "{kind:?}"
        );
        let item = Stage::new(Md3Skeleton::list_item().with_animation(false), &theme);
        assert_eq!(item.rect.height, s.list_item, "{kind:?}");
    }
}

#[test]
fn the_loading_indicator_takes_its_side_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let side = theme.component_metrics().loading.container;
        let stage = Stage::new(Md3LoadingIndicator::determinate("Loading", 0.5), &theme);
        assert_eq!(stage.rect.width, side, "{kind:?}");
        assert_eq!(stage.rect.height, side, "{kind:?}");
    }
}

#[test]
fn a_list_row_takes_its_height_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let l = theme.component_metrics().list_item;
        let one = Stage::new(Md3List::new("One", vec![ListItem::new("Headline")]), &theme);
        // A row grows with the text scale when its text needs more room.
        assert!(one.rect.height >= l.one_line, "{kind:?}");
        if kind == ProfileKind::Md3Default {
            assert_eq!(one.rect.height, l.one_line, "{kind:?}");
        }
        let two = Stage::new(
            Md3List::new(
                "Two",
                vec![ListItem::new("Headline").with_supporting("Supporting")],
            ),
            &theme,
        );
        assert!(two.rect.height >= l.two_line, "{kind:?}");
        if kind == ProfileKind::Md3Default {
            assert_eq!(two.rect.height, l.two_line, "{kind:?}");
        }
    }
}

#[test]
fn the_image_preview_close_button_takes_its_size_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let size = theme.component_metrics().image_preview.close;
        let stage = staged("image preview", Box::new(image_with_preview()), &theme);
        let overlay = paint_overlay(&*stage.root, view(), &theme);
        assert!(
            overlay
                .iter()
                .any(|p| p.bounds[2] == size && p.bounds[3] == size),
            "{kind:?}: no close button of {size} dp in the overlay"
        );
    }
}
