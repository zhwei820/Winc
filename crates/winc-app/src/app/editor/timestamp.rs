//! 正文中的 Unix 时间戳：鼠标停在 10、13、16、19 位的整数（秒、毫秒、微秒、纳秒）或带小数的
//! 10 位秒数上时，提示对应的 UTC 时间和本机时区的时间。

use std::ops::Range;

use cpui_render::Rect;
use winc_i18n::t;

use super::*;
use crate::app::git::log::time::{civil_from_days, days_from_civil};

/// 在鼠标所指字符两侧读取的字符数：容得下最长的写法（10 位秒数带 9 位小数）。
///
/// 数字串碰到读取窗口的边缘时不算时间戳，读取量不随行长增长。
const WINDOW: usize = 24;

/// 一个时间戳。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Epoch {
    /// 从 1970-01-01 00:00:00 UTC 起的整秒数。
    secs: i64,
    /// 秒以下的数字，按原文的位数显示；整秒时为空。
    frac: String,
}

impl Epoch {
    /// 提示的文字：一行 UTC 时间，一行本机时区的时间及其与 UTC 的差。
    pub(crate) fn describe(&self) -> String {
        let (y, mo, d, h, mi, s) = crate::system::local_time_at(self.secs);
        let local = days_from_civil(y.into(), mo.into(), d.into()) * 86_400
            + i64::from(h * 3600 + mi * 60 + s);
        let offset = local - self.secs;
        let utc = t!("editor-timestamp-utc", time = self.text(0));
        let local = t!(
            "editor-timestamp-local",
            time = self.text(offset),
            offset = offset_text(offset)
        );
        format!("{utc}\n{local}")
    }

    /// 在与 UTC 差 `offset` 秒的时区里的写法「2026-12-10 08:00:00.123」。
    fn text(&self, offset: i64) -> String {
        let at = self.secs + offset;
        let (days, secs) = (at.div_euclid(86_400), at.rem_euclid(86_400));
        let (y, m, d) = civil_from_days(days);
        let (h, mi, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
        let mut text = format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}");
        if !self.frac.is_empty() {
            text.push('.');
            text.push_str(&self.frac);
        }
        text
    }
}

/// 与 UTC 的差的写法「UTC+08:00」。
fn offset_text(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.abs() / 60;
    format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// `line` 中第 `col` 个字符所在的时间戳：在 `line` 中的字符范围及其值。
///
/// 时间戳是不以 0 开头的 10、13、16、19 位整数（秒、毫秒、微秒、纳秒），或带小数的 10 位秒数；
/// 两侧紧挨着字母、数字或下划线的不算（排除哈希值、标识符中的数字），多于一个小数点的不算
/// （版本号、地址）。末尾的句点不算在内。
pub(crate) fn epoch_at(line: &[char], col: usize) -> Option<(Range<usize>, Epoch)> {
    let numeric = |c: &char| c.is_ascii_digit() || *c == '.';
    if !line.get(col).is_some_and(numeric) {
        return None;
    }
    let mut start = col;
    while start > 0 && numeric(&line[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < line.len() && numeric(&line[end]) {
        end += 1;
    }
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    if (start > 0 && word(&line[start - 1])) || line.get(end).is_some_and(word) {
        return None;
    }
    while end > start && line[end - 1] == '.' {
        end -= 1;
    }
    if !(start..end).contains(&col) || line[start] == '.' {
        return None;
    }
    let text: String = line[start..end].iter().collect();
    let (int, frac) = match text.split_once('.') {
        Some((int, frac)) if int.len() == 10 && !frac.contains('.') => (int, frac),
        Some(_) => return None,
        None => (text.as_str(), ""),
    };
    if !matches!(int.len(), 10 | 13 | 16 | 19) || int.starts_with('0') {
        return None;
    }
    let value: u64 = int.parse().ok()?;
    let digits = int.len() - 10;
    let scale = 10u64.pow(digits as u32);
    let frac = match digits {
        0 => frac.chars().take(9).collect(),
        _ => format!("{:0digits$}", value % scale),
    };
    let secs = i64::try_from(value / scale).ok()?;
    Some((start..end, Epoch { secs, frac }))
}

impl App {
    /// 窗口坐标 (`x`, `y`)（逻辑像素）处的时间戳：在当前文档中的起止位置（字符偏移）及其值。
    pub(in crate::app) fn timestamp_at(&self, x: f32, y: f32) -> Option<(usize, usize, Epoch)> {
        if self.combined_active() {
            return None;
        }
        let doc = self.editor.active().filter(|doc| doc.shows_text())?;
        // `pos_at` 取最近的光标位置；左移半格后得到鼠标所在的字符。
        let under = self.pos_at(x - self.metrics.cell / 2.0, y)?;
        let text = doc.text();
        let (line, col) = text.pos_to_line_col(under);
        let len = text.line_len(line);
        if col >= len {
            return None;
        }
        let (from, to) = (col.saturating_sub(WINDOW), (col + WINDOW + 1).min(len));
        let start = under - col + from;
        let chars: Vec<char> = doc.text_range(start, under - col + to)?.chars().collect();
        let (range, epoch) = epoch_at(&chars, col - from)?;
        if (range.start == 0 && from > 0) || (range.end == chars.len() && to < len) {
            return None;
        }
        Some((start + range.start, start + range.end, epoch))
    }

    /// 鼠标所指时间戳的提示：挂在时间戳上的矩形和提示文字。
    pub(crate) fn timestamp_tip(&self) -> Option<(Rect, String)> {
        let (x, y) = self.pointer.mouse;
        let (from, to, epoch) = self.timestamp_at(x, y)?;
        let (left, top) = self.anchor_point(from)?;
        let width = (to - from) as f32 * self.metrics.cell;
        let anchor = Rect::new(left, top, width, self.fonts.line_height);
        Some((anchor, epoch.describe()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: &str, col: usize) -> Option<(Range<usize>, String)> {
        let chars: Vec<char> = line.chars().collect();
        epoch_at(&chars, col).map(|(range, epoch)| (range, epoch.text(0)))
    }

    #[test]
    fn recognizes_seconds_and_finer_units() {
        let utc = "2026-12-10 08:00:00";
        assert_eq!(at("1796889600", 3), Some((0..10, utc.to_owned())));
        assert_eq!(
            at("t=1796889600123,", 5),
            Some((2..15, format!("{utc}.123")))
        );
        assert_eq!(
            at("1796889600000001", 0),
            Some((0..16, format!("{utc}.000001")))
        );
        assert_eq!(
            at("1796889600123456789", 18),
            Some((0..19, format!("{utc}.123456789")))
        );
        assert_eq!(
            at("at 1796889600.5.", 14),
            Some((3..15, format!("{utc}.5")))
        );
    }

    #[test]
    fn ignores_other_numbers() {
        // 位数不对、以 0 开头、贴着字母、版本号、指在末尾的句点上。
        assert_eq!(at("12345678901", 0), None);
        assert_eq!(at("0796889600", 0), None);
        assert_eq!(at("a1796889600", 3), None);
        assert_eq!(at("1796889600_x", 3), None);
        assert_eq!(at("1796889600.1.2", 3), None);
        assert_eq!(at("1796889600123.5", 3), None);
        assert_eq!(at("1796889600.", 10), None);
        assert_eq!(at("1796889600 ", 10), None);
    }

    #[test]
    fn offset_is_written_in_hours_and_minutes() {
        assert_eq!(offset_text(8 * 3600), "UTC+08:00");
        assert_eq!(offset_text(-(3 * 3600 + 30 * 60)), "UTC-03:30");
        assert_eq!(offset_text(0), "UTC+00:00");
        let epoch = Epoch {
            secs: 1_796_889_600,
            frac: String::new(),
        };
        assert_eq!(epoch.text(8 * 3600), "2026-12-10 16:00:00");
    }
}
