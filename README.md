# chores

A terminal app for household chores and food recipes, written in Rust (and obviously heavily vide coded) with [ratatui](https://ratatui.rs).

## Install

With Nix flakes (from a clone, or use the repository URL instead of `.`):

```sh
nix profile install .            # installs `chores` and `chores-nutrients`
nix run .                        # or just run it without installing
nix run .#nutrients -- -1 --open # the nutrients chart of last week
```

In a NixOS / home-manager configuration, add the flake as an input and use
`inputs.chores.packages.${pkgs.system}.default`.

The package has two programs: `chores` (the app and its CLI commands) and `chores-nutrients`
(the nutrients chart, `scripts/nutrients_chart.py` with its own Python and matplotlib; it takes the
same arguments as `chores nutrients` plus `-o FILE` and `--open`).

## Develop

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
| `src/recipes/`        | recipes and their ingredients                                     |
| `src/diary/`          | the food diary / week plan; `picker.rs` chooses a recipe or food  |
| `src/foods/`          | the food catalog (Fineli + own foods): nutrition, measures, amounts, search; the ingredients screen |
| `src/fineli/`         | import of the embedded Fineli data into the food catalog          |
| `src/widgets/`        | `line_edit` (prompt input) and `autocomplete` (input + suggestions) |
| `data/fineli.zip`     | Fineli open data package, compiled into the binary                |

## Data

Data is stored in the SQLite database `~/.chores.db`. Override with `--db PATH` or `$CHORES_DB`.
Every change is written immediately.

When the database is first created and `~/.chores.json` (from earlier versions) exists, its chores
and history are imported automatically; the JSON file is left untouched. To import a file
explicitly: `chores --import FILE.json`.

Tables:

- `chores`: one row per chore, with free-form `instructions`. `status` is `active` (on the list), `done` (a completed one-off)
  or `deleted` (removed but kept because it has completion history).
- `chore_completions`: one row per completion, with `due_before`, the due date at that time.
- `recipes`, `recipe_ingredients`: ingredients refer to `foods` and store the amount as typed
  (`quantity`, `unit`) plus its weight in `grams`.
- `foods`: the food catalog. `source` is `fineli` (with its Fineli `fineli_id`) or `custom` (your own).
- `food_values`: nutrients per 100 g in Fineli's units (energy in kJ, salt in mg), for both kinds.
- `food_units`: household measures in grams, e.g. `DL` = 85 for sugar.
- `nutrients`: the nutrient codes and units (from Fineli).
- `diary_entries`: the food diary: per day, in order, a recipe (`quantity` servings, unit `serv`)
  or a food (an amount and its `grams`).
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
package from fineli.fi and rebuild. Foods are never deleted on update, so recipes keep working,
and your own foods are never touched.

## Tabs

`1` Chores, `2` Diary, `3` Recipes, `4` Ingredients, `5` Completed chores (or `Tab` / `Shift-Tab`).
In every table, `h j k l` or the arrows move, `g`/`G` go to the first/last row and `0`/`$` to the
first/last column. `?` shows the keys
for the current tab; `q` / `Ctrl-C` quits.

In every prompt, a pre-filled value (a default or the current value) is shown highlighted:
typing replaces it, the arrow keys keep it for editing. `Ctrl-U` clears, `Esc` cancels.

## Chores

| Field       | Required | Format                      | Default when adding |
|-------------|----------|-----------------------------|---------------------|
| Name        | yes      | text                        | –                   |
| Instructions | no      | free text, edited in `$EDITOR` (`o`) | empty     |
| Due         | no       | `YYYY-MM-DD`, empty = none  | today               |
| Priority    | yes      | 1–99, 99 = highest          | 50                  |
| Repeat      | no       | `<n>d/w/m/y`, e.g. `2w`     | none                |

Completing a repeating chore logs it in the completed list and sets its next due date to
*completion day + repeat*. Month/year steps clamp to the end of the month (Jan 31 + 1m = Feb 28).
Uncompleting restores the chore (or its previous due date, if it repeats).

| Key              | Action                                                    |
|------------------|-----------------------------------------------------------|
| `h j k l`/arrows | move between cells; `g`/`G` first/last row; `0`/`$` first/last column |
| `a`              | add a chore: prompts for name, due, priority, repeat; Enter accepts default, Esc cancels |
| `e`              | edit the field under the cursor                           |
| `o`              | open the chore's instructions in your editor (also `e` on the Instructions column; works on completed records too) |
| `c` / `Space`    | complete                                                  |
| `u`              | uncomplete (completed tab)                                |
| `d`              | delete (asks y/n)                                         |
| `s`              | sort by the current column; press again to reverse        |

Overdue chores show their due date in red, chores due today in yellow.

## Recipes

Each recipe is one row (name, servings, total weight and nutrition); its ingredients are indented
rows below it. Recipes start collapsed; a new or edited one is expanded.

Ingredients are foods from the catalog (Fineli or your own, see below), chosen with autocomplete:
type part of the Finnish or English name (`maito`, `rasvaton maito`, `skimmed milk`), pick with
`↑`/`↓` and press `Enter`. Your own foods come first, then whole-word matches; basic ingredients
rank above prepared dishes, discontinued products last. Then type the amount:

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

Each recipe (like each chore) can have free-form instructions; the Instructions column shows
`[file]` when it has some. `o` opens them as a temporary Markdown file in `$VISUAL` / `$EDITOR` (default `vi`;
arguments work, e.g. `EDITOR="code --wait"`). Save and quit the editor to return to the app; the
text is stored in the database (`recipes.instructions`). Saving an empty file removes them.

| Key              | Action                                                          |
|------------------|-----------------------------------------------------------------|
| `a`              | add a recipe (name, servings), then its ingredients one after another; `Esc` when done |
| `i`              | add an ingredient after the one under the cursor (or last)      |
| `Space`/`Enter`  | expand/collapse a recipe; `+`/`-` expand/collapse all           |
| `e`              | Name column: rename recipe / change the food; Amount column: servings / amount |
| `J` / `K`        | move an ingredient down / up                                    |
| `d`              | delete the recipe (with its ingredients) or the ingredient (asks y/n) |
| `o`              | open the recipe's instructions in your editor (also `e` on the Instructions column) |
| `p`              | nutrition per serving / per recipe                              |

## Ingredients

All foods with their nutrition per 100 g, household measures (`[file]` when there are some) and
the number of recipes using them.
Fineli foods are read-only; your own foods (marked `own`) can be edited and are used exactly like
Fineli foods in recipes.

To add a food Fineli doesn't have, press `a` and enter its name, energy (kcal), protein, carbs,
fat, fibre and salt per 100 g (from the package label; `Enter` accepts 0), and optionally its
measures as grams per unit, e.g. `dl 103, kpl 175`, so recipes can use `dl` or `kpl`.
For a product close to a Fineli food, `c` copies that food (with all its nutrients and measures)
as your own, editable food.

| Key              | Action                                                          |
|------------------|-----------------------------------------------------------------|
| `/`              | search (filters as you type; `Enter` keeps it, `Esc` clears it) |
| `f`              | show all foods / your own / those used in recipes               |
| `a`              | add your own food                                               |
| `c`              | copy the food under the cursor as your own                      |
| `e`              | edit the cell under the cursor (own foods)                      |
| `o`              | open the measures in your editor, one `unit grams` per line (also `e` on the Measures column; Fineli measures are view-only) |
| `d`              | delete an own food (only when no recipe uses it)                |
| `PgUp`/`PgDn`, `Ctrl-U`/`Ctrl-D` | move a page                                     |

## Command line (for scripts and AI assistants)

`chores food …` reads and writes the food catalog without the TUI. Output is JSON.

```sh
chores food nutrients                      # nutrient codes and units (per 100 g)
chores food search "kaurajuoma" --limit 5
chores food show 1758                      # every nutrient value of a food
chores food add food.json --dry-run        # check, then run without --dry-run to save
chores food add food.json --from 1758      # start from a copy of food 1758, then apply the JSON
echo '{"note": "label"}' | chores food update 4241 -
chores shopping                            # shopping list for this week's diary
chores shopping +1                         # next week (-1, a date, or a week number also work)
chores shopping --json
```

`nutrients` adds up every Fineli nutrient (vitamins, minerals, fats…) of a week's diary, with
recipes expanded into their ingredients, as a daily average over the days that have entries, and
compares it with the **Finnish nutrition recommendations 2024** (*Kestävää terveyttä ruoasta*, VRN &
THL), which are based on the **Nordic Nutrition Recommendations 2023**:

```sh
chores nutrients                           # this week, as text
chores nutrients -1 --profile female-25-50 # last week, for another profile (remembered)
chores nutrients --json                    # for scripts
chores-nutrients --open                    # the same as a chart (PNG); also takes a week, --db, --profile
```

- Vitamins and minerals: % of the recommended intake (RI) or, where the evidence is weaker, the
  adequate intake (AI), from the report's appendices 10 a–d; amounts above the upper safe intake
  (appendix 12) are flagged. Thiamin and niacin are per MJ, using the reference energy at moderate
  activity (appendix 5). Vitamin A is computed as retinol equivalents from retinol and carotenes.
- Energy distribution: fat, saturated / mono- / polyunsaturated fat, carbohydrates and protein as %
  of energy against the recommended ranges (table 1); fibre (at least 3 g/MJ) and salt (under 5 g).
- Profiles: `female-` / `male-` + `18-24`, `25-50`, `51-70`, `71+` (the report's age bands).
- Not covered: choline, pantothenic acid and biotin (Fineli has no values), and free sugars.
  A few Fineli copper values for sweets are clearly wrong (µg as mg); the report warns when the
  week includes one.

`shopping` expands the recipes in a week's diary into their ingredients, scaled to the planned
servings (2 servings of a 4-serving recipe = half of each ingredient), adds the foods planned on their
own, and sums each food per unit (`5 dl` + `2 dl` = `7 dl`) with its total weight and what it's for.

Input: `{"name", "name_en", "note", "nutrients": {CODE: value per 100 g}, "measures": {"dl": 103}}`.
New foods need `ENERC` (kJ), `PROT`, `CHOAVL` and `FAT`. Impossible values are rejected; likely
mistakes are reported as `warnings` (energy not matching the macronutrients, e.g. kcal entered
as kJ; salt not in mg; missing salt or fibre). `note` records where the values came from.

The Claude Code skill `.claude/skills/add-food` uses these commands: give Claude a product name,
pasted label text or a label photo, and it gathers the values (from what you gave it, or the
manufacturer, Open Food Facts, Fineli or USDA), converts them, dry-runs and saves the food.

## Diary

Plan (or log) what you eat, a week at a time. Each day is a foldable row with its totals
(weight, kcal, protein, carbs, fat, fibre, salt); its entries are indented rows below it, in the
order you put them. An entry is a recipe in servings (◆, e.g. `2 serv`, nutrition per serving
from the recipe) or a food with an amount (`2 dl`, `1 kpl`, `150 g`).

`a` searches recipes and foods together (recipes first), then asks for servings or an amount.
`C` fills the shown week from another one: `-1` is last week, or give a date in it or its week
number; if the week already has entries, choose `r` to replace them or `a` to add to them.

| Key              | Action                                                          |
|------------------|-----------------------------------------------------------------|
| `a`              | add a recipe or food to the day under the cursor                |
| `e`              | change the servings / amount of an entry                        |
| `J` / `K`        | move an entry down / up within its day                          |
| `d`              | delete an entry; on a day row, clear the day (asks y/n)         |
| `Space`/`Enter`  | fold/unfold a day; `+`/`-` all                                  |
| `y` / `p`        | copy a day / paste it onto the day under the cursor (added after its entries) |
| `[` / `]`, `t`   | previous / next week; this week                                 |
| `C`              | copy another week into this one                                 |

Deleting a recipe removes it from the diary too; own foods that are in the diary can't be deleted.

## License

The code is licensed under the [MIT License](LICENSE).

The food data in `data/fineli.zip` is **not** covered by the MIT License. It comes from Fineli, the
Finnish food composition database, © Finnish Institute for Health and Welfare, Fineli. The content
of the Fineli database is freely available. The use of the material is governed by the terms and
conditions specified by license Creative Commons Attribution 4.0 or CC-BY 4.0. This means that you
may copy, distribute, display, perform and make derivative works and remixes based on it only if
you mention the name of the author, i.e. Finnish Institute of Health and Welfare, Fineli, in
connection with material or the service using it. You can read more about CC licenses on the
[Creative Commons website](https://creativecommons.org/licenses/by/4.0/). See
[`data/LICENSE-Fineli.md`](data/LICENSE-Fineli.md).

