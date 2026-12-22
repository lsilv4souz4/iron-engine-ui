//! The visual profiles on the charts: each takes its sizes from the theme,
//! follows a change of profile on a mounted instance and paints the first
//! picture again when the built-in profile comes back.
//!
//! The plot area is a raster whose texture primitive is as large as the plot,
//! so comparing the primitives' bounds also compares the plot rectangle; the
//! frame sizes that do not show in a primitive (title, legend, swatch) are
//! compared through the computed geometry in the exact-size tests.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_charts::{
    Md3Chart, Md3Funnel, Md3Plot, Md3Radar, Md3Sankey, Md3Sparkline, Radar, SankeyLink, Series,
    Sparkline,
};
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

type Make = fn() -> Box<dyn Widget>;

fn two_series() -> Vec<Series> {
    vec![
        Series::new(
            "North",
            vec![(0.0, 1.0), (1.0, 3.0), (2.0, 2.0), (3.0, 5.0)],
        ),
        Series::new(
            "South",
            vec![(0.0, 2.0), (1.0, 1.0), (2.0, 4.0), (3.0, 3.0)],
        ),
    ]
}

fn radar() -> Md3Radar {
    Md3Plot::new(Radar::new(
        vec![
            "Speed".into(),
            "Power".into(),
            "Range".into(),
            "Cost".into(),
        ],
        vec![
            Series::new("A", vec![(0.0, 3.0), (1.0, 4.0), (2.0, 2.0), (3.0, 5.0)]),
            Series::new("B", vec![(0.0, 2.0), (1.0, 5.0), (2.0, 3.0), (3.0, 1.0)]),
        ],
    ))
    .with_title("Compare")
    .with_legend(true)
}

const ALL: [(&str, Make); 7] = [
    ("line chart", || {
        Box::new(
            Md3Chart::line(two_series())
                .with_title("Sales")
                .with_legend(true),
        )
    }),
    ("bar chart", || {
        Box::new(
            Md3Chart::bar(vec!["Q1".into(), "Q2".into(), "Q3".into()], {
                vec![
                    Series::new("A", vec![(0.0, 2.0), (1.0, 3.0), (2.0, 1.0)]),
                    Series::new("B", vec![(0.0, 1.0), (1.0, 2.0), (2.0, 4.0)]),
                ]
            })
            .with_title("Quarters")
            .with_legend(true),
        )
    }),
    ("bubble chart", || {
        Box::new(
            Md3Chart::bubble(
                vec![
                    Series::new("Cities", vec![(1.0, 2.0), (2.0, 3.5), (3.0, 1.0)]),
                    Series::new("Towns", vec![(2.0, 1.0), (3.5, 3.0), (4.0, 4.0)]),
                ],
                vec![vec![10.0, 40.0, 25.0], vec![80.0, 5.0, 30.0]],
            )
            .with_legend(true),
        )
    }),
    ("plot with legend", || Box::new(radar())),
    ("funnel", || {
        Box::new(Md3Funnel::funnel(vec![
            ("Visits".into(), 1000.0),
            ("Signups".into(), 400.0),
            ("Trials".into(), 150.0),
            ("Paid".into(), 60.0),
        ]))
    }),
    ("sankey", || {
        Box::new(Md3Sankey::sankey(
            vec!["A".into(), "B".into(), "C".into(), "D".into()],
            vec![
                SankeyLink::new(0, 2, 5.0),
                SankeyLink::new(0, 3, 3.0),
                SankeyLink::new(1, 2, 2.0),
                SankeyLink::new(1, 3, 4.0),
            ],
        ))
    }),
    ("sparkline", || {
        Box::new(Md3Sparkline::new(Sparkline::new(
            "Trend",
            vec![1.0, 3.0, 2.0, 5.0, 4.0, 6.0],
        )))
    }),
];

/// The commands of one host frame, as text: primitives, texts and the plot
/// raster in paint order (the raster is not a primitive of `paint_all`).
fn ordered(widget: &dyn Widget, rect: LayoutRect, theme: &ThemeManager) -> String {
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    widget.render(rect, rect, theme, &mut prims);
    widget.render_text(rect, rect, theme, &mut text);
    let mut out = Vec::new();
    widget.ordered_paint(rect, rect, theme, &prims, &text, false, &mut out);
    // Texture handles and generations are per instance; the rest is compared.
    let mut text = format!("{out:?}");
    for key in ["TextureHandle(", "generation: "] {
        let mut clean = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find(key) {
            let (head, tail) = rest.split_at(at + key.len());
            clean.push_str(head);
            rest = tail.trim_start_matches(|c: char| c.is_ascii_digit());
        }
        clean.push_str(rest);
        text = clean;
    }
    text
}

/// Box and primitives of `make()` laid out for the first time with `theme`.
fn fresh(make: Make, theme: &ThemeManager) -> (LayoutRect, Vec<GpuPrimitiveInstance>) {
    let stage = Stage::boxed(make(), theme);
    (stage.rect, stage.paint_all(theme))
}

#[test]
fn a_mounted_chart_follows_the_profile_and_comes_back() {
    let first = theme_of(ProfileKind::Md3Default);
    for (name, make) in ALL {
        let stage = Stage::boxed(make(), &first);
        let (rect, picture) = (stage.rect, stage.paint_all(&first));
        let first_commands = ordered(&*stage.root, stage.rect, &first);
        let mut root = stage.root;
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            let stage = Stage::boxed(root, &theme);
            let (new_rect, born) = fresh(make, &theme);
            assert_eq!(stage.rect, new_rect, "{name} in {kind:?}");
            let born_stage = Stage::boxed(make(), &theme);
            assert!(!ordered(&*born_stage.root, born_stage.rect, &theme).is_empty());
            let (l, r) = (
                ordered(&*stage.root, stage.rect, &theme),
                ordered(&*born_stage.root, born_stage.rect, &theme),
            );
            if l != r {
                let i = l
                    .chars()
                    .zip(r.chars())
                    .position(|(a, b)| a != b)
                    .unwrap_or(0);
                panic!(
                    "{name} {kind:?} differ at {i}: {} | {}",
                    &l[i.saturating_sub(150)..(i + 100).min(l.len())],
                    &r[i.saturating_sub(150)..(i + 100).min(r.len())]
                );
            }
            let prims = stage.paint_all(&theme);
            assert_eq!(prims.len(), born.len(), "{name} in {kind:?}");
            for (a, b) in prims.iter().zip(&born) {
                assert_eq!(a.bounds, b.bounds, "{name} in {kind:?}");
            }
            root = stage.root;
        }
        let back = Stage::boxed(root, &first);
        assert_eq!(back.rect, rect, "{name}");
        assert_eq!(back.paint_all(&first), picture, "{name}");
        assert_eq!(
            ordered(&*back.root, back.rect, &first),
            first_commands,
            "{name}: ordered commands"
        );
    }
}

#[test]
fn the_sparkline_takes_its_height_from_the_theme_and_an_app_height_wins() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = theme.component_metrics().chart;
        let themed = Stage::new(
            Md3Sparkline::new(Sparkline::new("T", vec![1.0, 2.0, 3.0])),
            &theme,
        );
        assert_eq!(themed.rect.height, c.sparkline, "{kind:?}");
        let given = Stage::new(
            Md3Sparkline::new(Sparkline::new("T", vec![1.0, 2.0, 3.0])).with_height(50.0),
            &theme,
        );
        assert_eq!(given.rect.height, 50.0, "{kind:?}");
    }
}

#[test]
fn the_chart_frame_takes_its_sizes_from_the_theme() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = theme.component_metrics().chart;
        let stage = Stage::new(
            Md3Chart::line(two_series())
                .with_title("Sales")
                .with_legend(true),
            &theme,
        );
        let chart = stage
            .root
            .downcast_ref::<Md3Chart>()
            .expect("a chart on the stage");
        let rect = stage.rect;
        let geo = chart.geometry(rect);
        let title = geo.title.expect("a title");
        assert_eq!(title.height, c.title, "{kind:?}");
        assert_eq!(title.x, rect.x + c.padding, "{kind:?}");
        let (item, _) = geo.legend.first().expect("a legend item");
        assert_eq!(item.height, c.legend, "{kind:?}");
        assert_eq!(item.x, rect.x + c.padding, "{kind:?}");
        // The plot ends above the legend line and the bottom padding.
        assert!(
            geo.plot.y + geo.plot.height <= rect.y + rect.height - c.padding - c.legend,
            "{kind:?}"
        );
    }
}
