//! Cost of the colour paths, beside the rows of `bench_r49.rs`: the text contrast
//! floor of a scheme, a colour solved with and without its measurement, the
//! seed of pictures with few and with many distinct colours. Run it in
//! release: `cargo test --release -p md3-design --test color_bench_r49 -- --nocapture`.
//! Time is noisy, so the rows listed in `BUDGETS` are asserted only when
//! `IRON_TIME_BUDGETS` is set (the battery's serial step).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

// Native only: the table reads the clock, and wasm32 has none in `std`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use md3_design::color::scheme::{ContrastLevel, DynamicScheme, Variant};
    use md3_design::color::{quantizer, Argb, Hct};
    use std::hint::black_box;
    use std::sync::Mutex;
    use std::time::Instant;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    /// Per-call limits in nanoseconds, about 2.5 times what the row costs
    /// in a release build, so a slower run still passes. In brackets, the
    /// median of three runs.
    const BUDGETS: &[(&str, f64)] = &[
        // (85.5 ns)
        ("ensure_text_contrast(4.5), standard scheme", 220.0),
        // (6.19 us)
        ("ensure_text_contrast(7.0), standard scheme", 16_000.0),
        // (124 us)
        ("ensure_text_contrast(15.0), standard scheme", 310_000.0),
        // (873 ns)
        ("Hct::from_hct(h, c, t).argb()", 2_200.0),
        // (751 ns)
        ("Hct::argb_of(h, c, t)", 1_900.0),
        // (714 us)
        ("seed of a 512x512 picture, 64 colours", 1_800_000.0),
        // (62.6 ms)
        ("seed of a 256x256 picture, 65536 colours", 160_000_000.0),
    ];

    /// The rows that went over their budget.
    static OVER: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Best of five rounds, per call, in nanoseconds.
    fn per_call(calls: u32, mut run: impl FnMut(u32)) -> f64 {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            for i in 0..calls {
                run(i);
            }
            best = best.min(start.elapsed().as_nanos() as f64 / f64::from(calls));
        }
        best
    }

    fn row(name: &str, nanos: f64) {
        if let Some((_, limit)) = BUDGETS.iter().find(|(budgeted, _)| *budgeted == name) {
            if nanos >= *limit {
                OVER.lock()
                    .unwrap()
                    .push(format!("{name}: {nanos:.0} ns, limit {limit:.0} ns"));
            }
        }
        if nanos >= 1_000_000.0 {
            println!("{name:<52} {:>10.2} ms", nanos / 1e6);
        } else if nanos >= 1_000.0 {
            println!("{name:<52} {:>10.2} us", nanos / 1e3);
        } else {
            println!("{name:<52} {:>10.1} ns", nanos);
        }
    }

    fn seed(i: u32) -> Argb {
        Argb::from_u32(0xFF00_0000 | (i.wrapping_mul(2_654_435_761) & 0x00FF_FFFF))
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn cost_table() {
        println!("{:<52} {:>13}", "path", "per call");

        let schemes: Vec<DynamicScheme> = (0..64)
            .map(|i| {
                DynamicScheme::from_seed_variant(
                    seed(i),
                    Variant::TonalSpot,
                    i % 2 == 0,
                    ContrastLevel::Standard,
                )
            })
            .collect();
        row(
            "ensure_text_contrast(4.5), standard scheme",
            per_call(20_000, |i| {
                let mut scheme = schemes[i as usize % schemes.len()];
                black_box(scheme.ensure_text_contrast(4.5));
            }),
        );
        row(
            "ensure_text_contrast(7.0), standard scheme",
            per_call(2_000, |i| {
                let mut scheme = schemes[i as usize % schemes.len()];
                black_box(scheme.ensure_text_contrast(7.0));
            }),
        );
        row(
            "ensure_text_contrast(15.0), standard scheme",
            per_call(2_000, |i| {
                let mut scheme = schemes[i as usize % schemes.len()];
                black_box(scheme.ensure_text_contrast(15.0));
            }),
        );
        row(
            "text_contrast_pairs()",
            per_call(200_000, |i| {
                black_box(schemes[i as usize % schemes.len()].text_contrast_pairs());
            }),
        );

        row(
            "Hct::from_hct(h, c, t).argb()",
            per_call(200_000, |i| {
                let f = f64::from(i);
                black_box(
                    Hct::from_hct(f * 0.37 % 360.0, f * 0.11 % 120.0, f * 0.07 % 100.0).argb(),
                );
            }),
        );
        row(
            "Hct::argb_of(h, c, t)",
            per_call(200_000, |i| {
                let f = f64::from(i);
                black_box(Hct::argb_of(
                    f * 0.37 % 360.0,
                    f * 0.11 % 120.0,
                    f * 0.07 % 100.0,
                ));
            }),
        );

        // 512 x 512, long runs of equal pixels, 64 distinct colours.
        let flat: Vec<u32> = (0..512u32 * 512)
            .map(|i| {
                let (x, y) = (i % 512, i / 512);
                0xFF00_0000 | ((x / 64 * 32) << 16) | ((y / 64 * 32) << 8) | 0x40
            })
            .collect();
        row(
            "seed of a 512x512 picture, 64 colours",
            per_call(10, |_| {
                black_box(quantizer::extract_seed_colors_scored(&flat, 4));
            }),
        );
        // 256 x 256, every pixel a different colour.
        let noisy: Vec<u32> = (0..256u32 * 256)
            .map(|i| 0xFF00_0000 | (i.wrapping_mul(2_654_435_761) >> 8))
            .collect();
        row(
            "seed of a 256x256 picture, 65536 colours",
            per_call(3, |_| {
                black_box(quantizer::extract_seed_colors_scored(&noisy, 4));
            }),
        );
        if time_budgets() {
            let over = OVER.lock().unwrap();
            assert!(over.is_empty(), "rows over budget: {over:#?}");
        }
    }
}
