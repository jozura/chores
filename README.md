# chores

A terminal app for household chores and food recipes, written in Rust with [ratatui](https://ratatui.rs).

```sh
nix develop                      # or direnv; provides cargo/rustc
cargo run -- --db /tmp/test.db
cargo test
cargo build --release            # binary at target/release/chores
```

The original Zig version is in `zig/` (`cd zig && zig build`); it stores data in `~/.chores.json`.

## Code layout

Each feature has its own module with the same parts: `model` (types and rules, no I/O),
`db` (its SQL queries, as `impl Db` blocks), `screen` (state, keys and actions) and `ui` (drawing).

| Path                  | Contents                                                          |
|-----------------------|-------------------------------------------------------------------|
| `src/main.rs`         | CLI arguments, one-time imports, the event loop                   |
| `src/app.rs`          | tabs, app-wide keys, help, the message line; `Ctx` for screens    |
| `src/ui.rs`           | tab bar, message line, help, the shared prompt line               |
| `src/db.rs`           | SQLite connection and schema migrations                           |
| `src/chores/`         | chores and their completion history; `import.rs` reads old JSON   |
| `src/recipes/`        | recipes, ingredients, amounts/units and nutrition                 |
| `src/fineli/`         | import of the embedded Fineli data; food name search              |
| `src/widgets/`        | `line_edit` (prompt input) and `autocomplete` (input + suggestions) |
| `data/fineli.zip`     | Fineli open data package, compiled into the binary                |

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
- `recipes`, `recipe_ingredients`: ingredients refer to Fineli foods and store the amount as typed
  (`quantity`, `unit`) plus its weight in `grams`.
- `fineli_foods`, `fineli_nutrients`, `fineli_values` (per 100 g), `fineli_units`
  (household measures, e.g. 1 dl of sugar = 85 g): a copy of the Fineli data.
- `meta`: e.g. which Fineli release is imported.

The schema is versioned with `PRAGMA user_version`. To change it, or to add tables for new
features (meal plans, exercise…), append a migration to `MIGRATIONS` in `src/db.rs`.
Never edit a migration that has already been released.

### Fineli

Food names and nutrition come from [Fineli](https://fineli.fi), the Finnish food composition
database, © Finnish Institute for Health and Welfare (THL), licensed
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Release 20.0 is in `data/fineli.zip`
and compiled into the binary; the app imports it into the database on first run (about half a
second) and again whenever the embedded release changes. To update, replace the zip with a newer
package from fineli.fi and rebuild. Foods are never deleted on update, so recipes keep working.

## Tabs

`1` Chores, `2` Completed chores, `3` Recipes (or `Tab` / `Shift-Tab`). `?` shows the keys
for the current tab; `q` / `Ctrl-C` quits.

In every prompt, a pre-filled value (a default or the current value) is shown highlighted:
typing replaces it, the arrow keys keep it for editing. `Ctrl-U` clears, `Esc` cancels.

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

| Key              | Action                                                    |
|------------------|-----------------------------------------------------------|
| `h j k l`/arrows | move between cells; `g`/`G` first/last row                 |
| `a`              | add a chore: prompts for each field, Enter accepts default, Esc cancels |
| `e`              | edit the field under the cursor                           |
| `c` / `Space`    | complete                                                  |
| `u`              | uncomplete (completed tab)                                |
| `d`              | delete (asks y/n)                                         |
| `s`              | sort by the current column; press again to reverse        |

Overdue chores show their due date in red, chores due today in yellow.

## Recipes

Each recipe is one row (name, servings, total weight and nutrition); its ingredients are indented
rows below it. Recipes start collapsed; a new or edited one is expanded.

Ingredients are Fineli foods, chosen with autocomplete: type part of the Finnish or English name
(`maito`, `rasvaton maito`, `skimmed milk`), pick with `↑`/`↓` and press `Enter`. Whole-word
matches and basic ingredients rank above prepared dishes. Then type the amount:

| Unit                   | Meaning                                                    |
|------------------------|------------------------------------------------------------|
| `g` (or no unit), `kg` | weight                                                     |
| `dl`, `l`              | volume, via Fineli's grams per dl/l for that food          |
| `rkl`, `tl`            | tablespoon, teaspoon                                       |
| `kpl`, `kpl-s`, `kpl-l`| piece: medium, small, large                                |
| `annos`, `annos-s`, `annos-l` | portion: medium, small, large                       |

The prompt lists the units Fineli has measures for, for the chosen food. Decimals may use
`,` or `.`; English aliases work too (`tbsp`, `tsp`, `pcs`).

Nutrition columns: weight (g), energy (kcal), protein, carbohydrates (available), fat, fibre and
salt, in grams. `p` switches between whole-recipe and per-serving values.

| Key              | Action                                                          |
|------------------|-----------------------------------------------------------------|
| `a`              | add a recipe (name, servings), then its ingredients one after another; `Esc` when done |
| `i`              | add an ingredient after the one under the cursor (or last)      |
| `Space`/`Enter`  | expand/collapse a recipe; `+`/`-` expand/collapse all           |
| `e`              | Name column: rename recipe / change the food; Amount column: servings / amount |
| `J` / `K`        | move an ingredient down / up                                    |
| `d`              | delete the recipe (with its ingredients) or the ingredient (asks y/n) |
| `p`              | nutrition per serving / per recipe                              |
