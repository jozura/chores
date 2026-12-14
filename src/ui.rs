//! Drawing of the app frame (tab bar, message line, help) and shared pieces.
//! Each feature draws its own body and footer (`chores::ui`, `recipes::ui`).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Screen, Tab};
use crate::widgets::line_edit::LineEdit;
use crate::{chores, diary, foods, recipes};

const HELP: &[&str] = &[
    "Everywhere",
    "  1-5 / Tab           switch tabs: chores, diary, recipes, ingredients, completed chores",
    "  h j k l / arrows    move between cells;  g / G  first / last row;  0 / $  first / last column",
    "  ?                   this help;  q / Ctrl-C  quit",
];

pub fn render(frame: &mut Frame, app: &mut App) {
    let [title, body, message, footer] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)])
            .areas(frame.area());
    render_tabs(frame, app, title);

    if app.help {
        render_help(frame, app, body);
        frame.render_widget(Line::from("Press any key to close help").dim(), footer);
    } else {
        match app.screen {
            Screen::Chores => {
                let today = app.now().date();
                chores::ui::render_body(frame, &mut app.chores, today, body);
                chores::ui::render_footer(frame, &app.chores, footer);
            }
            Screen::Recipes => {
                recipes::ui::render_body(frame, &mut app.recipes, body);
                recipes::ui::render_footer(frame, &app.recipes, footer);
            }
            Screen::Foods => {
                foods::ui::render_body(frame, &mut app.foods_screen, &app.foods, body);
                foods::ui::render_footer(frame, &app.foods_screen, &app.foods, footer);
            }
            Screen::Diary => {
                diary::ui::render_body(frame, &mut app.diary, body);
                diary::ui::render_footer(frame, &app.diary, footer);
            }
        }
    }

    if let Some(m) = &app.message {
        let color = if m.error { Color::Red } else { Color::Green };
        frame.render_widget(Line::from(m.text.as_str()).fg(color), message);
    }
}

fn render_tabs(frame: &mut Frame, app: &App, area: Rect) {
    let current = app.tab();
    let mut spans = vec![Span::from(" ")];
    for (i, tab) in Tab::ALL.into_iter().enumerate() {
        let count = match tab {
            Tab::Chores => app.chores.store.chores.len(),
            Tab::Completed => app.chores.store.done.len(),
            Tab::Recipes => app.recipes.recipes.len(),
            Tab::Ingredients => app.foods.all().iter().filter(|f| f.custom).count(),
            Tab::Diary => app.diary.entries.len(),
        };
        let label = match tab {
            Tab::Ingredients => format!(" {} {} ({count} own) ", i + 1, tab.title()),
            _ => format!(" {} {} ({count}) ", i + 1, tab.title()),
        };
        spans.push(if tab == current { Span::from(label).reversed().bold() } else { Span::from(label).dim() });
        spans.push(" ".into());
    }
    let status = match app.screen {
        Screen::Recipes => recipes::ui::status(&app.recipes),
        Screen::Foods => foods::ui::status(&app.foods_screen),
        Screen::Diary => diary::ui::status(&app.diary),
        Screen::Chores => chores::ui::status(&app.chores),
    };
    spans.push(format!("  {status}").dim());
    frame.render_widget(Line::from(spans), area);
}

fn render_help(frame: &mut Frame, app: &App, area: Rect) {
    let screen_help = match app.screen {
        Screen::Chores => chores::screen::HELP,
        Screen::Recipes => recipes::screen::HELP,
        Screen::Foods => foods::screen::HELP,
        Screen::Diary => diary::screen::HELP,
    };
    let mut lines: Vec<Line> = HELP
        .iter()
        .chain(screen_help)
        .map(|l| if l.starts_with(' ') { Line::from(*l) } else { Line::from(*l).bold() })
        .collect();
    lines.push(Line::from(format!("Database: {}", app.db.path().display())).dim());
    lines.push(
        Line::from("Food data: Finnish Institute for Health and Welfare, Fineli (fineli.fi), CC BY 4.0").dim(),
    );
    frame.render_widget(Paragraph::new(lines), area);
}

// ---------------------------------------------------------------- tables

/// A table cell before it's built: its text, alignment and style.
pub struct CellText {
    text: String,
    right: bool,
    style: Style,
}

/// A left-aligned cell.
pub fn left(text: impl Into<String>) -> CellText {
    CellText { text: text.into(), right: false, style: Style::new() }
}

/// A right-aligned cell (numbers).
pub fn right(text: impl Into<String>) -> CellText {
    CellText { text: text.into(), right: true, style: Style::new() }
}

impl CellText {
    pub fn style(mut self, style: impl Into<Style>) -> Self {
        self.style = style.into();
        self
    }
}

/// Put in front of the selected cell's text. Columns are sized to fit it.
pub const MARKER: &str = "|> ";

/// Builds a row. On the selected row, `marked` is the selected column: its text gets a bold
/// `MARKER` in front (the whole row is shown in reverse colours by `table`).
pub fn table_row(cells: Vec<CellText>, marked: Option<usize>) -> Row<'static> {
    Row::new(cells.into_iter().enumerate().map(|(i, c)| {
        let line = if marked == Some(i) {
            Line::from(vec![Span::from(MARKER).bold(), Span::from(c.text)])
        } else {
            Line::from(c.text)
        };
        let line = if c.right { line.right_aligned() } else { line };
        Cell::from(line).style(c.style)
    }))
}

/// The table look shared by every screen: the selected row in reverse colours.
pub fn table<'a>(rows: Vec<Row<'a>>, widths: Vec<Constraint>, header: Row<'a>) -> Table<'a> {
    Table::new(rows, widths).header(header).column_spacing(1).row_highlight_style(Style::new().reversed())
}

/// Draws `label` followed by an editable line, with the terminal cursor in it.
pub fn render_prompt(frame: &mut Frame, area: Rect, label: &str, line: &LineEdit) {
    let x = area.x as usize + label.width() + line.cursor_width();
    // An untouched initial value is shown highlighted: typing replaces it.
    let text = if line.is_pristine() { line.text().reversed() } else { line.text().into() };
    frame.render_widget(Line::from(vec![label.to_string().bold(), text]), area);
    let x = x.min(area.right().saturating_sub(1) as usize) as u16;
    frame.set_cursor_position((x, area.y));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::Harness;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyCode;

    fn screen(app: &mut App, w: u16, h: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render(f, app)).unwrap();
        let buf = term.backend().buffer();
        buf.content.chunks(w as usize).map(|row| row.iter().map(|c| c.symbol()).collect()).collect()
    }

    #[test]
    fn renders_chores_with_instructions_last() {
        let mut h = Harness::new();
        h.chars("aTiskit äö");
        for _ in crate::chores::screen::ADD_FIELDS {
            h.key(KeyCode::Enter);
        }
        let s = screen(&mut h.app, 80, 8);
        assert!(s[0].contains("1 Chores (1)") && s[0].contains("3 Recipes (0)"), "{}", s[0]);
        assert!(s[1].find("Due").unwrap() < s[1].find("Instructions").unwrap(), "{}", s[1]);
        assert!(s[2].contains("Tiskit äö") && !s[2].contains("[file]"), "{}", s[2]);

        h.chars("o");
        let req = h.app.edit_request.take().unwrap();
        h.app.finish_edit(req, Ok(crate::app::EditOutcome::Changed("Pese.".into())));
        let s = screen(&mut h.app, 80, 8);
        assert!(s[2].trim_end().ends_with("[file]"), "{}", s[2]);
    }

    #[test]
    fn selected_row_is_reversed_and_selected_cell_marked() {
        let mut h = Harness::new();
        h.chars("aTiskit");
        for _ in crate::chores::screen::ADD_FIELDS {
            h.key(KeyCode::Enter);
        }
        h.chars("l"); // the Due column
        let mut term = Terminal::new(TestBackend::new(80, 8)).unwrap();
        term.draw(|f| render(f, &mut h.app)).unwrap();
        let buf = term.backend().buffer();
        let line: String = (0..80).map(|x| buf[(x, 2)].symbol()).collect();
        assert!(line.starts_with("Tiskit") && line.contains("|> 2026-12-14 "), "{line}");
        let has = |x: u16, y: u16, m: ratatui::style::Modifier| buf[(x, y)].modifier.contains(m);
        use ratatui::style::Modifier;
        assert!((0..80).all(|x| has(x, 2, Modifier::REVERSED)), "whole row reversed");
        assert!(!has(0, 1, Modifier::REVERSED), "header not reversed");
        let at = line.find("|>").unwrap() as u16;
        assert!(has(at, 2, Modifier::BOLD) && has(at + 1, 2, Modifier::BOLD), "marker is bold");
        assert!(!has(at + 3, 2, Modifier::BOLD), "the value itself is not");
    }

    #[test]
    fn renders_recipe_tree_and_autocomplete() {
        let mut h = Harness::with_foods();
        h.chars("3a").enter("Letut").enter("4");
        h.chars("maito").key(KeyCode::Enter).enter("5 dl");
        h.chars("mai");
        let s = screen(&mut h.app, 120, 14);
        let text = s.join("\n");
        assert!(s[2].contains("▾ Letut (1)") && s[2].contains("4 serv"), "{text}");
        assert!(s[3].contains("    Maito, rasvaton") && s[3].contains("5 dl") && s[3].contains("515"), "{text}");
        assert!(text.contains("Foods 1/2"), "popup with match count:\n{text}");
        assert!(text.contains("Milk, skimmed"), "English name shown as detail:\n{text}");
        assert!(s[13].starts_with("Ingredient for \"Letut\": mai"), "{}", s[13]);
    }
}
