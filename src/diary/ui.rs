//! Drawing of the diary screen, prototype "tree".

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::Row;

use super::model::{Meal, amount_text, day_title, totals, week_title};
use super::screen::{COLUMNS, DiaryScreen, Mode, RowRef};
use crate::foods::model::Nutrients;
use crate::ui::{CellText, left, render_prompt, right, table, table_row};

pub fn status(screen: &DiaryScreen) -> String {
    let (_, week) = totals(&screen.entries);
    let days = screen.entries.iter().map(|e| e.day).collect::<std::collections::HashSet<_>>().len().max(1);
    let yanked = screen.yanked.map(|d| format!(" · copied: {}", day_title(d))).unwrap_or_default();
    format!("{} · avg {:.0} kcal/day{yanked}", week_title(screen.monday), week.kcal / days as f64)
}

fn widths(total: u16) -> Vec<Constraint> {
    // Meal, Amount, g, kcal, Protein, Carbs, Fat, Fibre, Salt; 9 gaps.
    let fixed = [12, 11, 7, 7, 8, 8, 7, 7, 7];
    let name = total.saturating_sub(fixed.iter().sum::<u16>() + 9).max(12);
    std::iter::once(name).chain(fixed).map(Constraint::Length).collect()
}

fn values(grams: f64, n: Nutrients) -> [CellText; 7] {
    [
        right(format!("{grams:.0}")),
        right(format!("{:.0}", n.kcal)),
        right(format!("{:.1}", n.protein)),
        right(format!("{:.1}", n.carbs)),
        right(format!("{:.1}", n.fat)),
        right(format!("{:.1}", n.fibre)),
        right(format!("{:.1}", n.salt)),
    ]
}

pub fn render_body(frame: &mut Frame, screen: &mut DiaryScreen, area: Rect) {
    let popup_h = match &screen.mode {
        Mode::Add { picker, .. } | Mode::Amount { picker, .. } => picker.popup_height(),
        _ => 0,
    }
    .min(area.height.saturating_sub(4));
    let [area, popup] = Layout::vertical([Constraint::Min(0), Constraint::Length(popup_h)]).areas(area);

    let header = Row::new(COLUMNS.iter().enumerate().map(|(i, &t)| {
        if i >= 3 { Line::from(t).right_aligned() } else { Line::from(t) }
    }))
    .style(Style::new().bold().underlined());

    let today = chrono::Local::now().date_naive();
    let (selected, col) = (screen.row(), screen.col());
    let days = screen.days();
    let rows: Vec<Row> = screen
        .rows()
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let marked = (i == selected).then_some(col);
            match r {
                RowRef::Day(d) => {
                    let day = days[d];
                    let items: Vec<_> = screen.entries.iter().filter(|e| e.day == day).collect();
                    let (g, n) = totals(items.iter().copied());
                    let fold = if screen.folded.contains(&day) { "▸" } else { "▾" };
                    let name = left(format!("{fold} {}", day_title(day)));
                    let name = if day == today { name.style(Color::Yellow) } else { name };
                    let count = if items.is_empty() { String::new() } else { format!("{} items", items.len()) };
                    let mut cells = vec![name, left(""), left(count)];
                    cells.extend(values(g, n));
                    table_row(cells, marked).bold()
                }
                RowRef::Entry(j) => {
                    let e = &screen.entries[j];
                    let name = if e.item.is_recipe() { format!("    {} ◆", e.item.name()) } else { format!("    {}", e.item.name()) };
                    let mut cells = vec![left(name), left(e.meal.title()), left(amount_text(&e.amount))];
                    cells.extend(values(e.grams, e.nutrients));
                    table_row(cells, marked)
                }
            }
        })
        .collect();
    let visible = usize::from(area.height.saturating_sub(1));
    let offset = screen.table.offset_mut();
    *offset = (*offset).min(rows.len().saturating_sub(visible));
    frame.render_stateful_widget(table(rows, widths(area.width), header), area, &mut screen.table);

    if let Mode::Add { picker, .. } | Mode::Amount { picker, .. } = &screen.mode {
        picker.render_popup(frame, popup);
    }
}

pub fn render_footer(frame: &mut Frame, screen: &DiaryScreen, area: Rect) {
    match &screen.mode {
        Mode::Normal => frame.render_widget(
            Line::from(" a add  e edit  d delete  Space fold  y/p copy/paste day  [ ] week  t this week  C copy week  ? help")
                .dim(),
            area,
        ),
        Mode::ChooseMeal { day, moving } => {
            let what = if moving.is_some() { "Move to" } else { "Add to" };
            let meals: Vec<String> = Meal::ALL.iter().map(|m| format!("{} {}", m.key(), m.title().to_lowercase())).collect();
            frame.render_widget(
                Line::from(format!("{what} which meal of {}?  {}  (Esc cancels)", day_title(*day), meals.join(" · ")))
                    .yellow()
                    .bold(),
                area,
            );
        }
        Mode::Add { day, meal, picker } => {
            picker.render_prompt(frame, area, &format!("{} {}", day_title(*day), meal.title().to_lowercase()))
        }
        Mode::Amount { picker, .. } => picker.render_prompt(frame, area, ""),
        Mode::ConfirmClearDay(day) => frame.render_widget(
            Line::from(format!("Delete everything on {}? (y/n)", day_title(*day))).yellow().bold(),
            area,
        ),
        Mode::CopyFrom(line) => {
            render_prompt(frame, area, "Copy into this week from (-1 = last week, a date, or week no.): ", line)
        }
        Mode::CopyHow { existing, .. } => frame.render_widget(
            Line::from(format!("This week has {existing} entries: r replace them, a add to them, Esc cancel"))
                .yellow()
                .bold(),
            area,
        ),
    }
}
