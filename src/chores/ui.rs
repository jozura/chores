//! Drawing of the chores screen.

use chrono::NaiveDate;
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table};

use super::model::{Chore, Field, STAMP_FORMAT, field_value};
use super::screen::{ADD_FIELDS, ChoresScreen, InputKind, Mode, View};
use crate::ui::render_prompt;

pub fn arrow(desc: bool) -> &'static str {
    if desc { "↓" } else { "↑" }
}

/// Extra text for the tab bar.
pub fn status(screen: &ChoresScreen) -> String {
    let sort = screen.sort[screen.view.index()];
    format!("sort: {} {}", sort.field.title(), arrow(sort.desc))
}

/// Column widths: fixed-size columns get what they need, the flexible one gets the rest.
fn widths(view: View, total: u16) -> Vec<Constraint> {
    // 1 for the row marker + 1 between each of the 5 columns.
    let spacing = 1 + 4;
    match view {
        View::Active => {
            let name = total.saturating_sub(10 + 5 + 8 + 12 + spacing);
            [name, 10, 5, 8, 12].map(Constraint::Length).to_vec()
        }
        View::Done => {
            let name = total.saturating_sub(16 + 10 + 5 + 8 + spacing);
            [name, 16, 10, 5, 8].map(Constraint::Length).to_vec()
        }
    }
}

fn chore_cell(c: &Chore, field: Field, highlight_due: Option<NaiveDate>) -> Cell<'static> {
    if field == Field::Instructions {
        return Cell::from(if c.instructions.trim().is_empty() { "" } else { "[file]" });
    }
    let cell = Cell::from(field_value(c, field));
    match (field, c.due, highlight_due) {
        (Field::Due, Some(due), Some(today)) if due < today => cell.fg(Color::Red),
        (Field::Due, Some(due), Some(today)) if due == today => cell.fg(Color::Yellow),
        _ => cell,
    }
}

pub fn render_body(frame: &mut Frame, screen: &mut ChoresScreen, today: NaiveDate, area: Rect) {
    let view = screen.view;
    let cols = view.columns();
    let sort = screen.sort[view.index()];

    let header = Row::new(cols.iter().map(|&f| {
        if sort.field == f { format!("{} {}", f.title(), arrow(sort.desc)) } else { f.title().to_string() }
    }))
    .style(Style::new().bold().underlined());

    let rows: Vec<Row> = match view {
        View::Active => screen
            .store
            .chores
            .iter()
            .map(|c| Row::new(cols.iter().map(|&f| chore_cell(c, f, Some(today)))))
            .collect(),
        View::Done => screen
            .store
            .done
            .iter()
            .map(|d| {
                Row::new(cols.iter().map(|&f| match f {
                    Field::Completed => Cell::from(d.completed_at.format(STAMP_FORMAT).to_string()),
                    f => chore_cell(&d.chore, f, None),
                }))
            })
            .collect(),
    };
    let empty = rows.is_empty();

    let table = Table::new(rows, widths(view, area.width))
        .header(header)
        .column_spacing(1)
        .highlight_symbol("›")
        .highlight_spacing(HighlightSpacing::Always)
        .row_highlight_style(Style::new().bold())
        .cell_highlight_style(Style::new().reversed().bold());
    frame.render_stateful_widget(table, area, &mut screen.tables[view.index()]);

    if empty && area.height > 2 {
        let text = match view {
            View::Active => "  No chores. Press a to add one.",
            View::Done => "  No completed chores yet.",
        };
        let row = Rect { y: area.y + 2, height: 1, ..area };
        frame.render_widget(Paragraph::new(text).dim(), row);
    }
}

pub fn render_footer(frame: &mut Frame, screen: &ChoresScreen, area: Rect) {
    match &screen.mode {
        Mode::Input(input) => {
            let prefix = match input.kind {
                InputKind::Add(_) => {
                    let step = ADD_FIELDS.iter().position(|f| *f == input.field).unwrap_or(0) + 1;
                    format!("New chore [{step}/{}] {}", ADD_FIELDS.len(), input.field.prompt())
                }
                InputKind::Edit(_) => format!("Edit {}", input.field.prompt()),
            };
            render_prompt(frame, area, &prefix, &input.line);
        }
        Mode::ConfirmDelete => {
            let name = screen.selected_name().unwrap_or_default();
            frame.render_widget(Line::from(format!("Delete \"{name}\"? (y/n)")).yellow().bold(), area);
        }
        Mode::Normal => {
            let hints = match screen.view {
                View::Active => " a add  e edit  o instructions  c complete  d delete  s sort  1-4 tabs  ? help  q quit",
                View::Done => " u uncomplete  o instructions  d delete  s sort  1-4 tabs  ? help  q quit",
            };
            frame.render_widget(Line::from(hints).dim(), area);
        }
    }
}
