//! Drawing of the ingredients screen.

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table, TableState};

use super::model::{Nutrient, format_measures};
use super::screen::{ADD_FIELDS, COLUMNS, FoodsScreen, Mode, Prompt};
use super::search::FoodIndex;
use crate::ui::render_prompt;

/// Extra text for the tab bar.
pub fn status(screen: &FoodsScreen) -> String {
    let mut s = format!("per 100 g · {} shown · {}", screen.visible.len(), screen.filter.title());
    if !screen.query.is_empty() {
        s.push_str(&format!(" · search: {}", screen.query));
    }
    s
}

fn widths(total: u16) -> Vec<Constraint> {
    // Source, kcal, Protein, Carbs, Fat, Fibre, Salt, Measures, Used; plus the marker and 9 gaps.
    let fixed = [6, 5, 7, 6, 5, 6, 5, 22, 4];
    let name = total.saturating_sub(fixed.iter().sum::<u16>() + 1 + 9).max(12);
    std::iter::once(name).chain(fixed).map(Constraint::Length).collect()
}

fn number(text: String) -> Cell<'static> {
    Cell::from(Line::from(text).right_aligned())
}

pub fn render_body(frame: &mut Frame, screen: &mut FoodsScreen, foods: &FoodIndex, area: Rect) {
    let header = Row::new(COLUMNS.iter().enumerate().map(|(i, &t)| {
        if (2..=7).contains(&i) || i == 9 { Cell::from(Line::from(t).right_aligned()) } else { Cell::from(t) }
    }))
    .style(Style::new().bold().underlined());

    // Thousands of foods: build only the rows that fit, scrolling to keep the cursor visible.
    let height = usize::from(area.height.saturating_sub(1)).max(1);
    let selected = screen.row();
    let offset = screen.table.offset_mut();
    if selected < *offset {
        *offset = selected;
    } else if selected >= *offset + height {
        *offset = selected + 1 - height;
    }
    *offset = (*offset).min(screen.visible.len().saturating_sub(height));
    let offset = *offset;

    let rows: Vec<Row> = screen.visible[offset..(offset + height).min(screen.visible.len())]
        .iter()
        .filter_map(|id| foods.get(*id))
        .map(|f| {
            let source = if f.custom { Cell::from("own").green() } else { Cell::from("Fineli").dim() };
            let mut cells = vec![Cell::from(f.name.clone()), source];
            cells.extend(Nutrient::ALL.map(|n| number(n.format(f.per_100g.get(n)))));
            cells.push(Cell::from(format_measures(&f.units)));
            cells.push(number(if f.used > 0 { f.used.to_string() } else { String::new() }));
            if f.archived { Row::new(cells).dim() } else { Row::new(cells) }
        })
        .collect();
    let empty = rows.is_empty();

    let table = Table::new(rows, widths(area.width))
        .header(header)
        .column_spacing(1)
        .highlight_symbol("›")
        .highlight_spacing(HighlightSpacing::Always)
        .row_highlight_style(Style::new().bold())
        .cell_highlight_style(Style::new().reversed().bold());
    let mut window =
        TableState::default().with_selected(selected.checked_sub(offset)).with_selected_column(screen.table.selected_column());
    frame.render_stateful_widget(table, area, &mut window);

    if empty && area.height > 2 {
        let text = if screen.query.is_empty() && foods.is_empty() {
            "  No foods. Press a to add your own."
        } else {
            "  No foods match. Esc clears the search, f changes the filter."
        };
        frame.render_widget(Paragraph::new(text).dim(), Rect { y: area.y + 2, height: 1, ..area });
    }
}

pub fn render_footer(frame: &mut Frame, screen: &FoodsScreen, foods: &FoodIndex, area: Rect) {
    match &screen.mode {
        Mode::Normal => {
            let hints = " / search  f filter  a add own  c copy as own  e edit  d delete  ? help";
            frame.render_widget(Line::from(hints).dim(), area);
        }
        Mode::Search(line) => render_prompt(frame, area, "Search: ", line),
        Mode::ConfirmDelete => {
            let name = screen.selected_id().and_then(|id| foods.get(id)).map_or("", |f| f.name.as_str());
            frame.render_widget(Line::from(format!("Delete own food \"{name}\"? (y/n)")).yellow().bold(), area);
        }
        Mode::Input { prompt, line } => {
            let label = match prompt {
                Prompt::Add { field, .. } => {
                    let step = ADD_FIELDS.iter().position(|f| f == field).unwrap_or(0) + 1;
                    format!("New food [{step}/{}] {}", ADD_FIELDS.len(), field.prompt())
                }
                Prompt::Edit { field, .. } => format!("Edit {}", field.prompt()),
                Prompt::CopyName { .. } => "Name for your copy: ".to_string(),
            };
            render_prompt(frame, area, &label, line);
        }
    }
}
