//! The shared chat model: [`ChatMessage`] and its parts, plus the locale
//! helpers every chat widget uses (time and date labels, file sizes).

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use iron_engine_core::locale::{fill, DateFormat, Locale, NumberFormat, TimeFormat, UiStrings};
use md3_design::motion::CalendarDate;

use iron_controls::image::ImageSource;

/// Who wrote a message.
#[derive(Debug, Clone, Default)]
pub struct ChatAuthor {
    /// Stable id of the author (groups consecutive messages).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Avatar image; `None` shows the initials of `name`.
    pub avatar: Option<Rc<ImageSource>>,
    /// The message is mine (trailing side, state icon, `primary_container`).
    pub is_me: bool,
}

impl ChatAuthor {
    /// Another person, by id and name.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            avatar: None,
            is_me: false,
        }
    }

    /// The local user, by id and name.
    pub fn me(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            is_me: true,
            ..Self::new(id, name)
        }
    }

    /// Avatar image (shown instead of the initials).
    pub fn with_avatar(mut self, avatar: ImageSource) -> Self {
        self.avatar = Some(Rc::new(avatar));
        self
    }
}

impl PartialEq for ChatAuthor {
    /// Avatars compare by identity (the same shared image).
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.is_me == other.is_me
            && same_image(self.avatar.as_ref(), other.avatar.as_ref())
    }
}

fn same_image(a: Option<&Rc<ImageSource>>, b: Option<&Rc<ImageSource>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

/// Local wall-clock time of a message (the app converts from its time zone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatTimestamp {
    /// Local calendar day.
    pub date: CalendarDate,
    /// Hour, 0..=23.
    pub hour: u8,
    /// Minute, 0..=59.
    pub minute: u8,
}

impl Default for ChatTimestamp {
    fn default() -> Self {
        Self::new(CalendarDate::new(1970, 1, 1), 0, 0)
    }
}

impl ChatTimestamp {
    /// A local day and time (hour and minute are clamped).
    pub fn new(date: CalendarDate, hour: u8, minute: u8) -> Self {
        Self {
            date,
            hour: hour.min(23),
            minute: minute.min(59),
        }
    }

    /// The time as the locale writes it ([`TimeFormat::short`]): `2:05 PM`
    /// in en-US, `09:05` in pt-BR, de-DE and fr-FR, `9:05` in es-ES and
    /// ja-JP.
    pub fn time_label(&self, locale: Locale) -> String {
        TimeFormat::short(locale).format(self.hour, self.minute)
    }
}

/// What a message says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatContent {
    /// Plain text.
    Text(String),
    /// Markdown, shown with `Md3Markdown`.
    Markdown(String),
}

impl Default for ChatContent {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl ChatContent {
    /// The source text (Markdown unrendered).
    pub fn text(&self) -> &str {
        match self {
            Self::Text(text) | Self::Markdown(text) => text,
        }
    }

    /// The text the reader sees: Markdown is read with `policy` and its
    /// marks (emphasis, link targets, fences) are left out, one line per
    /// block. Plain text is shown as it is.
    pub fn shown_text(&self, policy: &iron_text::ContentPolicy) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Markdown(markdown) => {
                let mut memo = iron_text::ParseMemo::default();
                let doc = iron_text::to_rich_text_reusing_with_policy(markdown, &mut memo, policy);
                let mut out = String::with_capacity(markdown.len());
                for (index, block) in doc.blocks.iter().enumerate() {
                    if index > 0 {
                        out.push('\n');
                    }
                    for span in &block.spans {
                        out.push_str(&span.text);
                    }
                }
                out
            }
        }
    }
}

/// Delivery state of a message I sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MessageState {
    /// On its way.
    Sending,
    /// Delivered.
    #[default]
    Sent,
    /// Read by the other side.
    Read,
    /// Not sent: the bubble offers "Retry".
    Failed,
}

impl MessageState {
    /// Material Symbol shown next to my messages.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Sending => "schedule",
            Self::Sent => "done",
            Self::Read => "done_all",
            Self::Failed => "error",
        }
    }

    /// Localized name of the state.
    pub fn label(self, strings: &UiStrings) -> &'static str {
        match self {
            Self::Sending => strings.chat_sending,
            Self::Sent => strings.chat_sent,
            Self::Read => strings.chat_read,
            Self::Failed => strings.chat_failed,
        }
    }
}

/// One reaction under a message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatReaction {
    /// The emoji.
    pub emoji: String,
    /// How many people reacted with it.
    pub count: u32,
    /// I am one of them (the chip shows selected).
    pub mine: bool,
}

impl ChatReaction {
    /// A reaction with its count and whether I reacted.
    pub fn new(emoji: impl Into<String>, count: u32, mine: bool) -> Self {
        Self {
            emoji: emoji.into(),
            count,
            mine,
        }
    }
}

/// What an attachment is, for its preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    /// An image: thumbnail.
    Image,
    /// A video: poster frame when given.
    Video,
    /// Any other file: an icon by type.
    File,
}

/// A file attached to a message (or to the composer, before sending).
#[derive(Debug, Clone, Default)]
pub struct AttachmentInfo {
    /// Stable id (passed to the callbacks).
    pub id: String,
    /// File name, with its extension.
    pub name: String,
    /// Size in bytes, when known.
    pub size: Option<u64>,
    /// MIME type, when known (`image/png`); else the extension decides.
    pub mime: Option<String>,
    /// Thumbnail of an image or poster frame of a video.
    pub preview: Option<Rc<ImageSource>>,
    /// Upload progress 0..=1 while uploading; `None` when done.
    pub progress: Option<f32>,
}

impl PartialEq for AttachmentInfo {
    /// Previews compare by identity (the same shared image).
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.size == other.size
            && self.mime == other.mime
            && self.progress == other.progress
            && same_image(self.preview.as_ref(), other.preview.as_ref())
    }
}

impl AttachmentInfo {
    /// An attachment by id and file name.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            ..Self::default()
        }
    }

    /// Size in bytes.
    pub fn with_size(mut self, bytes: u64) -> Self {
        self.size = Some(bytes);
        self
    }

    /// MIME type.
    pub fn with_mime(mut self, mime: impl Into<String>) -> Self {
        self.mime = Some(mime.into());
        self
    }

    /// Thumbnail (image) or poster frame (video).
    pub fn with_preview(mut self, preview: ImageSource) -> Self {
        self.preview = Some(Rc::new(preview));
        self
    }

    /// Upload progress 0..=1 (uploading).
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = Some(if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        });
        self
    }

    /// Lower-case extension of the name, without the dot.
    pub fn extension(&self) -> String {
        match self.name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    /// Image, video or other file, by MIME type, else by extension.
    pub fn kind(&self) -> AttachmentKind {
        if let Some(mime) = &self.mime {
            let mime = mime.to_ascii_lowercase();
            if mime.starts_with("image/") {
                return AttachmentKind::Image;
            }
            if mime.starts_with("video/") {
                return AttachmentKind::Video;
            }
            return AttachmentKind::File;
        }
        match self.extension().as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "heic" | "avif" => {
                AttachmentKind::Image
            }
            "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" => AttachmentKind::Video,
            _ => AttachmentKind::File,
        }
    }

    /// Material Symbol for the file type (by MIME type, else by extension).
    pub fn icon(&self) -> &'static str {
        match self.kind() {
            AttachmentKind::Image => return "image",
            AttachmentKind::Video => return "movie",
            AttachmentKind::File => {}
        }
        let mime = self.mime.as_deref().unwrap_or("").to_ascii_lowercase();
        if mime.starts_with("audio/") {
            return "audio_file";
        }
        let ext = self.extension();
        match (mime.as_str(), ext.as_str()) {
            ("application/pdf", _) | (_, "pdf") => "picture_as_pdf",
            (_, "zip" | "rar" | "7z" | "gz" | "tar") => "folder_zip",
            (_, "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac") => "audio_file",
            (_, "xls" | "xlsx" | "csv" | "ods") => "table_chart",
            (_, "ppt" | "pptx" | "odp" | "key") => "slideshow",
            (_, "rs" | "js" | "ts" | "py" | "json" | "html" | "css" | "xml" | "toml") => "code",
            (_, "doc" | "docx" | "txt" | "md" | "odt" | "rtf") => "description",
            _ if mime.starts_with("text/") => "description",
            _ => "draft",
        }
    }
}

/// A quoted message this one answers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatReply {
    /// Id of the quoted message.
    pub message_id: String,
    /// Its author's name.
    pub author: String,
    /// A short snippet of its text.
    pub snippet: String,
}

impl ChatReply {
    /// A quote of message `message_id` by `author`.
    pub fn new(
        message_id: impl Into<String>,
        author: impl Into<String>,
        snippet: impl Into<String>,
    ) -> Self {
        Self {
            message_id: message_id.into(),
            author: author.into(),
            snippet: snippet.into(),
        }
    }
}

/// One chat message, shared by every chat widget.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatMessage {
    /// Stable key (list identity, callbacks, unread marker).
    pub id: String,
    /// Who wrote it.
    pub author: ChatAuthor,
    /// When (local time).
    pub timestamp: ChatTimestamp,
    /// What it says.
    pub content: ChatContent,
    /// Delivery state (shown for my messages).
    pub state: MessageState,
    /// Reactions under the bubble.
    pub reactions: Vec<ChatReaction>,
    /// Files attached.
    pub attachments: Vec<AttachmentInfo>,
    /// The message this one answers, quoted above the bubble.
    pub reply_to: Option<ChatReply>,
}

impl ChatMessage {
    /// A plain-text message.
    pub fn text(
        id: impl Into<String>,
        author: ChatAuthor,
        timestamp: ChatTimestamp,
        text: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            author,
            timestamp,
            content: ChatContent::Text(text.into()),
            ..Self::default()
        }
    }

    /// A Markdown message.
    pub fn markdown(
        id: impl Into<String>,
        author: ChatAuthor,
        timestamp: ChatTimestamp,
        markdown: impl Into<String>,
    ) -> Self {
        Self {
            content: ChatContent::Markdown(markdown.into()),
            ..Self::text(id, author, timestamp, "")
        }
    }

    /// Delivery state.
    pub fn with_state(mut self, state: MessageState) -> Self {
        self.state = state;
        self
    }

    /// Reactions.
    pub fn with_reactions(mut self, reactions: Vec<ChatReaction>) -> Self {
        self.reactions = reactions;
        self
    }

    /// Attachments.
    pub fn with_attachments(mut self, attachments: Vec<AttachmentInfo>) -> Self {
        self.attachments = attachments;
        self
    }

    /// The quoted message this one answers.
    pub fn with_reply_to(mut self, reply: ChatReply) -> Self {
        self.reply_to = Some(reply);
        self
    }

    /// The accessible reading "author, time, text", with the text as shown
    /// (Markdown read under the default policy).
    pub fn accessible_label(&self, locale: Locale) -> String {
        self.accessible_label_with_policy(locale, &iron_text::ContentPolicy::default())
    }

    /// The accessible reading "author, time, text" with the text as shown
    /// under `policy`, the one the bubble renders Markdown with.
    pub fn accessible_label_with_policy(
        &self,
        locale: Locale,
        policy: &iron_text::ContentPolicy,
    ) -> String {
        format!(
            "{}, {}, {}",
            self.author.name,
            self.timestamp.time_label(locale),
            self.content.shown_text(policy)
        )
    }

    /// Stable hashed key of `id` (virtual list rows, accessibility ids).
    pub fn key(&self) -> u64 {
        hash_key(("chat-message", &self.id))
    }
}

pub(crate) fn hash_key(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Where a message sits in a run of consecutive messages from one author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupPosition {
    /// Alone (default): all corners round.
    #[default]
    Single,
    /// First of a run: avatar, name and time show.
    First,
    /// Inside a run.
    Middle,
    /// Last of a run.
    Last,
}

impl GroupPosition {
    /// From whether the previous and next messages share the author.
    pub fn from_neighbors(joins_previous: bool, joins_next: bool) -> Self {
        match (joins_previous, joins_next) {
            (false, false) => Self::Single,
            (false, true) => Self::First,
            (true, true) => Self::Middle,
            (true, false) => Self::Last,
        }
    }

    /// Avatar, name and time show (first of a run, or alone).
    pub fn starts_group(self) -> bool {
        matches!(self, Self::Single | Self::First)
    }
}

/// Civil days since 1970-01-01 (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(d: CalendarDate) -> i64 {
    let y = i64::from(d.year) - i64::from(d.month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(d.month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// UTC date from the system clock: only the default of "today"; apps in
/// another time zone pass their local day (`with_today`).
pub(crate) fn utc_today() -> CalendarDate {
    let days = (iron_engine_core::time::unix_time().as_secs() / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    CalendarDate::new(year.clamp(1, 9998), month, day)
}

/// "Today", "Yesterday" or the long local date of `date`, seen from `today`.
pub fn chat_date_label(date: CalendarDate, today: CalendarDate, locale: Locale) -> String {
    let strings = UiStrings::of(locale);
    match days_from_civil(today) - days_from_civil(date) {
        0 => strings.chat_today.to_owned(),
        1 => strings.chat_yesterday.to_owned(),
        _ => DateFormat::long(&locale.calendar()).format(date),
    }
}

/// A file size in the locale: `512 B`, `1,2 MB` (pt-BR), `1.2 MB` (en-US),
/// `1,2 Mo` (fr-FR).
///
/// Binary multiples (1 KB = 1024 B) with one decimal place at most, written
/// by the locale's [`NumberFormat`]; the unit symbols come from the locale's
/// [`UiStrings`] (`size_unit_b`, `size_unit_kb`, `size_unit_mb`,
/// `size_unit_gb`, `size_unit_tb`: o, Ko, Mo, Go, To in French). Sizes
/// above a petabyte stay in terabytes.
pub fn format_file_size(bytes: u64, locale: Locale) -> String {
    let strings = UiStrings::of(locale);
    let units = [
        strings.size_unit_b,
        strings.size_unit_kb,
        strings.size_unit_mb,
        strings.size_unit_gb,
        strings.size_unit_tb,
    ];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    let digits = if unit == 0 { 0 } else { 1 };
    let number = NumberFormat::for_locale(locale)
        .with_fraction_digits(0, digits)
        .format(value);
    let symbol = units.get(unit).copied().unwrap_or(strings.size_unit_b);
    format!("{number} {symbol}")
}

/// "{0} new messages" filled with `count`.
pub(crate) fn new_messages_label(strings: &UiStrings, count: usize) -> String {
    fill(strings.chat_new_messages_template, &[&count.to_string()])
}

/// The accessible name of a reaction chip ("👍: 3 reactions").
pub(crate) fn reaction_label(strings: &UiStrings, reaction: &ChatReaction) -> String {
    fill(
        strings.chat_reaction_template,
        &[reaction.emoji.as_str(), &reaction.count.to_string()],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_time_label_follows_the_locale_clock() {
        let at = |h, m| ChatTimestamp::new(CalendarDate::new(2026, 11, 4), h, m);
        assert_eq!(at(14, 5).time_label(Locale::EnUs), "2:05 PM");
        assert_eq!(at(0, 5).time_label(Locale::EnUs), "12:05 AM");
        assert_eq!(at(9, 5).time_label(Locale::PtBr), "09:05");
        assert_eq!(at(9, 5).time_label(Locale::DeDe), "09:05");
        assert_eq!(at(9, 5).time_label(Locale::FrFr), "09:05");
        assert_eq!(at(9, 5).time_label(Locale::EsEs), "9:05");
        assert_eq!(at(9, 5).time_label(Locale::JaJp), "9:05");
        assert_eq!(at(21, 40).time_label(Locale::JaJp), "21:40");
    }

    #[test]
    fn chat_markdown_label_reads_the_text_shown_not_the_source() {
        let at = ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 9, 0);
        let message = ChatMessage::markdown(
            "m1",
            ChatAuthor::new("ana", "Ana"),
            at,
            "**oi** [a](https://x)",
        );
        assert_eq!(message.accessible_label(Locale::EnUs), "Ana, 9:00 AM, oi a");
    }
}
