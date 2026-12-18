//! Month and era names of the calendar systems, per language.
//!
//! A language without its own names for a system falls back to the
//! transliterated English names (`None` here). The Gregorian, Japanese,
//! Buddhist and ROC systems share the Gregorian month names; the three
//! Islamic systems share one table ([`CalendarKind::names_kind`]). The
//! Hebrew table has 14 names: Tishri … Shevat, Adar I, Adar II, Nisan …
//! Elul, Adar (see `CalendarSystem::month_name_index`).

use md3_design::motion::CalendarKind;

use super::Locale;

type Names = &'static [&'static str];

/// The month names of `kind` (its [`names_kind`](CalendarKind::names_kind))
/// in `language`, falling back to English.
pub(crate) fn month_names(language: Locale, kind: CalendarKind) -> Names {
    let kind = kind.names_kind();
    own_month_names(language, kind)
        .or_else(|| own_month_names(Locale::EnUs, kind))
        .unwrap_or(&[])
}

/// The era names of `kind` in `language`, falling back to the system's
/// English era names.
pub(crate) fn era_names(language: Locale, kind: CalendarKind) -> Vec<String> {
    let codes = kind.system().era_codes();
    let own: Option<Names> = match (kind, language) {
        (CalendarKind::Gregorian, _) => Some(gregorian_eras(language)),
        (CalendarKind::Japanese, Locale::JaJp) => {
            Some(&["紀元前", "西暦", "明治", "大正", "昭和", "平成", "令和"])
        }
        // Gregorian eras of the language, then the imperial eras.
        (CalendarKind::Japanese, _) => {
            return gregorian_eras(language)
                .iter()
                .chain(codes.iter().skip(2))
                .map(|name| (*name).to_owned())
                .collect();
        }
        (CalendarKind::Buddhist, Locale::JaJp) => Some(&["仏暦"]),
        (CalendarKind::Roc, Locale::JaJp) => Some(&["民国前", "民国"]),
        (
            CalendarKind::IslamicCivil | CalendarKind::IslamicTabular | CalendarKind::UmmAlQura,
            Locale::JaJp,
        ) => Some(&["ヒジュラ暦"]),
        (CalendarKind::Indian, Locale::JaJp) => Some(&["サカ暦"]),
        _ => None,
    };
    own.filter(|names| names.len() == codes.len())
        .unwrap_or(codes)
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

fn gregorian_eras(language: Locale) -> Names {
    match language {
        Locale::PtBr => &["a.C.", "d.C."],
        Locale::EnUs => &["BC", "AD"],
        Locale::DeDe => &["v. Chr.", "n. Chr."],
        Locale::FrFr => &["av. J.-C.", "ap. J.-C."],
        Locale::EsEs => &["a. C.", "d. C."],
        Locale::JaJp => &["紀元前", "西暦"],
    }
}

fn own_month_names(language: Locale, kind: CalendarKind) -> Option<Names> {
    use CalendarKind as K;
    use Locale as L;
    Some(match (kind, language) {
        (K::Gregorian, L::PtBr) => &[
            "Janeiro",
            "Fevereiro",
            "Março",
            "Abril",
            "Maio",
            "Junho",
            "Julho",
            "Agosto",
            "Setembro",
            "Outubro",
            "Novembro",
            "Dezembro",
        ],
        (K::Gregorian, L::EnUs) => &[
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ],
        (K::Gregorian, L::DeDe) => &[
            "Januar",
            "Februar",
            "März",
            "April",
            "Mai",
            "Juni",
            "Juli",
            "August",
            "September",
            "Oktober",
            "November",
            "Dezember",
        ],
        (K::Gregorian, L::FrFr) => &[
            "janvier",
            "février",
            "mars",
            "avril",
            "mai",
            "juin",
            "juillet",
            "août",
            "septembre",
            "octobre",
            "novembre",
            "décembre",
        ],
        (K::Gregorian, L::EsEs) => &[
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ],
        (K::Gregorian, L::JaJp) => &[
            "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
        ],
        (K::IslamicCivil, L::EnUs) => &[
            "Muharram",
            "Safar",
            "Rabiʻ I",
            "Rabiʻ II",
            "Jumada I",
            "Jumada II",
            "Rajab",
            "Shaʻban",
            "Ramadan",
            "Shawwal",
            "Dhuʻl-Qiʻdah",
            "Dhuʻl-Hijjah",
        ],
        (K::IslamicCivil, L::PtBr) => &[
            "Muharram",
            "Safar",
            "Rabiʻ I",
            "Rabiʻ II",
            "Jumada I",
            "Jumada II",
            "Rajab",
            "Shaʻban",
            "Ramadã",
            "Shawwal",
            "Dhuʻl-Qiʻdah",
            "Dhuʻl-Hijjah",
        ],
        (K::IslamicCivil, L::EsEs) => &[
            "muharram",
            "safar",
            "rabiʻ I",
            "rabiʻ II",
            "jumada I",
            "jumada II",
            "rajab",
            "shaʻban",
            "ramadán",
            "shawwal",
            "dhuʻl-qiʻdah",
            "dhuʻl-hijjah",
        ],
        (K::IslamicCivil, L::FrFr) => &[
            "mouharram",
            "safar",
            "rabia al awal",
            "rabia ath-thani",
            "joumada al oula",
            "joumada ath-thania",
            "rajab",
            "chaabane",
            "ramadan",
            "chawwal",
            "dhou al qi`da",
            "dhou al-hijja",
        ],
        (K::IslamicCivil, L::DeDe) => &[
            "Muharram",
            "Safar",
            "Rabiʻ I",
            "Rabiʻ II",
            "Dschumada I",
            "Dschumada II",
            "Radschab",
            "Schaʻban",
            "Ramadan",
            "Schawwal",
            "Dhu l-qaʿda",
            "Dhu l-Hiddscha",
        ],
        (K::IslamicCivil, L::JaJp) => &[
            "ムハッラム",
            "サフアル",
            "ラビー・ウル・アウワル",
            "ラビー・ウッ・サーニー",
            "ジュマーダル・アウワル",
            "ジュマーダッサーニー",
            "ラジャブ",
            "シャアバーン",
            "ラマダーン",
            "シャウワール",
            "ズル・カイダ",
            "ズル・ヒッジャ",
        ],
        (K::Persian, L::EnUs) => &[
            "Farvardin",
            "Ordibehesht",
            "Khordad",
            "Tir",
            "Mordad",
            "Shahrivar",
            "Mehr",
            "Aban",
            "Azar",
            "Dey",
            "Bahman",
            "Esfand",
        ],
        (K::Persian, L::JaJp) => &[
            "ファルヴァルディーン",
            "オルディーベヘシュト",
            "ホルダード",
            "ティール",
            "モルダード",
            "シャハリーヴァル",
            "メフル",
            "アーバーン",
            "アーザル",
            "デイ",
            "バフマン",
            "エスファンド",
        ],
        (K::Hebrew, L::EnUs) => &[
            "Tishri", "Heshvan", "Kislev", "Tevet", "Shevat", "Adar I", "Adar II", "Nisan", "Iyar",
            "Sivan", "Tamuz", "Av", "Elul", "Adar",
        ],
        (K::Hebrew, L::JaJp) => &[
            "ティスレ",
            "ヘシボン",
            "キスレブ",
            "テベット",
            "シバット",
            "アダル I",
            "アダル II",
            "ニサン",
            "イヤル",
            "シバン",
            "タムズ",
            "アヴ",
            "エルル",
            "アダル",
        ],
        (K::Indian, L::EnUs) => &[
            "Chaitra",
            "Vaisakha",
            "Jyaistha",
            "Asadha",
            "Sravana",
            "Bhadra",
            "Asvina",
            "Kartika",
            "Agrahayana",
            "Pausa",
            "Magha",
            "Phalguna",
        ],
        (K::Indian, L::JaJp) => &[
            "カイトラ",
            "ヴァイサカ",
            "ジャイスタ",
            "アーサダ",
            "スラバナ",
            "バードラ",
            "アスビナ",
            "カルディカ",
            "アヴラハヤナ",
            "パウサ",
            "マーガ",
            "パルグナ",
        ],
        (K::Coptic, L::EnUs) => &[
            "Tout",
            "Baba",
            "Hator",
            "Kiahk",
            "Toba",
            "Amshir",
            "Baramhat",
            "Baramouda",
            "Bashans",
            "Paona",
            "Epep",
            "Mesra",
            "Nasie",
        ],
        (K::Coptic, L::JaJp) => &[
            "トゥート",
            "バーバ",
            "ハートール",
            "キヤーク",
            "トーバ",
            "アムシール",
            "バラムハート",
            "バラムーダ",
            "バシャンス",
            "バウーナ",
            "アビーブ",
            "ミスラー",
            "ナシエ",
        ],
        (K::Ethiopian, L::EnUs) => &[
            "Meskerem", "Tekemt", "Hedar", "Tahsas", "Ter", "Yekatit", "Megabit", "Miazia",
            "Genbot", "Sene", "Hamle", "Nehasse", "Pagumen",
        ],
        (K::Ethiopian, L::JaJp) => &[
            "メスケレム",
            "テケムト",
            "ヘダル",
            "ターサス",
            "テル",
            "イェカティト",
            "メガビト",
            "ミアジア",
            "ゲンボト",
            "セネ",
            "ハムレ",
            "ネハッセ",
            "パグメン",
        ],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every system has a full table in every language (own or English),
    /// with as many names as the system's months need, and its eras.
    #[test]
    fn every_system_has_names_in_every_language() {
        for kind in CalendarKind::ALL {
            let system = kind.system();
            let needed = match kind {
                CalendarKind::Hebrew => 14,
                CalendarKind::Coptic | CalendarKind::Ethiopian => 13,
                _ => 12,
            };
            for language in Locale::ALL {
                let months = month_names(language, kind);
                assert_eq!(months.len(), needed, "{kind:?} {language:?}");
                assert!(months.iter().all(|m| !m.is_empty()));
                let eras = era_names(language, kind);
                assert_eq!(
                    eras.len(),
                    system.era_codes().len(),
                    "{kind:?} {language:?}"
                );
            }
        }
        // A language without its own names falls back to English.
        assert_eq!(
            month_names(Locale::PtBr, CalendarKind::Persian),
            month_names(Locale::EnUs, CalendarKind::Persian)
        );
        assert_eq!(
            era_names(Locale::FrFr, CalendarKind::Japanese)[6],
            "Reiwa".to_owned()
        );
        assert_eq!(era_names(Locale::JaJp, CalendarKind::Japanese)[6], "令和");
    }
}
