//! chores — a terminal app for household chores and recipes.

mod app;
mod chores;
mod cli;
mod db;
mod diary;
mod editor;
mod fineli;
mod foods;
mod nutrition;
mod recipes;
mod ui;
mod widgets;

use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use ratatui::crossterm::{execute, terminal};

use crate::app::{App, Message};
use crate::chores::import;
use crate::db::Db;

/// A terminal app for household chores and recipes. Without a command, opens the app.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// SQLite database [default: ~/.chores.db]
    #[arg(short, long, env = "CHORES_DB", global = true)]
    db: Option<PathBuf>,

    /// Import chores and history from a JSON file of the earlier version, then exit
    #[arg(long, value_name = "JSON_FILE")]
    import: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Food catalog commands for scripts and AI assistants (JSON output)
    #[command(subcommand)]
    Food(cli::FoodCommand),
    /// Shopping list: the ingredients of a week's diary (recipes scaled to the planned servings)
    Shopping {
        /// Which week: +1 = next week, -1 = last week, a date in it (2026-12-21) or a week number.
        /// Default: this week
        #[arg(allow_hyphen_values = true)]
        week: Option<String>,
        /// Print JSON instead of a list
        #[arg(long)]
        json: bool,
    },
    /// The week's nutrients compared with the Finnish nutrition recommendations 2024 (NNR 2023)
    Nutrients {
        /// Which week: +1 = next week, -1 = last week, a date in it or a week number. Default: this week
        #[arg(allow_hyphen_values = true)]
        week: Option<String>,
        /// Whose recommendations: female-18-24, female-25-50, female-51-70, female-71+,
        /// male-18-24, male-25-50, male-51-70, male-71+ (remembered; default male-25-50)
        #[arg(long)]
        profile: Option<String>,
        /// Print JSON (e.g. for scripts/nutrients_chart.py) instead of text
        #[arg(long)]
        json: bool,
    },
}

fn main() -> Result<()> {
    let args = Args::parse();
    let path = args.db.or_else(db::default_path).context("could not determine your home directory; use --db PATH")?;
    let (mut db, created) = Db::open(&path).with_context(|| format!("could not open {}", path.display()))?;

    if let Some(json) = args.import {
        let n = import::import_json(&mut db, &json).with_context(|| format!("could not import {}", json.display()))?;
        println!("Imported {n} into {}", path.display());
        return Ok(());
    }

    let mut notices = Vec::new();

    // First run after the switch from JSON: bring the old data along (the JSON file is left untouched).
    if let Some(json) = import::legacy_json_path().filter(|p| created && p.exists()) {
        let n = import::import_json(&mut db, &json).with_context(|| format!("could not import {}", json.display()))?;
        notices.push(format!("Imported {n} from {}", json.display()));
    }

    // Food data for recipes, embedded in the binary; imported once per Fineli release.
    let files = fineli::embedded()?;
    if fineli::needs_import(&db, &files)? {
        eprintln!("Importing Fineli food data (release {})…", fineli::release(&files)?);
        let n = fineli::import(&mut db, &files).context("could not import Fineli data")?;
        notices.push(format!("Imported {} foods from Fineli", n.foods));
    }

    match args.command {
        Some(Command::Food(cmd)) => return cli::run(&mut db, cmd),
        Some(Command::Nutrients { week, profile, json }) => {
            return cli::run_nutrients(&db, week, profile, json, chrono::Local::now().date_naive());
        }
        Some(Command::Shopping { week, json }) => {
            return cli::run_shopping(&db, week, json, chrono::Local::now().date_naive());
        }
        None => {}
    }

    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        bail!("chores must be run in an interactive terminal");
    }

    let mut app = App::new(db)?;
    if !notices.is_empty() {
        app.message = Some(Message { text: notices.join("; "), error: false });
    }
    // `ratatui::run` sets up the terminal and restores it afterwards, even on panic.
    ratatui::run(|terminal| run(terminal, &mut app))
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.quit {
        terminal.draw(|frame| ui::render(frame, app))?;
        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            app.handle_key(key);
        }
        if let Some(req) = app.edit_request.take() {
            // Hand the terminal to the editor, then take it back.
            ratatui::restore();
            let result = editor::edit_text(&editor::editor_command(), &req.title, &req.text);
            terminal::enable_raw_mode()?;
            execute!(std::io::stdout(), terminal::EnterAlternateScreen)?;
            terminal.clear()?;
            app.finish_edit(req, result);
        }
    }
    Ok(())
}
