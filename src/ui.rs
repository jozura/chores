//! Drawing of the app frame (tab bar, message line, help) and shared pieces.
//! Each feature draws its own body and footer (`chores::ui`, `recipes::ui`).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Screen, Tab};
use crate::widgets::line_edit::LineEdit;
use crate::{chores, foods, recipes};

const HELP: &[&str] = &[
    "Everywhere",
    "  1 2 3 4 / Tab       switch tabs: chores, completed chores, recipes, ingredients",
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
    };
    let mut lines: Vec<Line> = HELP
        .iter()
        .chain(screen_help)
        .map(|l| if l.starts_with(' ') { Line::from(*l) } else { Line::from(*l).bold() })
        .collect();
    lines.push(Line::from(format!("Database: {}", app.db.path().display())).dim());
    lines.push(Line::from("Food data: Fineli, Finnish Institute for Health and Welfare (THL), CC BY 4.0").dim());
    frame.render_widget(Paragraph::new(lines), area);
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
    fn renders_recipe_tree_and_autocomplete() {
        let mut h = Harness::with_foods();
        h.chars("3a").enter("Letut").enter("4");
        h.chars("maito").key(KeyCode::Enter).enter("5 dl");
        h.chars("mai");
        let s = screen(&mut h.app, 100, 14);
        let text = s.join("\n");
        assert!(s[2].contains("▾ Letut (1)") && s[2].contains("4 serv"), "{text}");
        assert!(s[3].contains("    Maito, rasvaton") && s[3].contains("5 dl") && s[3].contains("515"), "{text}");
        assert!(text.contains("Foods 1/2"), "popup with match count:\n{text}");
        assert!(text.contains("Milk, skimmed"), "English name shown as detail:\n{text}");
        assert!(s[13].starts_with("Ingredient for \"Letut\": mai"), "{}", s[13]);
    }
}
