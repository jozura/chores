//! Drawing of the ingredients screen.

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Cell, Paragraph, Row, TableState};

use super::model::{Nutrient, format_measures};
use super::screen::{ADD_FIELDS, COLUMNS, FoodsScreen, Mode, Prompt};
use super::search::FoodIndex;
use crate::ui::{left, render_prompt, right, table, table_row};

/// Extra text for the tab bar.
pub fn status(screen: &FoodsScreen) -> String {
    let mut s = format!("per 100 g · {} shown · {}", screen.visible.len(), screen.filter.title());
    if !screen.query.is_empty() {
        s.push_str(&format!(" · search: {}", screen.query));
    }
    s
}

fn widths(total: u16) -> Vec<Constraint> {
    // Source, kcal, Protein, Carbs, Fat, Fibre, Salt, Measures, Used; plus 9 gaps.
    // Each fits its widest value per 100 g plus the "|> " marker of the selected cell.
    let fixed = [9, 6, 8, 8, 8, 7, 7, 9, 4];
    let name = total.saturating_sub(fixed.iter().sum::<u16>() + 9).max(12);
    std::iter::once(name).chain(fixed).map(Constraint::Length).collect()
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

    let col = screen.col();
    let rows: Vec<Row> = screen.visible[offset..(offset + height).min(screen.visible.len())]
        .iter()
        .enumerate()
        .filter_map(|(i, id)| foods.get(*id).map(|f| (offset + i == selected, f)))
        .map(|(is_selected, f)| {
            let source = if f.custom { left("own").style(Color::Green) } else { left("Fineli").style(Modifier::DIM) };
            let mut cells = vec![left(f.name.clone()), source];
            cells.extend(Nutrient::ALL.map(|n| right(n.format(f.per_100g.get(n)))));
            cells.push(left(if format_measures(&f.units).is_empty() { "" } else { "[file]" }));
            cells.push(right(if f.used > 0 { f.used.to_string() } else { String::new() }));
            let row = table_row(cells, is_selected.then_some(col));
            if f.archived { row.dim() } else { row }
        })
        .collect();
    let empty = rows.is_empty();

    let table = table(rows, widths(area.width), header);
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
            let hints = " / search  f filter  a add own  c copy as own  e edit  o measures  d delete  ? help";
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
