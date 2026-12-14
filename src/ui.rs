//! Drawing. Reads `App` state; the only thing it changes is the tables' scroll offset.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table};
use unicode_width::UnicodeWidthStr;

use crate::app::{ADD_FIELDS, App, InputKind, Mode, View};
use crate::model::{Chore, Field, STAMP_FORMAT, field_value};

const HELP: &[&str] = &[
    "Navigation",
    "  h j k l / arrows    move between cells;  g / G  first / last row",
    "  Tab                 switch between active and completed chores",
    "Active chores",
    "  a                   add a chore (Enter accepts each default, Esc cancels)",
    "  e                   edit the cell under the cursor",
    "  c / Space           complete; repeating chores come back due <repeat> from today",
    "  d                   delete",
    "Completed chores",
    "  u                   uncomplete (restore the chore and its old due date)",
    "  d                   delete the record",
    "Everywhere",
    "  s                   sort by the current column (again to reverse)",
    "  ?                   this help;  q / Ctrl-C  quit",
];

pub fn render(frame: &mut Frame, app: &mut App) {
    let [title, body, message, footer] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)])
            .areas(frame.area());
    render_title(frame, app, title);
    if app.mode == Mode::Help {
        render_help(frame, app, body);
    } else {
        render_table(frame, app, body);
    }
    render_message(frame, app, message);
    render_footer(frame, app, footer);
}

fn render_title(frame: &mut Frame, app: &App, area: Rect) {
    let tab = |label: String, on: bool| {
        let label = format!(" {label} ");
        if on { Span::from(label).reversed().bold() } else { Span::from(label).dim() }
    };
    let sort = app.sort[app.view.index()];
    let line = Line::from(vec![
        " Chores  ".bold(),
        tab(format!("Active ({})", app.store.chores.len()), app.view == View::Active),
        " ".into(),
        tab(format!("Completed ({})", app.store.done.len()), app.view == View::Done),
        format!("   sort: {} {}", sort.field.title(), arrow(sort.desc)).dim(),
    ]);
    frame.render_widget(line, area);
}

fn arrow(desc: bool) -> &'static str {
    if desc { "↓" } else { "↑" }
}

/// Column widths: fixed-size columns get what they need, the flexible one gets the rest.
fn widths(view: View, total: u16) -> Vec<Constraint> {
    // 1 for the row marker + 1 between each of the 5 columns.
    let spacing = 1 + 4;
    match view {
        View::Active => {
            let avail = total.saturating_sub(10 + 5 + 8 + spacing);
            let name = (avail * 2 / 5).clamp(avail.min(8), 30);
            [name, 10, 5, 8, avail - name].map(Constraint::Length).to_vec()
        }
        View::Done => {
            let name = total.saturating_sub(16 + 10 + 5 + 8 + spacing);
            [name, 16, 10, 5, 8].map(Constraint::Length).to_vec()
        }
    }
}

fn chore_cell(c: &Chore, field: Field, highlight_due: Option<chrono::NaiveDate>) -> Cell<'static> {
    let cell = Cell::from(field_value(c, field));
    match (field, c.due, highlight_due) {
        (Field::Due, Some(due), Some(today)) if due < today => cell.fg(Color::Red),
        (Field::Due, Some(due), Some(today)) if due == today => cell.fg(Color::Yellow),
        _ => cell,
    }
}

fn render_table(frame: &mut Frame, app: &mut App, area: Rect) {
    let view = app.view;
    let cols = view.columns();
    let sort = app.sort[view.index()];
    let today = app.today();

    let header = Row::new(cols.iter().map(|&f| {
        if sort.field == f { format!("{} {}", f.title(), arrow(sort.desc)) } else { f.title().to_string() }
    }))
    .style(Style::new().bold().underlined());

    let rows: Vec<Row> = match view {
        View::Active => app
            .store
            .chores
            .iter()
            .map(|c| Row::new(cols.iter().map(|&f| chore_cell(c, f, Some(today)))))
            .collect(),
        View::Done => app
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
    frame.render_stateful_widget(table, area, &mut app.tables[view.index()]);

    if empty && area.height > 2 {
        let text = match view {
            View::Active => "  No chores. Press a to add one.",
            View::Done => "  No completed chores yet.",
        };
        let row = Rect { y: area.y + 2, height: 1, ..area };
        frame.render_widget(Paragraph::new(text).dim(), row);
    }
}

fn render_help(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line> = HELP
        .iter()
        .map(|l| if l.starts_with(' ') { Line::from(*l) } else { Line::from(*l).bold() })
        .collect();
    lines.push(Line::from(format!("Database: {}", app.db.path().display())).dim());
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_message(frame: &mut Frame, app: &App, area: Rect) {
    if let Some(m) = &app.message {
        let color = if m.error { Color::Red } else { Color::Green };
        frame.render_widget(Line::from(m.text.as_str()).fg(color), area);
    }
}

fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    match &app.mode {
        Mode::Input(input) => {
            let prefix = match input.kind {
                InputKind::Add(_) => {
                    let step = ADD_FIELDS.iter().position(|f| *f == input.field).unwrap_or(0) + 1;
                    format!("New chore [{step}/{}] {}", ADD_FIELDS.len(), input.field.prompt())
                }
                InputKind::Edit(_) => format!("Edit {}", input.field.prompt()),
            };
            let x = area.x as usize + prefix.width() + input.line.cursor_width();
            let line = Line::from(vec![prefix.bold(), input.line.text().into()]);
            frame.render_widget(line, area);
            let x = x.min(area.right().saturating_sub(1) as usize) as u16;
            frame.set_cursor_position((x, area.y));
        }
        Mode::ConfirmDelete => {
            let name = app.selected_name().unwrap_or_default();
            frame.render_widget(Line::from(format!("Delete \"{name}\"? (y/n)")).yellow().bold(), area);
        }
        Mode::Help => frame.render_widget(Line::from("Press any key to close help").dim(), area),
        Mode::Normal => {
            let hints = match app.view {
                View::Active => " a add  e edit  c complete  d delete  s sort  Tab completed  ? help  q quit",
                View::Done => " u uncomplete  d delete  s sort  Tab active  ? help  q quit",
            };
            frame.render_widget(Line::from(hints).dim(), area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn renders_table_with_description_last() {
        let mut db = Db::open_in_memory();
        db.insert_chore(&Chore {
            name: "Tiskit äö".into(),
            description: "Kitchen".into(),
            ..Chore::draft(crate::model::parse_date("2026-12-14").unwrap())
        })
        .unwrap();
        let mut app = App::new(db).unwrap();
        let mut term = Terminal::new(TestBackend::new(80, 8)).unwrap();
        term.draw(|f| render(f, &mut app)).unwrap();
        let screen: Vec<String> = term
            .backend()
            .buffer()
            .content
            .chunks(80)
            .map(|row| row.iter().map(|c| c.symbol()).collect())
            .collect();
        let header = &screen[1];
        assert!(header.find("Due").unwrap() < header.find("Description").unwrap(), "{header}");
        assert!(screen[2].contains("Tiskit äö") && screen[2].contains("Kitchen"), "{}", screen[2]);
    }
}
