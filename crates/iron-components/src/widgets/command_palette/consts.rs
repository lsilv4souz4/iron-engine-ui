//! Constants of the command palette (dimensions, recents memory and match scoring).

/// Height of a result row (dp).
pub const PALETTE_ROW_DP: f32 = 44.0;
/// Default number of recent commands kept.
pub const DEFAULT_RECENT_CAPACITY: usize = 8;
/// Section of a command registered without one.
pub const DEFAULT_SECTION: &str = "Geral";
/// Section header shown above the recents.
pub const RECENTS_SECTION: &str = "Recentes";

// ---------------------------------------------------------------- fuzzy

pub(super) const SCORE_MATCH: i32 = 16;
pub(super) const BONUS_FIRST: i32 = 12;
pub(super) const BONUS_BOUNDARY: i32 = 10;
pub(super) const BONUS_CAMEL: i32 = 9;
pub(super) const BONUS_CONSECUTIVE: i32 = 6;
pub(super) const PENALTY_GAP_START: i32 = 5;
pub(super) const PENALTY_GAP_EXTENSION: i32 = 1;
pub(super) const PENALTY_LEADING: i32 = 1;
pub(super) const MAX_LEADING_PENALTY: i32 = 8;
/// A keyword match ranks a little below the same match in the title.
pub(super) const KEYWORD_PENALTY: i32 = 6;
pub(super) const NEG: i32 = i32::MIN / 4;
