//! Order totals for a small shop.
use std::collections::HashMap;

/// A line of an order.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub sku: String,
    pub quantity: u32,
    pub unit_cents: i64,
}

/* Prices are kept in cents so that
   the sums never round. */
pub fn total(lines: &[Line]) -> i64 {
    let mut sum = 0_i64;
    for line in lines {
        // Quantity times unit price.
        sum += i64::from(line.quantity) * line.unit_cents;
    }
    sum
}

pub fn discount(total: i64, percent: u8) -> Option<i64> {
    if percent > 100 {
        return None;
    }
    Some(total - total * i64::from(percent) / 100)
}

fn label(sku: &str) -> &'static str {
    match sku.len() {
        0 => "empty",
        1..=4 => "short",
        _ => "long",
    }
}

pub fn index(lines: Vec<Line>) -> HashMap<String, Line> {
    lines.into_iter().map(|l| (l.sku.clone(), l)).collect()
}

const GREETING: &str = "Thanks for your order!";
const RAW: &str = r#"A raw string
that spans two lines"#;

fn main() {
    let lines = [Line { sku: "B22".to_string(), quantity: 3, unit_cents: 1999 }];
    let amount = total(&lines);
    println!("{GREETING} {} {}", label("B22"), amount);
    let big = 0xFF_u32 + 1_000;
    let _ = (RAW.len() as f64 * 0.5, big);
}
