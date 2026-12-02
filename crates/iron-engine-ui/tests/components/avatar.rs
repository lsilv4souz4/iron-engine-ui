//! Avatar (initials, icon, image) and avatar group. Stable color
//! by HCT hash of the name with readable text, sizes and shapes through tokens,
//! badge, `Image` role with name (or decorative), overlapping group with "+n"
//! chip and "n people" label, image through the asynchronous decoding of
//! `Md3Image` and rest in the matrix.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::badge::BadgeContent;
use iron_engine_ui::widgets::{initials_colors, initials_of, name_hue};
use md3_design::color::{Argb, ContrastLevel};
use md3_design::tokens::shape::ShapeCorner;

type R = Result<(), String>;

fn check(cond: bool, msg: impl Into<String>) -> R {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

fn contrast(a: Argb, b: Argb) -> f64 {
    let (ya, yb) = (a.to_xyz()[1] / 100.0, b.to_xyz()[1] / 100.0);
    (ya.max(yb) + 0.05) / (ya.min(yb) + 0.05)
}

const NAMES: [&str; 8] = [
    "Ana Souza",
    "Bruno Lima",
    "Carla Dias",
    "Davi",
    "Érica Mendes Rocha",
    "李 小龙",
    "Zé",
    "Maria da Silva",
];

#[test]
fn initials_take_first_and_last_word() -> R {
    check(initials_of("Ana Souza") == "AS", "AS")?;
    check(initials_of("Maria da Silva") == "MS", "MS")?;
    check(initials_of("Davi") == "D", "D")?;
    check(initials_of("zé") == "ZÉ", "short stays whole")?;
    check(
        initials_of("  érica   rocha ") == "ÉR",
        "accents and spaces",
    )?;
    check(initials_of("").is_empty(), "vazio")
}

#[test]
fn same_name_always_gets_the_same_color() -> R {
    for name in NAMES {
        check(name_hue(name) == name_hue(name), "stable hue")?;
        check(
            name_hue(name) == name_hue(&format!("  {}  ", name.to_uppercase())),
            "ignores case and spaces",
        )?;
        let a = Md3Avatar::initials(name);
        let b = Md3Avatar::initials(name).with_size(AvatarSize::Xl);
        let theme = ThemeManager::default();
        check(
            a.colors(&theme) == b.colors(&theme),
            "same color on another avatar",
        )?;
    }
    // Known value: the hash is part of the contract (stable across runs).
    check(name_hue("Ana Souza") == name_hue("ana souza"), "caixa")?;
    let distinct: std::collections::HashSet<u32> =
        NAMES.iter().map(|n| name_hue(n) as u32).collect();
    check(distinct.len() >= 6, "different names spread the colors")
}

#[test]
fn initials_text_is_readable_in_light_and_dark() -> R {
    for name in NAMES {
        for dark in [false, true] {
            let (bg, fg) = initials_colors(name, dark);
            let c = contrast(bg, fg);
            check(c >= 7.0, format!("{name} dark={dark}: {c:.2}"))?;
        }
    }
    // The avatar follows the theme's brightness.
    let dark = ThemeManager::new(Argb::from_rgb(103, 80, 164), true, ContrastLevel::Standard);
    let a = Md3Avatar::initials("Ana Souza");
    check(
        a.colors(&dark) == initials_colors("Ana Souza", true),
        "dark theme",
    )
}

#[test]
fn sizes_and_shapes_follow_the_tokens() -> R {
    for (size, dp) in [
        (AvatarSize::Xs, 24.0),
        (AvatarSize::Sm, 32.0),
        (AvatarSize::Md, 40.0),
        (AvatarSize::Lg, 56.0),
        (AvatarSize::Xl, 72.0),
    ] {
        let mut a = Md3Avatar::initials("Ana").with_size(size);
        let r = std_layout(&mut a, 400.0)?;
        check(r.width == dp && r.height == dp, format!("{size:?}: {r:?}"))?;
        let (prims, text) = paint(&a, r);
        check(
            prims.len() == 1 && text.len() == 1,
            "background and initials",
        )?;
        let radius = prims[0].corner_radii[0];
        check((radius - dp / 2.0).abs() < 0.01, "circle")?;
    }
    check(
        AvatarShape::Rounded.corner(AvatarSize::Md) == ShapeCorner::Medium,
        "medium rounded",
    )?;
    check(
        AvatarShape::Rounded.corner(AvatarSize::Xs) == ShapeCorner::Small,
        "small rounded",
    )?;
    let mut a = Md3Avatar::initials("Ana").with_shape(AvatarShape::Rounded);
    let r = std_layout(&mut a, 400.0)?;
    let (prims, _) = paint(&a, r);
    check((prims[0].corner_radii[0] - 12.0).abs() < 0.01, "12 dp")
}

#[test]
fn icon_avatar_paints_an_icon_in_secondary_container() -> R {
    let mut a = Md3Avatar::new(AvatarContent::Icon(
        "M12 12c2.2 0 4-1.8 4-4s-1.8-4-4-4-4 1.8-4 4 1.8 4 4 4z",
    ))
    .with_label("Guest");
    let r = std_layout(&mut a, 400.0)?;
    let (_, text) = paint(&a, r);
    check(text.len() == 1, "one icon")?;
    let theme = ThemeManager::default();
    let s = theme.scheme();
    check(
        a.colors(&theme) == (s.secondary_container, s.on_secondary_container),
        "secondary roles",
    )
}

#[test]
fn accessibility_image_named_or_decorative_and_badge() -> R {
    let mut a = Md3Avatar::initials("Ana Souza").with_badge(BadgeContent::Count(3));
    let r = std_layout(&mut a, 400.0)?;
    let q = A11yQuery::of_widget(&a, r);
    let node = q.by_label("Ana Souza").ok_or("no node")?;
    check(node.role == AccessibilityRole::Image, "Image role")?;
    check(
        node.description.as_deref() == Some("3"),
        "badge in the description",
    )?;
    check(a.badge_rect(r).is_some(), "badge painted")?;

    let mut d = Md3Avatar::initials("Ana Souza").decorative();
    let r = std_layout(&mut d, 400.0)?;
    check(d.accessibility_node(r).is_none(), "decorative without node")?;

    let mut dot = Md3Avatar::initials("Bruno").with_badge(BadgeContent::Dot);
    let r = std_layout(&mut dot, 400.0)?;
    let node = dot.accessibility_node(r).ok_or("no node")?;
    check(node.description.as_deref() == Some("New"), "dot = New")
}

fn people(n: usize) -> Vec<Md3Avatar> {
    (0..n)
        .map(|i| Md3Avatar::initials(NAMES[i % NAMES.len()]))
        .collect()
}

#[test]
fn group_overlaps_and_shows_a_plus_n_chip() -> R {
    let group = Md3AvatarGroup::new(people(6)).with_max(3);
    check(group.visible_count() == 3, "three visible")?;
    check(group.counter_text().as_deref() == Some("+3"), "+3")?;
    check(group.group_label() == "6 people", "label")?;
    let ids: Vec<_> = group.children().iter().map(|c| c.id()).collect();
    check(ids.len() == 4, "three avatars and the chip")?;
    let mut root: Box<dyn Widget> = Box::new(group);
    let frame = Frame::draw(&mut root, 400.0, 200.0);
    let rects: Vec<LayoutRect> = ids
        .iter()
        .map(|id| frame.boxes.get(id).copied().ok_or("no box"))
        .collect::<Result<_, _>>()?;
    for pair in rects.windows(2) {
        let step = pair[1].x - pair[0].x;
        check(
            (step - 30.0).abs() < 0.01,
            format!("25 % overlap: step {step}"),
        )?;
    }
    check(
        frame.text.iter().any(|t| t.text.as_str() == "+3"),
        "chip painted",
    )?;
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let groups = q.by_role(AccessibilityRole::Group);
    check(
        groups
            .iter()
            .any(|g| g.label.as_deref() == Some("6 people")),
        "Group \"6 pessoas\"",
    )?;
    check(
        q.by_role(AccessibilityRole::Image).len() == 3,
        "the chip is not a person",
    )?;

    let all = Md3AvatarGroup::new(people(2)).with_max(5);
    check(
        all.counter_text().is_none() && all.visible_count() == 2,
        "no chip",
    )?;
    let one = Md3AvatarGroup::new(people(1));
    check(one.group_label() == "1 person", "singular")
}

#[test]
fn avatar_and_group_are_idle_across_the_matrix() -> R {
    for case in matrix() {
        let mut a = Md3Avatar::initials("Ana Souza").with_badge(BadgeContent::Count(5));
        let r = layout(&mut a, 360.0, case.metrics)?;
        assert_idle(&mut a, r).map_err(|e| format!("avatar {case:?}: {e}"))?;
        let mut g = Md3AvatarGroup::new(people(5)).with_max(3);
        let r = layout(&mut g, 360.0, case.metrics)?;
        assert_idle(&mut g, r).map_err(|e| format!("group {case:?}: {e}"))?;
    }
    Ok(())
}

#[cfg(feature = "image-png")]
#[test]
fn image_avatar_decodes_in_the_background_with_initials_placeholder() -> R {
    use iron_engine_ui::image::encode_png_rgba;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let rgba: Vec<u8> = (0..300 * 300)
        .flat_map(|i| [i as u8, 90, 200, 255])
        .collect();
    let png = encode_png_rgba(300, 300, &rgba).map_err(|e| e.to_string())?;
    let mut a = Md3Avatar::new(AvatarContent::Image(ImageSource::png(png)))
        .with_size(AvatarSize::Lg)
        .with_label("Carla Dias");
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    a.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    let mut root: Box<dyn Widget> = Box::new(a);
    let frame = Frame::draw(&mut root, 400.0, 200.0);
    check(
        frame.text.iter().any(|t| t.text.as_str() == "CD"),
        "initials while loading",
    )?;
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    check(
        q.by_role(AccessibilityRole::Image).len() == 1,
        "one node (the inner image is decorative)",
    )?;
    let mut done = false;
    for _ in 0..5000 {
        if wakes.load(Ordering::SeqCst) > 0 {
            done = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    check(done, "awake when done")?;
    check(
        root.tick(FRAME),
        "the tick after the wake-up adopts the image",
    )?;
    let avatar = root
        .as_any()
        .downcast_ref::<Md3Avatar>()
        .ok_or("not an avatar")?;
    let image = avatar.image().ok_or("no image")?;
    check(image.texture().is_some(), "texture ready")?;
    check(!root.tick(FRAME), "then, rest")
}
