//! In-house XLSX writer: one sheet, the header in bold and frozen,
//! numbers as numbers, booleans as booleans, dates as dates (serial with
//! the built-in date format), text inline (no shared-strings part). The
//! package is a stored ZIP ([`iron_engine_core::archive::ZipWriter`]).

use super::CellValue;
use iron_engine_core::archive::ZipWriter;
use md3_design::motion::calendar::CalendarDate;
use std::fmt::Write as _;

/// A sheet to write: the column titles and the rows, as grid values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct XlsxSheet {
    /// Sheet name (31 characters at most; `[]:*?/\` are dropped).
    pub name: String,
    /// Column titles, the first row (bold, frozen).
    pub header: Vec<String>,
    /// Data rows, in the header's column order.
    pub rows: Vec<Vec<CellValue>>,
}

const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DOC_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// `[Content_Types].xml`: the three parts and the two default extensions.
const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
    <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
    <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
    <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
    <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
    <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
    <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
    </Types>";

/// Style ids in `styles.xml`.
const STYLE_HEADER: u8 = 1;
const STYLE_DATE: u8 = 2;

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Control characters are not allowed in XML 1.0.
            c if c.is_control() && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
}

/// Column reference for 0-based `col`: A, B, …, Z, AA, AB, …
pub fn column_name(mut col: usize) -> String {
    let mut name = Vec::new();
    loop {
        let letter = u8::try_from(col % 26).unwrap_or(0) + b'A';
        name.push(letter);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Excel serial date (days since 1899-12-30, the 1900 system).
pub fn excel_serial(date: CalendarDate) -> i64 {
    days_from_civil(
        i64::from(date.year),
        u32::from(date.month.clamp(1, 12)),
        u32::from(date.day.clamp(1, 31)),
    ) - days_from_civil(1899, 12, 30)
}

fn cell_xml(out: &mut String, reference: &str, value: &CellValue, style: Option<u8>) {
    let style_attr = |out: &mut String| {
        if let Some(s) = style {
            let _ = write!(out, " s=\"{s}\"");
        }
    };
    match value {
        CellValue::Empty => {}
        CellValue::Text(text) => {
            let _ = write!(out, "<c r=\"{reference}\"");
            style_attr(out);
            out.push_str(" t=\"inlineStr\"><is><t xml:space=\"preserve\">");
            escape(text, out);
            out.push_str("</t></is></c>");
        }
        CellValue::Number(n) => {
            if n.is_finite() {
                let _ = write!(out, "<c r=\"{reference}\"");
                style_attr(out);
                let _ = write!(out, "><v>{n}</v></c>");
            }
        }
        CellValue::Integer(i) => {
            let _ = write!(out, "<c r=\"{reference}\"");
            style_attr(out);
            let _ = write!(out, "><v>{i}</v></c>");
        }
        CellValue::Bool(b) => {
            let _ = write!(out, "<c r=\"{reference}\"");
            style_attr(out);
            let _ = write!(out, " t=\"b\"><v>{}</v></c>", u8::from(*b));
        }
        CellValue::Date(date) => {
            let _ = write!(
                out,
                "<c r=\"{reference}\" s=\"{STYLE_DATE}\"><v>{}</v></c>",
                excel_serial(*date)
            );
        }
    }
}

impl XlsxSheet {
    /// The sheet name as the workbook accepts it.
    fn sheet_name(&self) -> String {
        let cleaned: String = self
            .name
            .chars()
            .filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
            .take(31)
            .collect();
        if cleaned.trim().is_empty() {
            "Sheet1".to_owned()
        } else {
            cleaned
        }
    }

    /// `xl/worksheets/sheet1.xml`.
    fn sheet_xml(&self) -> String {
        let mut out = String::with_capacity(256 + self.rows.len() * 64);
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
        let _ = write!(out, "<worksheet xmlns=\"{MAIN_NS}\">");
        out.push_str(
            "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" \
             activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews><sheetData>",
        );
        out.push_str("<row r=\"1\">");
        for (c, title) in self.header.iter().enumerate() {
            let reference = format!("{}1", column_name(c));
            cell_xml(
                &mut out,
                &reference,
                &CellValue::Text(title.clone()),
                Some(STYLE_HEADER),
            );
        }
        out.push_str("</row>");
        for (r, row) in self.rows.iter().enumerate() {
            let number = r + 2;
            let _ = write!(out, "<row r=\"{number}\">");
            for (c, value) in row.iter().enumerate() {
                let reference = format!("{}{number}", column_name(c));
                cell_xml(&mut out, &reference, value, None);
            }
            out.push_str("</row>");
        }
        out.push_str("</sheetData></worksheet>");
        out
    }

    /// Encodes the workbook as the bytes of an `.xlsx` file.
    pub fn encode(&self) -> Vec<u8> {
        let mut zip = ZipWriter::new();
        zip.add("[Content_Types].xml", CONTENT_TYPES.as_bytes());
        zip.add(
            "_rels/.rels",
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                 <Relationships xmlns=\"{REL_NS}\">\
                 <Relationship Id=\"rId1\" Type=\"{DOC_REL}/officeDocument\" Target=\"xl/workbook.xml\"/>\
                 </Relationships>"
            )
            .as_bytes(),
        );
        let mut workbook = String::new();
        workbook.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
        let _ = write!(
            workbook,
            "<workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{DOC_REL}\"><sheets><sheet name=\""
        );
        escape(&self.sheet_name(), &mut workbook);
        workbook.push_str("\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>");
        zip.add("xl/workbook.xml", workbook.as_bytes());
        zip.add(
            "xl/_rels/workbook.xml.rels",
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                 <Relationships xmlns=\"{REL_NS}\">\
                 <Relationship Id=\"rId1\" Type=\"{DOC_REL}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
                 <Relationship Id=\"rId2\" Type=\"{DOC_REL}/styles\" Target=\"styles.xml\"/>\
                 </Relationships>"
            )
            .as_bytes(),
        );
        zip.add(
            "xl/styles.xml",
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                 <styleSheet xmlns=\"{MAIN_NS}\">\
                 <fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font>\
                 <font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
                 <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>\
                 <fill><patternFill patternType=\"gray125\"/></fill></fills>\
                 <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
                 <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
                 <cellXfs count=\"3\">\
                 <xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>\
                 <xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/>\
                 <xf numFmtId=\"14\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>\
                 </cellXfs>\
                 <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>\
                 </styleSheet>"
            )
            .as_bytes(),
        );
        zip.add("xl/worksheets/sheet1.xml", self.sheet_xml().as_bytes());
        zip.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_names_follow_the_spreadsheet_convention() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(27), "AB");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }

    #[test]
    fn excel_serials_match_known_dates() {
        assert_eq!(excel_serial(CalendarDate::new(1899, 12, 31)), 1);
        assert_eq!(excel_serial(CalendarDate::new(1900, 3, 1)), 61);
        assert_eq!(excel_serial(CalendarDate::new(2024, 2, 29)), 45_351);
        assert_eq!(excel_serial(CalendarDate::new(1970, 1, 1)), 25_569);
    }
}
