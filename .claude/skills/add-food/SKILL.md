---
name: add-food
description: Add or update a food (ingredient) in the user's chores/recipes app with full nutrient values, including micronutrients, through its `chores food` JSON CLI. Use this whenever the user wants a food, product or ingredient added to (or corrected in) their food catalog, ingredients list or Fineli data — e.g. "add Oatly iKaffe to my ingredients", "here's the label of this protein pudding, add it", a photo or pasted nutrition table, "look up the nutrients of X and add it", or "the values for my own food Y are wrong" — even if they don't mention the CLI.
---

# Add a food to the chores app

The app (this repository, a Rust TUI) keeps a food catalog in SQLite: ~4,200 foods from Fineli
(the Finnish food composition database, read-only) plus the user's own foods. Recipes use these
foods, so wrong values silently corrupt every recipe's nutrition. Accuracy matters more than
completeness: a missing micronutrient is fine, an invented one is not.

## The CLI

Run from the repository root. The Rust toolchain lives in the project's nix dev shell, so plain
`cargo` is usually not on PATH:

```sh
./target/release/chores food <command>                     # if already built
nix develop -c cargo run -q --release -- food <command>   # builds first if needed
```

Keep stderr visible: build errors and validation errors are printed there.

It uses the user's real database (`~/.chores.db`) unless `--db PATH` or `$CHORES_DB` is set.
Don't point it elsewhere unless the user asks — the point is to change their data.

| Command | Use |
|---|---|
| `food nutrients` | all nutrient codes, units, names (values are per 100 g in these units) |
| `food search "<words>" [--limit N]` | find foods by Finnish or English name |
| `food show <id>` | one food with every nutrient value and its measures |
| `food add <file.json\|-> [--from <id>] [--dry-run]` | add an own food; `--from` starts from a copy of food `<id>` |
| `food update <id> <file.json\|-> [--dry-run]` | change an own food (Fineli foods are read-only) |

Output is JSON on stdout; errors go to stderr with a non-zero exit status.

### Input JSON

```json
{
  "name": "Proteiinirahka, vanilja, Valio",
  "name_en": "Protein quark, vanilla, Valio",
  "note": "Package label (photo from user), 2026-12-15",
  "nutrients": {"ENERC": 293, "FAT": 0.2, "FASAT": 0.1, "CHOAVL": 5.5, "SUGAR": 5.0,
                "FIBC": 0, "PROT": 11, "NACL": 100, "CA": 110},
  "measures": {"kpl": 175}
}
```

- `nutrients`: code → value **per 100 g, in the unit `food nutrients` lists** (energy kJ, salt mg,
  most vitamins µg or mg). A new food needs at least `ENERC`, `PROT`, `CHOAVL` and `FAT`.
  Leave out what you don't know — missing means unknown, `0` means "none".
- `measures` (optional): grams per household unit, so recipes can say "2 dl" or "1 kpl":
  `dl`, `l`, `rkl` (tbsp), `tl` (tsp), `kpl`/`kpl-s`/`kpl-l` (piece medium/small/large),
  `annos`/`annos-s`/`annos-l` (portion). On update, `measures` replaces all of them.
- `note`: where the values came from. Always fill it in; it's the only provenance the user has.
- On `update`, only the fields and nutrients you give change.

## Workflow

1. **Check what exists.** `food search` the product and its generic name. If the user's own food
   already exists, this is an update. If Fineli already has essentially this food, tell the user
   and ask whether they still want their own entry.

2. **Get the values**, best source first:
   1. What the user gave you: pasted label text, a photo of the nutrition table, a spec sheet.
   2. The manufacturer's product page.
   3. Open Food Facts (world.openfoodfacts.org) for packaged products — check it matches the
      product and market (Finnish/EU recipe), as entries can be outdated or user-entered.
   4. For generic foods: Fineli (fineli.fi) or USDA FoodData Central.

   Labels give energy, fat, saturated fat, carbohydrate, sugars, (fibre), protein and salt, plus
   sometimes vitamins/minerals. For micronutrients beyond the label, the most honest option is
   usually `--from <id>` with the closest Fineli food (e.g. a brand oat drink from Fineli's oat
   drink) and then overriding everything the label states. Say so in `note`, e.g.
   "label values; other nutrients from Fineli 'Kaurajuoma, maidoton' (id 1758)". Never use
   `--from` with a food that differs in kind (fortified vs not, different fat class) without
   saying so, because the copied vitamins would be wrong.

3. **Convert to the app's units** — see `references/nutrients.md` for the label-term → code
   table. The common traps:
   - Energy is **kJ**. Use the label's kJ figure; if only kcal is given, multiply by 4.184.
   - Salt is **mg**: 0.1 g → 100. Sodium only? salt = sodium × 2.5.
   - EU "carbohydrate" is available carbohydrate (`CHOAVL`). A US label's "total carbohydrate"
     includes fibre: `CHOAVL` = total − fibre.
   - Everything per **100 g**. Convert per-portion values (value × 100 / portion grams). For
     drinks labelled per 100 ml, treat 100 ml ≈ 100 g for watery drinks and say so in `note`;
     for oils, syrups and the like use the density.

4. **Dry run, then save.** Write the JSON to a temp file and run `food add file.json --dry-run`.
   Read every warning — they catch real mistakes:
   - *"ENERC … doesn't match the macronutrients … looks like kcal"* → you entered kcal as kJ.
   - *"… check that all values are per 100 g"* → probably per-portion values.
   - A mismatch can be legitimate (polyols, organic acids, rounding on small numbers); if so,
     keep the label value and mention it to the user.

   Fix, dry-run again if you changed anything, then run without `--dry-run`.

5. **Report**: the name and id, kcal and macros per 100 g, the measures, the source (`note`), any
   remaining warnings, and which values were estimated or copied rather than read from the
   product. If the app is open, the food shows up the next time the Ingredients tab (4) is
   opened, and in the recipe ingredient search right away after that.

## Updating and fixing

`food show <id>` first, then `food update <id>` with just the corrected fields. Fineli foods
can't be changed; to adjust one, add an own copy with `food add --from <id>`. Deleting is done in
the app (Ingredients tab, `d`), and only for foods no recipe uses.
