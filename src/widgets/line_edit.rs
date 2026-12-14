//! A minimal single-line text editor for prompts.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEdit {
    text: String,
    /// Byte offset, always on a char boundary.
    cursor: usize,
    /// The text is an untouched default/current value: typing replaces it
    /// (like selected text); moving the cursor keeps it for editing.
    pristine: bool,
}

impl LineEdit {
    /// Creates an editor with `text`, cursor at the end. Typing replaces the text.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.len();
        LineEdit { pristine: !text.is_empty(), text, cursor }
    }

    /// Whether the text is still the untouched initial value.
    pub fn is_pristine(&self) -> bool {
        self.pristine
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Display width of the text before the cursor.
    pub fn cursor_width(&self) -> usize {
        self.text[..self.cursor].width()
    }

    fn prev(&self) -> Option<usize> {
        self.text[..self.cursor].char_indices().next_back().map(|(i, _)| i)
    }

    fn next(&self) -> Option<usize> {
        self.text[self.cursor..].chars().next().map(|c| self.cursor + c.len_utf8())
    }

    pub fn handle(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let typing = matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete)
            && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if std::mem::take(&mut self.pristine) && typing {
            *self = LineEdit::default();
            if !matches!(key.code, KeyCode::Char(_)) {
                return;
            }
        }
        match key.code {
            KeyCode::Char('u') if ctrl => *self = LineEdit::default(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.text.len(),
            KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            KeyCode::Backspace => {
                if let Some(p) = self.prev() {
                    self.text.replace_range(p..self.cursor, "");
                    self.cursor = p;
                }
            }
            KeyCode::Delete => {
                if let Some(n) = self.next() {
                    self.text.replace_range(self.cursor..n, "");
                }
            }
            KeyCode::Left => self.cursor = self.prev().unwrap_or(self.cursor),
            KeyCode::Right => self.cursor = self.next().unwrap_or(self.cursor),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn edits_multibyte_text() {
        let mut e = LineEdit::new("äö");
        e.handle(key(KeyCode::Left)); // keeps the initial text for editing
        e.handle(key(KeyCode::Char('x')));
        assert_eq!(e.text(), "äxö");
        assert_eq!(e.cursor_width(), 2);
        e.handle(key(KeyCode::Backspace));
        e.handle(key(KeyCode::Backspace));
        assert_eq!(e.text(), "ö");
        e.handle(key(KeyCode::Delete));
        assert_eq!(e.text(), "");
        e.handle(key(KeyCode::Backspace));
        assert_eq!(e.text(), "");
    }

    #[test]
    fn typing_replaces_initial_value_but_arrows_keep_it() {
        let mut e = LineEdit::new("100 g");
        assert!(e.is_pristine());
        e.handle(key(KeyCode::Char('2')));
        assert_eq!(e.text(), "2");
        assert!(!e.is_pristine());

        let mut e = LineEdit::new("100 g");
        e.handle(key(KeyCode::Backspace));
        assert_eq!(e.text(), "", "Backspace clears the initial value");

        let mut e = LineEdit::new("100 g");
        e.handle(key(KeyCode::End));
        e.handle(key(KeyCode::Backspace));
        assert_eq!(e.text(), "100 ", "after moving the cursor, it edits normally");
    }

    #[test]
    fn ctrl_u_clears() {
        let mut e = LineEdit::new("2026-12-14");
        e.handle(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(e, LineEdit::default());
    }
}
