//! SQL (ANSI, with common DBMS names). State: 0 code; 1 open block
//! comment; 2 open `'...'` string (`''` is a quote inside the string); 3 open
//! `$$...$$` body (PostgreSQL; only the untagged form `$$`); 4 open backtick
//! identifier (MySQL; ``` `` ``` is a backtick inside it).

use super::{is_ident_start, push_token, Highlighter, LineScanner, LineState, Token, TokenKind};

/// SQL tokenizer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SqlHighlighter;

const CODE: u32 = 0;
const BLOCK: u32 = 1;
const STR: u32 = 2;
const DOLLAR: u32 = 3;
const BACKTICK: u32 = 4;

const OPERATORS: &[&str] = &[
    "<>", "<=", ">=", "!=", "||", "::", "=", "<", ">", "+", "-", "*", "/", "%", "~", "&", "|", "^",
];

/// Keyword, type or constant (case-insensitive), without allocating.
fn classify(word: &str) -> Option<TokenKind> {
    let mut buf = [0u8; 24];
    if word.len() > buf.len() {
        return None;
    }
    for (dst, src) in buf.iter_mut().zip(word.bytes()) {
        *dst = src.to_ascii_uppercase();
    }
    let up = buf
        .get(..word.len())
        .and_then(|b| std::str::from_utf8(b).ok())?;
    match up {
        "SELECT" | "FROM" | "WHERE" | "INSERT" | "INTO" | "VALUES" | "UPDATE" | "SET"
        | "DELETE" | "CREATE" | "TABLE" | "DROP" | "ALTER" | "INDEX" | "VIEW" | "JOIN" | "LEFT"
        | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS" | "ON" | "AS" | "AND" | "OR" | "NOT"
        | "NULL" | "IS" | "IN" | "LIKE" | "ILIKE" | "BETWEEN" | "GROUP" | "BY" | "ORDER"
        | "HAVING" | "LIMIT" | "OFFSET" | "UNION" | "INTERSECT" | "EXCEPT" | "ALL" | "DISTINCT"
        | "CASE" | "WHEN" | "THEN" | "ELSE" | "END" | "PRIMARY" | "KEY" | "FOREIGN"
        | "REFERENCES" | "DEFAULT" | "UNIQUE" | "CHECK" | "CONSTRAINT" | "BEGIN" | "COMMIT"
        | "ROLLBACK" | "TRANSACTION" | "WITH" | "RETURNING" | "EXISTS" | "ASC" | "DESC"
        | "ESCAPE" | "USING" | "ANY" | "SOME" | "IF" | "ADD" | "COLUMN" | "TRIGGER"
        | "FUNCTION" | "RETURNS" => Some(TokenKind::Keyword),
        "INT" | "INTEGER" | "BIGINT" | "SMALLINT" | "TEXT" | "VARCHAR" | "CHAR" | "BOOLEAN"
        | "BOOL" | "DATE" | "TIME" | "TIMESTAMP" | "REAL" | "FLOAT" | "DOUBLE" | "NUMERIC"
        | "DECIMAL" | "BLOB" | "JSON" | "JSONB" | "UUID" | "SERIAL" => Some(TokenKind::Type),
        "TRUE" | "FALSE" => Some(TokenKind::Constant),
        _ => None,
    }
}

/// String body (`'`) or identifier (`"`) with a doubled quote as escape.
/// Returns `true` if it closed on this line.
fn quoted_body(s: &mut LineScanner, quote: char, kind: TokenKind, out: &mut Vec<Token>) -> bool {
    let doubled = match quote {
        '\'' => "''",
        '`' => "``",
        _ => "\"\"",
    };
    let seg = s.pos();
    while !s.at_end() {
        if s.eat(doubled) {
            continue;
        }
        if s.peek() == Some(quote) {
            s.bump();
            push_token(out, seg, s.pos(), kind);
            return true;
        }
        s.bump();
    }
    push_token(out, seg, s.pos(), kind);
    false
}

/// Body of a `$$ ... $$` string from the cursor (the opening `$$` was already
/// eaten). Returns `true` if it closed on this line.
fn dollar_body(s: &mut LineScanner, out: &mut Vec<Token>) -> bool {
    let seg = s.pos();
    while !s.at_end() {
        if s.eat("$$") {
            push_token(out, seg, s.pos(), TokenKind::String);
            return true;
        }
        s.bump();
    }
    push_token(out, seg, s.pos(), TokenKind::String);
    false
}

/// Body of a `/* ... */` comment from the cursor. `start` is the start of the
/// token. Returns `true` if it closed.
fn scan_block(s: &mut LineScanner, start: usize, out: &mut Vec<Token>) -> bool {
    while !s.at_end() {
        if s.eat("*/") {
            push_token(out, start, s.pos(), TokenKind::Comment);
            return true;
        }
        s.bump();
    }
    push_token(out, start, s.pos(), TokenKind::Comment);
    false
}

impl Highlighter for SqlHighlighter {
    fn name(&self) -> &str {
        "SQL"
    }

    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        let mut s = LineScanner::new(line);
        let open = match state.top() {
            BLOCK => {
                if scan_block(&mut s, 0, out) {
                    CODE
                } else {
                    BLOCK
                }
            }
            STR => {
                if quoted_body(&mut s, '\'', TokenKind::String, out) {
                    CODE
                } else {
                    STR
                }
            }
            DOLLAR => {
                if dollar_body(&mut s, out) {
                    CODE
                } else {
                    DOLLAR
                }
            }
            BACKTICK => {
                if quoted_body(&mut s, '`', TokenKind::Property, out) {
                    CODE
                } else {
                    BACKTICK
                }
            }
            _ => CODE,
        };
        if open != CODE {
            return LineState::from_frame(open);
        }

        while let Some(c) = s.peek() {
            let start = s.pos();
            if c.is_whitespace() {
                s.bump();
            } else if s.starts_with("--") {
                s.eat_line_comment(start, out);
            } else if s.starts_with("/*") {
                s.eat("/*");
                if !scan_block(&mut s, start, out) {
                    return LineState::from_frame(BLOCK);
                }
            } else if c == '\'' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::String);
                if !quoted_body(&mut s, '\'', TokenKind::String, out) {
                    return LineState::from_frame(STR);
                }
            } else if c == '"' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Property);
                quoted_body(&mut s, '"', TokenKind::Property, out);
            } else if c == '`' {
                s.bump();
                push_token(out, start, s.pos(), TokenKind::Property);
                if !quoted_body(&mut s, '`', TokenKind::Property, out) {
                    return LineState::from_frame(BACKTICK);
                }
            } else if s.starts_with("$$") {
                s.eat("$$");
                push_token(out, start, s.pos(), TokenKind::String);
                if !dollar_body(&mut s, out) {
                    return LineState::from_frame(DOLLAR);
                }
            } else if c.is_ascii_digit() {
                s.eat_number_with_suffix();
                push_token(out, start, s.pos(), TokenKind::Number);
            } else if is_ident_start(c) {
                let word = s.eat_ident().unwrap_or("");
                let kind = match classify(word) {
                    Some(k) => Some(k),
                    None if s.peek() == Some('(') => Some(TokenKind::Function),
                    None => None,
                };
                if let Some(k) = kind {
                    push_token(out, start, s.pos(), k);
                }
            } else {
                if s.eat_first_of(OPERATORS).is_some() {
                    push_token(out, start, s.pos(), TokenKind::Operator);
                } else if c == '?' {
                    s.bump();
                    push_token(out, start, s.pos(), TokenKind::Attribute);
                } else if c == '$'
                    && s.peek_nth(1)
                        .is_some_and(|d| d.is_alphanumeric() || d == '_')
                {
                    s.bump();
                    s.eat_while(|ch| ch.is_alphanumeric() || ch == '_');
                    push_token(out, start, s.pos(), TokenKind::Attribute);
                } else if c == ':' && s.peek_nth(1).is_some_and(is_ident_start) {
                    // Named parameter (:name).
                    s.bump();
                    s.eat_ident();
                    push_token(out, start, s.pos(), TokenKind::Attribute);
                } else {
                    s.bump();
                    if matches!(c, '(' | ')' | ',' | ';' | '.' | '[' | ']') {
                        push_token(out, start, s.pos(), TokenKind::Punctuation);
                    }
                }
            }
        }
        LineState::from_frame(CODE)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tokenize_all;
    use super::*;

    fn kinds(line: &str) -> Vec<(String, TokenKind)> {
        tokenize_all(&SqlHighlighter, line)[0]
            .iter()
            .map(|t| (line.get(t.start..t.end).unwrap_or("").to_owned(), t.kind))
            .collect()
    }

    #[test]
    fn keywords_are_case_insensitive() {
        let k = kinds("select Name from users WHERE id = 1");
        assert!(k.contains(&("select".into(), TokenKind::Keyword)));
        assert!(k.contains(&("from".into(), TokenKind::Keyword)));
        assert!(k.contains(&("WHERE".into(), TokenKind::Keyword)));
        assert!(k.contains(&("=".into(), TokenKind::Operator)));
        assert!(k.contains(&("1".into(), TokenKind::Number)));
    }

    #[test]
    fn types_functions_and_parameters() {
        let k = kinds("CREATE TABLE t (id INT, n VARCHAR(10)); SELECT count(*) FROM t WHERE a = $1 AND b = :x AND c = ?");
        assert!(k.contains(&("INT".into(), TokenKind::Type)));
        assert!(k.contains(&("VARCHAR".into(), TokenKind::Type)));
        assert!(k.contains(&("count".into(), TokenKind::Function)));
        assert!(k.contains(&("$1".into(), TokenKind::Attribute)));
        assert!(k.contains(&(":x".into(), TokenKind::Attribute)));
        assert!(k.contains(&("?".into(), TokenKind::Attribute)));
    }

    #[test]
    fn strings_double_their_quotes_and_quoted_identifiers() {
        let k = kinds("SELECT 'it''s' , \"Col\" FROM x");
        assert!(k.contains(&("'it''s'".into(), TokenKind::String)));
        assert!(k.contains(&("\"Col\"".into(), TokenKind::Property)));
    }

    #[test]
    fn block_comments_span_lines() {
        let lines = tokenize_all(&SqlHighlighter, "SELECT 1 /* a\n b */ -- end\nFROM x");
        assert_eq!(lines[1][0].kind, TokenKind::Comment);
        assert_eq!(lines[1].last().map(|t| t.kind), Some(TokenKind::Comment));
        assert_eq!(lines[2][0].kind, TokenKind::Keyword);
    }

    #[test]
    fn dollar_quoted_body_is_a_string_across_lines() {
        // Postgres: `$$` opens the body on the first line and closes on the third (A10).
        let lines = tokenize_all(&SqlHighlighter, "AS $$\n  SELECT 'x'\n$$\nSELECT 1");
        assert!(!lines[1].iter().any(|t| t.kind == TokenKind::Keyword));
        assert_eq!(lines[1], vec![Token::new(0, 12, TokenKind::String)]);
        assert_eq!(lines[2], vec![Token::new(0, 2, TokenKind::String)]);
        assert_eq!(lines[3][0].kind, TokenKind::Keyword);
    }

    #[test]
    fn backtick_identifiers_are_not_keywords() {
        // MySQL: `from` is a name, not the keyword; the backtick can span lines (A10).
        let k = kinds("SELECT `from` FROM t");
        assert!(k.contains(&("`from`".into(), TokenKind::Property)));
        assert!(!k.contains(&("from".into(), TokenKind::Keyword)));
        let lines = tokenize_all(&SqlHighlighter, "SELECT `a\nFROM` x");
        assert_eq!(lines[1], vec![Token::new(0, 5, TokenKind::Property)]);
    }

    #[test]
    fn unicode_does_not_panic() {
        let k = kinds("SELECT 'é日' AS \"名\" -- ok");
        assert!(k.contains(&("'é日'".into(), TokenKind::String)));
        assert!(k.contains(&("AS".into(), TokenKind::Keyword)));
        assert!(k.contains(&("\"名\"".into(), TokenKind::Property)));
        assert!(k.contains(&("-- ok".into(), TokenKind::Comment)));
    }
}
