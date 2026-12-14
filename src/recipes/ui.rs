//! Drawing of the recipes screen.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table};

use crate::foods::model::{Nutrients, available_units};
use super::screen::{COLUMNS, Mode, Prompt, RecipesScreen, RowRef, Target};
use crate::ui::render_prompt;

/// Extra text for the tab bar.
pub fn status(screen: &RecipesScreen) -> String {
    format!("nutrition: {}", if screen.per_serving { "per serving" } else { "per recipe" })
}

fn widths(total: u16) -> Vec<Constraint> {
    // Amount, g, kcal, Protein, Carbs, Fat, Fibre, Salt, Instructions; plus the marker and 9 gaps.
    let fixed = [10, 6, 6, 7, 6, 5, 6, 5, 12];
    let name = total.saturating_sub(fixed.iter().sum::<u16>() + 1 + 9).max(10);
    std::iter::once(name).chain(fixed).map(Constraint::Length).collect()
}

fn number(text: String) -> Cell<'static> {
    Cell::from(Line::from(text).right_aligned())
}

fn value_cells(grams: f64, n: Nutrients) -> [Cell<'static>; 7] {
    [
        number(format!("{grams:.0}")),
        number(format!("{:.0}", n.kcal)),
        number(format!("{:.1}", n.protein)),
        number(format!("{:.1}", n.carbs)),
        number(format!("{:.1}", n.fat)),
        number(format!("{:.1}", n.fibre)),
        number(format!("{:.1}", n.salt)),
    ]
}

pub fn render_body(frame: &mut Frame, screen: &mut RecipesScreen, area: Rect) {
    // While choosing a food, the suggestions take the bottom of the body and the
    // table shrinks above them, so the row being worked on stays visible.
    let (area, popup) = match &screen.mode {
        Mode::Food { ac, .. } => {
            let h = ac.popup_height().min(area.height.saturating_sub(3));
            let [table, popup] = Layout::vertical([Constraint::Min(0), Constraint::Length(h)]).areas(area);
            (table, Some(popup))
        }
        _ => (area, None),
    };
    let header = Row::new(COLUMNS.iter().enumerate().map(|(i, &t)| {
        if i >= 2 { Cell::from(Line::from(t).right_aligned()) } else { Cell::from(t) }
    }))
    .style(Style::new().bold().underlined());

    let rows: Vec<Row> = screen
        .rows()
        .into_iter()
        .map(|row| match row {
            RowRef::Recipe(ri) => {
                let r = &screen.recipes[ri];
                let div = if screen.per_serving { f64::from(r.servings) } else { 1.0 };
                let marker = if screen.expanded.contains(&r.id) { "▾" } else { "▸" };
                let name = format!("{marker} {} ({})", r.name, r.ingredients.len());
                let serv = format!("{} serv", r.servings);
                let cells = [Cell::from(name), Cell::from(serv)].into_iter();
                let file = Cell::from(if r.instructions.trim().is_empty() { "" } else { "[file]" });
                Row::new(cells.chain(value_cells(r.grams() / div, r.nutrients().scaled(1.0 / div))).chain([file])).bold()
            }
            RowRef::Ingredient(ri, ii) => {
                let r = &screen.recipes[ri];
                let i = &r.ingredients[ii];
                let div = if screen.per_serving { f64::from(r.servings) } else { 1.0 };
                let cells = [Cell::from(format!("    {}", i.food_name)), Cell::from(i.amount.to_string())].into_iter();
                Row::new(cells.chain(value_cells(i.grams / div, i.nutrients().scaled(1.0 / div))))
            }
        })
        .collect();
    let empty = rows.is_empty();
    // Don't stay scrolled down once everything fits again (e.g. after the food popup closes).
    let visible = usize::from(area.height.saturating_sub(1));
    let offset = screen.table.offset_mut();
    *offset = (*offset).min(rows.len().saturating_sub(visible));

    let table = Table::new(rows, widths(area.width))
        .header(header)
        .column_spacing(1)
        .highlight_symbol("›")
        .highlight_spacing(HighlightSpacing::Always)
        .row_highlight_style(Style::new().bold())
        .cell_highlight_style(Style::new().reversed().bold());
    frame.render_stateful_widget(table, area, &mut screen.table);

    if empty && area.height > 2 {
        let row = Rect { y: area.y + 2, height: 1, ..area };
        frame.render_widget(Paragraph::new("  No recipes. Press a to add one.").dim(), row);
    }

    if let (Mode::Food { ac, .. }, Some(popup)) = (&screen.mode, popup) {
        ac.render_popup(frame, popup, "Foods");
    }
}

pub fn render_footer(frame: &mut Frame, screen: &RecipesScreen, area: Rect) {
    match &screen.mode {
        Mode::Normal => {
            let hints = " a add recipe  i add ingredient  Space fold  e edit  o instructions  d delete  J/K move  p per serving  ? help";
            frame.render_widget(Line::from(hints).dim(), area);
        }
        Mode::ConfirmDelete => {
            frame.render_widget(Line::from(screen.delete_question()).yellow().bold(), area);
        }
        Mode::Input { prompt, line } => {
            let label = match prompt {
                Prompt::NewRecipeName => "New recipe name: ".to_string(),
                Prompt::NewRecipeServings { name } => format!("Servings for \"{name}\": "),
                Prompt::RecipeName { .. } => "Rename recipe: ".to_string(),
                Prompt::Servings { .. } => "Servings: ".to_string(),
                Prompt::Amount { food_name, units, .. } => {
                    format!("Amount of {food_name} ({}): ", available_units(units).join(", "))
                }
            };
            render_prompt(frame, area, &label, line);
        }
        Mode::Food { recipe_id, target, ac } => {
            let recipe = screen.recipes.iter().find(|r| r.id == *recipe_id).map_or("", |r| r.name.as_str());
            let label = match target {
                Target::New { .. } => format!("Ingredient for \"{recipe}\": "),
                Target::Edit { .. } => "Replace food: ".to_string(),
            };
            render_prompt(frame, area, &label, &ac.line);
        }
    }
}
