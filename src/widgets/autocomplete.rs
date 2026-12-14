//! A text input with a list of suggestions that updates as you type.
//!
//! The owner supplies the search function, so the same widget can pick foods,
//! recipes, etc.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState};

use super::line_edit::LineEdit;

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub id: i64,
    pub label: String,
    /// Shown dimmed after the label.
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Still editing.
    None,
    /// Enter on a suggestion.
    Accept(Suggestion),
    /// Esc or Ctrl-C.
    Cancel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Autocomplete {
    pub line: LineEdit,
    pub items: Vec<Suggestion>,
    pub selected: usize,
}

const PAGE: usize = 8;

impl Autocomplete {
    pub fn new(text: &str, search: impl Fn(&str) -> Vec<Suggestion>) -> Self {
        Autocomplete { items: search(text), line: LineEdit::new(text), selected: 0 }
    }

    pub fn selected(&self) -> Option<&Suggestion> {
        self.items.get(self.selected)
    }

    pub fn handle(&mut self, key: KeyEvent, search: impl Fn(&str) -> Vec<Suggestion>) -> Event {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.items.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => return Event::Cancel,
            KeyCode::Char('c') if ctrl => return Event::Cancel,
            KeyCode::Enter => return self.selected().cloned().map_or(Event::None, Event::Accept),
            KeyCode::Down | KeyCode::Tab => self.selected = (self.selected + 1).min(last),
            KeyCode::Char('n') if ctrl => self.selected = (self.selected + 1).min(last),
            KeyCode::Up | KeyCode::BackTab => self.selected = self.selected.saturating_sub(1),
            KeyCode::Char('p') if ctrl => self.selected = self.selected.saturating_sub(1),
            KeyCode::PageDown => self.selected = (self.selected + PAGE).min(last),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(PAGE),
            _ => {
                let before = self.line.text().to_string();
                self.line.handle(key);
                if self.line.text() != before {
                    self.items = search(self.line.text());
                    self.selected = 0;
                }
            }
        }
        Event::None
    }

    /// Rows the suggestion popup wants (up to 10 suggestions plus the border).
    pub fn popup_height(&self) -> u16 {
        self.items.len().clamp(1, 10) as u16 + 2
    }

    /// Draws the suggestion list in `area` (sized with `popup_height`).
    pub fn render_popup(&self, frame: &mut Frame, area: Rect, title: &str) {
        let width = area.width.min(90);
        if area.height < 3 || width < 10 {
            return;
        }
        let popup = Rect { width, ..area };
        let items: Vec<ListItem> = if self.items.is_empty() {
            let hint = if self.line.text().trim().is_empty() { "Type to search" } else { "No matches" };
            vec![ListItem::new(Span::from(hint).dim())]
        } else {
            self.items
                .iter()
                .map(|s| ListItem::new(Line::from(vec![Span::from(s.label.clone()), format!("  {}", s.detail).dim()])))
                .collect()
        };
        let count = if self.items.is_empty() { String::new() } else { format!(" {}/{}", self.selected + 1, self.items.len()) };
        let list = List::new(items)
            .block(Block::bordered().title(format!(" {title}{count} ")).title_bottom(" ↑↓ choose · Enter select · Esc done "))
            .highlight_style(Style::new().reversed())
            .highlight_symbol("› ");
        let mut state = ListState::default().with_selected((!self.items.is_empty()).then_some(self.selected));
        frame.render_widget(Clear, popup);
        frame.render_stateful_widget(list, popup, &mut state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(q: &str) -> Vec<Suggestion> {
        ["apple", "apricot", "banana"]
            .iter()
            .enumerate()
            .filter(|(_, s)| !q.is_empty() && s.contains(q))
            .map(|(i, s)| Suggestion { id: i as i64, label: s.to_string(), detail: String::new() })
            .collect()
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn type_choose_accept() {
        let mut ac = Autocomplete::new("", search);
        assert!(ac.items.is_empty());
        assert_eq!(ac.handle(key(KeyCode::Enter), search), Event::None, "nothing to accept");
        ac.handle(key(KeyCode::Char('a')), search);
        ac.handle(key(KeyCode::Char('p')), search);
        assert_eq!(ac.items.len(), 2);
        ac.handle(key(KeyCode::Down), search);
        ac.handle(key(KeyCode::Down), search);
        assert_eq!(ac.selected, 1, "stops at the last item");
        let Event::Accept(s) = ac.handle(key(KeyCode::Enter), search) else { panic!() };
        assert_eq!(s.label, "apricot");
    }

    #[test]
    fn typing_resets_selection_and_esc_cancels() {
        let mut ac = Autocomplete::new("a", search);
        ac.handle(key(KeyCode::Down), search);
        ac.handle(key(KeyCode::Char('n')), search);
        assert_eq!(ac.selected, 0);
        assert_eq!(ac.items[0].label, "banana");
        assert_eq!(ac.handle(key(KeyCode::Esc), search), Event::Cancel);
    }
}
