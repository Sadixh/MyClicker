//! Caret and selection logic for single-line text fields. Pure logic with no
//! Windows dependency, so it is unit tested.
//!
//! Positions are counted in `char`s.

/// Which characters a field accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Digits and one decimal separator (`.` or `,`).
    Decimal,
    /// Digits only.
    Integer,
    /// Digits with an optional leading minus sign.
    Signed,
    /// Any printable text.
    Text,
}

impl Filter {
    pub fn accepts(self, c: char) -> bool {
        match self {
            Filter::Decimal => c.is_ascii_digit() || c == '.' || c == ',',
            Filter::Integer => c.is_ascii_digit(),
            Filter::Signed => c.is_ascii_digit() || c == '-' || c == '\u{2212}',
            Filter::Text => !c.is_control(),
        }
    }
}

/// Caret (`cursor`) and selection anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextEdit {
    pub cursor: usize,
    pub anchor: usize,
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn byte_at(s: &str, idx: usize) -> usize {
    s.char_indices().nth(idx).map_or(s.len(), |(b, _)| b)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl TextEdit {
    /// Caret at the end, nothing selected.
    pub fn at_end(text: &str) -> TextEdit {
        let n = char_len(text);
        TextEdit { cursor: n, anchor: n }
    }

    /// Everything selected.
    pub fn select_all_of(text: &str) -> TextEdit {
        TextEdit { cursor: char_len(text), anchor: 0 }
    }

    pub fn has_selection(&self) -> bool {
        self.cursor != self.anchor
    }

    /// (start, end) of the selection.
    pub fn range(&self) -> (usize, usize) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    /// Keeps positions inside the text (after the text changed underneath).
    pub fn clamp(&mut self, text: &str) {
        let n = char_len(text);
        self.cursor = self.cursor.min(n);
        self.anchor = self.anchor.min(n);
    }

    pub fn select_all(&mut self, text: &str) {
        *self = TextEdit::select_all_of(text);
    }

    pub fn selected<'a>(&self, text: &'a str) -> &'a str {
        let (a, b) = self.range();
        &text[byte_at(text, a)..byte_at(text, b)]
    }

    fn set(&mut self, pos: usize, extend: bool) {
        self.cursor = pos;
        if !extend {
            self.anchor = pos;
        }
    }

    fn word_left(text: &str, from: usize) -> usize {
        let chars: Vec<char> = text.chars().collect();
        let mut i = from.min(chars.len());
        while i > 0 && !is_word(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(chars[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_right(text: &str, from: usize) -> usize {
        let chars: Vec<char> = text.chars().collect();
        let mut i = from.min(chars.len());
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
        while i < chars.len() && !is_word(chars[i]) {
            i += 1;
        }
        i
    }

    pub fn left(&mut self, text: &str, extend: bool, word: bool) {
        let pos = if word {
            Self::word_left(text, self.cursor)
        } else if self.has_selection() && !extend {
            self.range().0
        } else {
            self.cursor.saturating_sub(1)
        };
        self.set(pos, extend);
    }

    pub fn right(&mut self, text: &str, extend: bool, word: bool) {
        let n = char_len(text);
        let pos = if word {
            Self::word_right(text, self.cursor)
        } else if self.has_selection() && !extend {
            self.range().1
        } else {
            (self.cursor + 1).min(n)
        };
        self.set(pos, extend);
    }

    pub fn home(&mut self, extend: bool) {
        self.set(0, extend);
    }

    pub fn end(&mut self, text: &str, extend: bool) {
        self.set(char_len(text), extend);
    }

    /// Places the caret (e.g. from a mouse click).
    pub fn place(&mut self, text: &str, pos: usize, extend: bool) {
        self.set(pos.min(char_len(text)), extend);
    }

    fn delete_range(&mut self, text: &mut String, a: usize, b: usize) {
        let (ba, bb) = (byte_at(text, a), byte_at(text, b));
        text.replace_range(ba..bb, "");
        self.cursor = a;
        self.anchor = a;
    }

    /// Inserts `input` (filtered) over the selection. Returns whether the
    /// text changed. Characters beyond `max_chars` are dropped.
    pub fn insert(&mut self, text: &mut String, input: &str, filter: Filter, max_chars: usize) -> bool {
        let accepted: String = input.chars().filter(|&c| filter.accepts(c)).collect();
        let had_selection = self.has_selection();
        if accepted.is_empty() && !had_selection {
            return false;
        }
        let (a, b) = self.range();
        let room = max_chars.saturating_sub(char_len(text) - (b - a));
        let accepted: String = accepted.chars().take(room).collect();
        if accepted.is_empty() && !had_selection {
            return false;
        }
        self.delete_range(text, a, b);
        let at = byte_at(text, a);
        text.insert_str(at, &accepted);
        let pos = a + char_len(&accepted);
        self.cursor = pos;
        self.anchor = pos;
        true
    }

    pub fn backspace(&mut self, text: &mut String, word: bool) -> bool {
        if self.has_selection() {
            let (a, b) = self.range();
            self.delete_range(text, a, b);
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let from = if word { Self::word_left(text, self.cursor) } else { self.cursor - 1 };
        let to = self.cursor;
        self.delete_range(text, from, to);
        true
    }

    pub fn delete(&mut self, text: &mut String, word: bool) -> bool {
        if self.has_selection() {
            let (a, b) = self.range();
            self.delete_range(text, a, b);
            return true;
        }
        let n = char_len(text);
        if self.cursor >= n {
            return false;
        }
        let to = if word { Self::word_right(text, self.cursor) } else { self.cursor + 1 };
        let from = self.cursor;
        self.delete_range(text, from, to);
        true
    }

    /// Removes and returns the selection.
    pub fn cut(&mut self, text: &mut String) -> Option<String> {
        if !self.has_selection() {
            return None;
        }
        let s = self.selected(text).to_string();
        let (a, b) = self.range();
        self.delete_range(text, a, b);
        Some(s)
    }
}

/// UTF-16 offset of char index `idx` (DirectWrite positions are UTF-16).
pub fn utf16_offset(text: &str, idx: usize) -> usize {
    text.chars().take(idx).map(char::len_utf16).sum()
}

/// Char index of UTF-16 offset `off`.
pub fn char_index_of_utf16(text: &str, off: usize) -> usize {
    let mut acc = 0;
    for (i, c) in text.chars().enumerate() {
        if acc >= off {
            return i;
        }
        acc += c.len_utf16();
    }
    char_len(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_filtering() {
        let mut t = String::new();
        let mut e = TextEdit::default();
        assert!(e.insert(&mut t, "1a2", Filter::Integer, 15));
        assert_eq!(t, "12");
        assert!(!e.insert(&mut t, "x", Filter::Integer, 15));
        assert!(e.insert(&mut t, ".5", Filter::Decimal, 15));
        assert_eq!(t, "12.5");
        assert_eq!(e.cursor, 4);
    }

    #[test]
    fn max_length_is_enforced() {
        let mut t = "1234".to_string();
        let mut e = TextEdit::at_end(&t);
        e.insert(&mut t, "5678", Filter::Integer, 6);
        assert_eq!(t, "123456");
        // Replacing a selection frees room.
        e.select_all(&t);
        e.insert(&mut t, "9", Filter::Integer, 6);
        assert_eq!(t, "9");
    }

    #[test]
    fn selection_replace_and_delete() {
        let mut t = "hello world".to_string();
        let mut e = TextEdit::at_end(&t);
        e.left(&t, true, true);
        assert_eq!(e.selected(&t), "world");
        e.insert(&mut t, "there", Filter::Text, 40);
        assert_eq!(t, "hello there");
        e.backspace(&mut t, true);
        assert_eq!(t, "hello ");
        e.home(false);
        e.delete(&mut t, false);
        assert_eq!(t, "ello ");
        e.select_all(&t);
        assert_eq!(e.cut(&mut t).as_deref(), Some("ello "));
        assert!(t.is_empty());
        assert!(!e.backspace(&mut t, false));
        assert!(!e.delete(&mut t, false));
    }

    #[test]
    fn arrows_collapse_selection() {
        let t = "abcd".to_string();
        let mut e = TextEdit { cursor: 3, anchor: 1 };
        e.left(&t, false, false);
        assert_eq!((e.cursor, e.anchor), (1, 1));
        let mut e = TextEdit { cursor: 1, anchor: 3 };
        e.right(&t, false, false);
        assert_eq!((e.cursor, e.anchor), (3, 3));
        e.right(&t, true, false);
        assert_eq!((e.cursor, e.anchor), (4, 3));
        e.end(&t, false);
        e.right(&t, false, false);
        assert_eq!(e.cursor, 4);
    }

    #[test]
    fn non_ascii_and_utf16() {
        let mut t = "é😀x".to_string();
        let mut e = TextEdit::at_end(&t);
        e.backspace(&mut t, false);
        assert_eq!(t, "é😀");
        assert_eq!(utf16_offset(&t, 2), 3);
        assert_eq!(char_index_of_utf16(&t, 3), 2);
        assert_eq!(char_index_of_utf16(&t, 1), 1);
        e.left(&t, false, false);
        e.insert(&mut t, "−", Filter::Signed, 10);
        assert_eq!(t, "é−😀");
    }

    #[test]
    fn clamp_after_external_change() {
        let mut e = TextEdit { cursor: 10, anchor: 8 };
        e.clamp("abc");
        assert_eq!((e.cursor, e.anchor), (3, 3));
    }
}
