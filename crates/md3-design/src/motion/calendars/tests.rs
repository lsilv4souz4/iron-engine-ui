//! Reference dates of every system and round trips over a wide range.
//!
//! The Islamic (civil), Hebrew, Persian and Coptic dates are the sample
//! dates of *Calendrical Calculations* (Reingold & Dershowitz, appendix C);
//! the others are published civil dates (new years, era changes, the
//! Saudi Umm al-Qura month starts).

use super::*;

fn g(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::new(year, month, day)
}

fn check(kind: CalendarKind, cases: &[(CalendarDate, (i32, u8, u8))]) {
    for &(gregorian, (year, month, day)) in cases {
        let expected = SystemDate::new(year, month, day);
        assert_eq!(
            kind.date_of(gregorian),
            expected,
            "{kind:?} of {gregorian:?}"
        );
        assert_eq!(
            kind.to_gregorian(expected),
            gregorian,
            "{kind:?} {expected:?} back"
        );
    }
}

/// Sample dates of Calendrical Calculations: Gregorian, Islamic,
/// Hebrew (Tishri = 1), Persian, Coptic.
#[allow(clippy::type_complexity)]
const SAMPLES: [(
    CalendarDate,
    (i32, u8, u8),
    (i32, u8, u8),
    (i32, u8, u8),
    (i32, u8, u8),
); 9] = [
    (
        CalendarDate::new(1903, 4, 19),
        (1321, 1, 21),
        (5663, 7, 22),
        (1282, 1, 29),
        (1619, 8, 11),
    ),
    (
        CalendarDate::new(1929, 8, 25),
        (1348, 3, 19),
        (5689, 12, 19),
        (1308, 6, 3),
        (1645, 12, 19),
    ),
    (
        CalendarDate::new(1941, 9, 29),
        (1360, 9, 8),
        (5702, 1, 8),
        (1320, 7, 7),
        (1658, 1, 19),
    ),
    (
        CalendarDate::new(1943, 4, 19),
        (1362, 4, 13),
        (5703, 8, 14),
        (1322, 1, 29),
        (1659, 8, 11),
    ),
    (
        CalendarDate::new(1943, 10, 7),
        (1362, 10, 7),
        (5704, 1, 8),
        (1322, 7, 14),
        (1660, 1, 26),
    ),
    (
        CalendarDate::new(1992, 3, 17),
        (1412, 9, 13),
        (5752, 7, 12),
        (1370, 12, 27),
        (1708, 7, 8),
    ),
    (
        CalendarDate::new(1996, 2, 25),
        (1416, 10, 5),
        (5756, 6, 5),
        (1374, 12, 6),
        (1712, 6, 17),
    ),
    (
        CalendarDate::new(2038, 11, 10),
        (1460, 10, 12),
        (5799, 2, 12),
        (1417, 8, 19),
        (1755, 3, 1),
    ),
    (
        CalendarDate::new(2094, 7, 18),
        (1518, 3, 5),
        (5854, 11, 5),
        (1473, 4, 28),
        (1810, 11, 11),
    ),
];

#[test]
fn calendrical_calculations_samples() {
    for (gregorian, islamic, hebrew, persian, coptic) in SAMPLES {
        check(CalendarKind::IslamicCivil, &[(gregorian, islamic)]);
        check(CalendarKind::Hebrew, &[(gregorian, hebrew)]);
        check(CalendarKind::Persian, &[(gregorian, persian)]);
        check(CalendarKind::Coptic, &[(gregorian, coptic)]);
        // The Ethiopian calendar is the Coptic one 276 years on.
        let (y, m, d) = coptic;
        check(CalendarKind::Ethiopian, &[(gregorian, (y + 276, m, d))]);
        // The tabular (Thursday) epoch is one day earlier.
        assert_eq!(
            CalendarKind::IslamicTabular.date_of(gregorian.add_days(-1)),
            SystemDate::new(islamic.0, islamic.1, islamic.2)
        );
    }
}

#[test]
fn new_years_and_known_days() {
    // Rosh Hashanah 5785, Nowruz 1403 and 1404, Enkutatash 2017 E.C.
    check(CalendarKind::Hebrew, &[(g(2024, 10, 3), (5785, 1, 1))]);
    check(
        CalendarKind::Persian,
        &[
            (g(2024, 3, 20), (1403, 1, 1)),
            (g(2025, 3, 21), (1404, 1, 1)),
        ],
    );
    check(CalendarKind::Ethiopian, &[(g(2024, 9, 11), (2017, 1, 1))]);
    check(CalendarKind::Coptic, &[(g(2024, 9, 11), (1741, 1, 1))]);
    // Indian national: 1 Chaitra on March 21 in a leap year, else March 22.
    check(
        CalendarKind::Indian,
        &[
            (g(2024, 3, 21), (1946, 1, 1)),
            (g(2023, 3, 22), (1945, 1, 1)),
            (g(2026, 1, 26), (1947, 11, 6)),
            (g(2024, 3, 20), (1945, 12, 30)),
        ],
    );
    // Gregorian-field systems keep month and day.
    check(CalendarKind::Buddhist, &[(g(2026, 12, 16), (2569, 12, 16))]);
    check(CalendarKind::Roc, &[(g(2026, 12, 16), (115, 12, 16))]);
    check(CalendarKind::Japanese, &[(g(2026, 12, 16), (2026, 12, 16))]);
}

#[test]
fn umm_al_qura_month_starts() {
    // Official Saudi month starts.
    check(
        CalendarKind::UmmAlQura,
        &[
            (g(2023, 7, 19), (1445, 1, 1)),
            (g(2023, 3, 23), (1444, 9, 1)),
            (g(2023, 4, 21), (1444, 10, 1)),
            (g(2024, 3, 11), (1445, 9, 1)),
            (g(2024, 4, 10), (1445, 10, 1)),
            (g(2024, 7, 7), (1446, 1, 1)),
            (g(2025, 3, 1), (1446, 9, 1)),
            (g(2025, 6, 26), (1447, 1, 1)),
        ],
    );
    let system = CalendarKind::UmmAlQura.system();
    // The table covers 1300 to 1600; outside it the civil calendar.
    assert_eq!(
        CalendarKind::UmmAlQura.to_gregorian(SystemDate::new(1299, 5, 1)),
        CalendarKind::IslamicCivil.to_gregorian(SystemDate::new(1299, 5, 1))
    );
    assert_eq!(
        CalendarKind::UmmAlQura.to_gregorian(SystemDate::new(1700, 5, 1)),
        CalendarKind::IslamicCivil.to_gregorian(SystemDate::new(1700, 5, 1))
    );
    // The span of the table, as the module documents it.
    assert_eq!(
        (
            CalendarKind::UmmAlQura.month_start(1300, 1),
            CalendarKind::UmmAlQura.month_end(1600, 12)
        ),
        (g(1882, 11, 12), g(2174, 11, 25))
    );
    for year in 1300..=1600 {
        let len: u32 = (1..=12)
            .map(|m| u32::from(system.days_in_month(year, m)))
            .sum();
        assert!(len == 354 || len == 355, "{year}: {len}");
    }
}

#[test]
fn japanese_and_roc_eras() {
    let japanese = CalendarKind::Japanese.system();
    let era = |date: CalendarDate| japanese.fields(date.to_days());
    let named = |date: CalendarDate| {
        let f = era(date);
        (japanese.era_codes()[usize::from(f.era)], f.year)
    };
    assert_eq!(named(g(2019, 5, 1)), ("Reiwa", 1));
    assert_eq!(named(g(2019, 4, 30)), ("Heisei", 31));
    assert_eq!(named(g(1989, 1, 8)), ("Heisei", 1));
    assert_eq!(named(g(1989, 1, 7)), ("Shōwa", 64));
    assert_eq!(named(g(1926, 12, 25)), ("Shōwa", 1));
    assert_eq!(named(g(1912, 7, 30)), ("Taishō", 1));
    assert_eq!(named(g(1868, 9, 8)), ("Meiji", 1));
    assert_eq!(named(g(1868, 9, 7)), ("AD", 1868));
    assert_eq!(named(g(2026, 12, 16)), ("Reiwa", 8));
    // Back from the era.
    for date in [g(2019, 5, 1), g(1989, 1, 7), g(1868, 9, 7), g(2026, 12, 16)] {
        assert_eq!(japanese.epoch_day_of_fields(era(date)), date.to_days());
    }
    let roc = CalendarKind::Roc.system();
    let f = roc.fields(g(1912, 1, 1).to_days());
    assert_eq!((roc.era_codes()[usize::from(f.era)], f.year), ("Minguo", 1));
    let f = roc.fields(g(1911, 12, 31).to_days());
    assert_eq!(
        (roc.era_codes()[usize::from(f.era)], f.year),
        ("Before R.O.C.", 1)
    );
    let ethiopian = CalendarKind::Ethiopian.system();
    let f = ethiopian.fields(
        CalendarKind::Ethiopian
            .to_gregorian(SystemDate::new(0, 1, 1))
            .to_days(),
    );
    assert_eq!((f.era, f.year), (0, 5500));
}

#[test]
fn hebrew_months_by_year() {
    let hebrew = CalendarKind::Hebrew.system();
    // 5784 is a leap year (13 months), 5785 a common one.
    assert_eq!(hebrew.months_in_year(5784), 13);
    assert_eq!(hebrew.months_in_year(5785), 12);
    // Month 6 is Adar I in a leap year, Adar in a common one.
    assert_eq!(hebrew.month_name_index(5784, 6), 5);
    assert_eq!(hebrew.month_name_index(5784, 7), 6);
    assert_eq!(hebrew.month_name_index(5784, 8), 7);
    assert_eq!(hebrew.month_name_index(5785, 6), 13);
    assert_eq!(hebrew.month_name_index(5785, 7), 7);
    // A year on keeps the month's name.
    let nisan_5784 = CalendarKind::Hebrew.to_gregorian(SystemDate::new(5784, 8, 10));
    assert_eq!(
        CalendarKind::Hebrew.date_of(CalendarKind::Hebrew.add_years(nisan_5784, 1)),
        SystemDate::new(5785, 7, 10)
    );
    let adar_ii = CalendarKind::Hebrew.to_gregorian(SystemDate::new(5784, 7, 3));
    assert_eq!(
        CalendarKind::Hebrew.date_of(CalendarKind::Hebrew.add_years(adar_ii, 1)),
        SystemDate::new(5785, 6, 3)
    );
    // The same month in another year, by its name.
    assert_eq!(
        CalendarKind::Hebrew.same_month_in(5784, 8, 5785),
        7,
        "Nisan"
    );
    assert_eq!(
        CalendarKind::Hebrew.same_month_in(5785, 7, 5784),
        8,
        "Nisan"
    );
    assert_eq!(
        CalendarKind::Hebrew.same_month_in(5785, 6, 5784),
        7,
        "Adar II"
    );
    assert_eq!(
        CalendarKind::Hebrew.same_month_in(5784, 6, 5785),
        6,
        "Adar I"
    );
    assert_eq!(CalendarKind::Gregorian.same_month_in(2024, 5, 2025), 5);
    assert_eq!(CalendarKind::Coptic.same_month_in(1741, 13, 1742), 13);
    // Stepping months crosses 13-month years.
    assert_eq!(CalendarKind::Hebrew.step_month(5784, 13, 1), (5785, 1));
    assert_eq!(CalendarKind::Hebrew.step_month(5785, 1, -1), (5784, 13));
    assert_eq!(CalendarKind::Hebrew.step_month(5784, 1, 25), (5786, 1));
    assert_eq!(CalendarKind::Coptic.step_month(1741, 13, 1), (1742, 1));
}

#[test]
fn month_steps_clamp_the_day() {
    let islamic = CalendarKind::IslamicCivil;
    // 30 Muharram + 1 month: Safar has 29 days.
    let start = islamic.to_gregorian(SystemDate::new(1446, 1, 30));
    assert_eq!(
        islamic.date_of(islamic.add_months(start, 1)),
        SystemDate::new(1446, 2, 29)
    );
    assert_eq!(
        islamic.date_of(islamic.add_months(start, -1)),
        SystemDate::new(1445, 12, 30)
    );
    // The Gregorian kinds step like CalendarDate.
    assert_eq!(
        CalendarKind::Japanese.add_months(g(2026, 1, 31), 1),
        g(2026, 2, 28)
    );
}

/// Every day from 1600 to 2400 goes to each system and back, the dates
/// count up by one and each lies inside its month.
#[test]
fn round_trip_over_eight_centuries() {
    let (start, end) = (g(1600, 1, 1).to_days(), g(2400, 12, 31).to_days());
    for kind in CalendarKind::ALL {
        let system = kind.system();
        let mut previous = system.date_at_epoch_day(start - 1);
        for days in start..=end {
            let date = system.date_at_epoch_day(days);
            assert_eq!(system.to_epoch_day(date), days, "{kind:?} {date:?}");
            assert!(date > previous, "{kind:?} {date:?} after {previous:?}");
            assert!(date.month >= 1 && date.month <= system.months_in_year(date.year));
            assert!(date.day >= 1 && date.day <= system.days_in_month(date.year, date.month));
            previous = date;
        }
    }
}

/// Far dates and odd inputs never panic and stay inside their months.
#[test]
fn extreme_inputs_are_total() {
    for kind in CalendarKind::ALL {
        let system = kind.system();
        for days in [
            i64::MIN,
            -(1 << 40),
            -1_000_000,
            0,
            1_000_000,
            1 << 40,
            i64::MAX,
        ] {
            let date = system.date_at_epoch_day(days);
            assert!(date.day >= 1 && date.month >= 1, "{kind:?} {days}");
        }
        for (year, month, day) in [(1, 0, 0), (1, 200, 200), (-5000, 13, 31), (9000, 1, 1)] {
            let days = system.to_epoch_day(SystemDate::new(year, month, day));
            let back = system.date_at_epoch_day(days);
            assert!(back.day >= 1, "{kind:?}");
        }
        assert!(!system.era_codes().is_empty());
    }
}
