# chores

A terminal app for household chores, written in Rust with [ratatui](https://ratatui.rs).

```sh
nix develop                      # or direnv; provides cargo/rustc
cargo run -- --db /tmp/test.db
cargo test
cargo build --release            # binary at target/release/chores
```

The original Zig version is in `zig/` (`cd zig && zig build`); it stores data in `~/.chores.json`.

## Code layout

| File                 | Contents                                                     |
|----------------------|--------------------------------------------------------------|
| `src/model.rs`       | `Chore`, `Repeat`, `Done`, `Store`, field parsing, sorting    |
| `src/db.rs`          | SQLite schema (migrations) and all reads/writes              |
| `src/import.rs`      | import of the old `~/.chores.json` format                    |
| `src/app.rs`         | app state, modes, key handling and actions (no drawing)      |
| `src/ui.rs`          | drawing with ratatui                                         |
| `src/line_edit.rs`   | single-line editor used by prompts                           |
| `src/main.rs`        | CLI arguments and the event loop                             |

## Data

Data is stored in the SQLite database `~/.chores.db`. Override with `--db PATH` or `$CHORES_DB`.
Every change is written immediately.

When the database is first created and `~/.chores.json` (from earlier versions) exists, its chores
and history are imported automatically; the JSON file is left untouched. To import a file
explicitly: `chores --import FILE.json`.

Tables:

- `chores`: one row per chore. `status` is `active` (on the list), `done` (a completed one-off)
  or `deleted` (removed but kept because it has completion history).
- `chore_completions`: one row per completion, with `due_before`, the due date at that time.

The schema is versioned with `PRAGMA user_version`. To change it, or to add tables for new
features (recipes, meal plans, exercise…), append a migration to `MIGRATIONS` in `src/db.rs`.
Never edit a migration that has already been released.

## Chores

| Field       | Required | Format                      | Default when adding |
|-------------|----------|-----------------------------|---------------------|
| Name        | yes      | text                        | –                   |
| Description | no       | text                        | empty               |
| Due         | no       | `YYYY-MM-DD`, empty = none  | today               |
| Priority    | yes      | 1–99, 99 = highest          | 50                  |
| Repeat      | no       | `<n>d/w/m/y`, e.g. `2w`     | none                |

Completing a repeating chore logs it in the completed list and sets its next due date to
*completion day + repeat*. Month/year steps clamp to the end of the month (Jan 31 + 1m = Feb 28).
Uncompleting restores the chore (or its previous due date, if it repeats).

## Keys

| Key              | Action                                                    |
|------------------|-----------------------------------------------------------|
| `h j k l`/arrows | move between cells; `g`/`G` first/last row                 |
| `Tab`            | switch between active and completed chores                |
| `a`              | add a chore: prompts for each field, Enter accepts default, Esc cancels |
| `e`              | edit the field under the cursor                           |
| `c` / `Space`    | complete                                                  |
| `u`              | uncomplete (completed view)                               |
| `d`              | delete (asks y/n)                                         |
| `s`              | sort by the current column; press again to reverse        |
| `?`              | help                                                      |
| `q` / `Ctrl-C`   | quit                                                      |

Overdue chores show their due date in red, chores due today in yellow.
