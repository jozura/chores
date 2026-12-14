//! Drawing of the diary screen (placeholder; see `screen.rs`).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::model::{amount_text, day_title, week_title};
use super::screen::DiaryScreen;

pub fn status(screen: &DiaryScreen) -> String {
    week_title(screen.monday)
}

pub fn render_body(frame: &mut Frame, screen: &mut DiaryScreen, area: Rect) {
    let lines: Vec<Line> = screen
        .entries
        .iter()
        .map(|e| {
            Line::from(format!(
                "{} {:<9} {} {} ({:.0} kcal)",
                day_title(e.day),
                e.meal.title(),
                e.item.name(),
                amount_text(&e.amount),
                e.nutrients.kcal
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn render_footer(frame: &mut Frame, _screen: &DiaryScreen, area: Rect) {
    frame.render_widget(Line::from(" diary prototypes: git checkout diary/grid | diary/tree | diary/day").dim(), area);
}
