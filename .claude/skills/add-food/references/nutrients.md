# Nutrient codes for `chores food add`

All values are **per 100 g** in the unit shown. `chores food nutrients` prints the same list
from the database (with Finnish names); this file adds the label terms and conversions.

## Label basics (EU / Finnish / US label term → code)

| Label term (EU) | Finnish label | US label | Code | Unit | Conversion |
|---|---|---|---|---|---|
| Energy | Energia | Calories | `ENERC` | kJ | use the kJ figure; kcal × 4.184 |
| Fat | Rasva | Total fat | `FAT` | g | |
| of which saturates | josta tyydyttyneitä | Saturated fat | `FASAT` | g | |
| of which mono-unsaturates | josta kertatyydyttymättömiä | Monounsaturated fat | `FAMCIS` | g | |
| of which polyunsaturates | josta monityydyttymättömiä | Polyunsaturated fat | `FAPU` | g | |
| trans fat | transrasva | Trans fat | `FATRN` | g | |
| Carbohydrate | Hiilihydraatti | Total carbohydrate − dietary fiber | `CHOAVL` | g | US total includes fibre: subtract it |
| of which sugars | josta sokereita | Total sugars | `SUGAR` | g | |
| of which polyols | josta polyoleja | Sugar alcohols | `SUGOH` | g | |
| of which starch | josta tärkkelystä | — | `STARCH` | g | |
| Fibre | Ravintokuitu | Dietary fiber | `FIBC` | g | |
| Protein | Proteiini | Protein | `PROT` | g | |
| Salt | Suola | — | `NACL` | **mg** | g × 1000 |
| (sodium) | natrium | Sodium | `NA` | mg | also set `NACL` = sodium mg × 2.5 |
| Alcohol | Alkoholi | Alcohol | `ALC` | g | % vol × 0.789 ≈ g per 100 ml |
| Lactose | Laktoosi | — | `LACS` | g | |
| Cholesterol | Kolesteroli | Cholesterol | `CHOLE` | mg | |
| Water | Vesi | — | `WATER` | g | |

## Vitamins

| Vitamin | Code | Unit | Notes |
|---|---|---|---|
| Vitamin A | `VITA` | µg | retinol activity equivalents; label µg RE ≈ RAE. IU (retinol) × 0.3 = µg |
| Retinol | `RETOL` | µg | |
| Beta-carotene | `CARTB` | µg | mg × 1000 |
| Vitamin D | `VITD` | µg | IU × 0.025 = µg |
| Vitamin E | `VITE` | mg | α-tocopherol (α-TE). IU natural × 0.67, synthetic × 0.45 = mg |
| Vitamin K | `VITK` | µg | |
| Vitamin C | `VITC` | mg | |
| Thiamin, B1 | `THIA` | mg | |
| Riboflavin, B2 | `RIBF` | mg | |
| Niacin, B3 | `NIAEQ` | mg | niacin equivalents (labels give mg NE); `NIA` is preformed niacin only |
| Vitamin B6 | `VITPYRID` | mg | |
| Folate / folic acid | `FOL` | µg | total folate; labels' "folic acid" µg can go here |
| Vitamin B12 | `VITB12` | µg | |

Labels rarely list pantothenic acid or biotin; the app has no codes for them — leave them out.

## Minerals

| Mineral | Code | Unit |
|---|---|---|
| Calcium | `CA` | mg |
| Iron | `FE` | mg |
| Iodine | `ID` | µg |
| Magnesium | `MG` | mg |
| Phosphorus | `P` | mg |
| Potassium | `K` | mg |
| Zinc | `ZN` | mg |
| Selenium | `SE` | µg |
| Copper | `CU` | mg |
| Manganese | `MN` | mg |
| Chromium | `CR` | µg |
| Molybdenum | `MO` | mg (labels give µg: ÷ 1000) |
| Fluoride | `FD` | mg |

## Fatty acids and others

| Item | Code | Unit |
|---|---|---|
| Omega-3, total | `FAPUN3` | g |
| Omega-6, total | `FAPUN6` | g |
| ALA (18:3 n-3) | `F18D3N3` | **mg** |
| Linoleic acid (18:2 n-6) | `F18D2CN6` | **mg** |
| EPA (20:5 n-3) | `F20D5N3` | **mg** |
| DHA (22:6 n-3) | `F22D6N3` | **mg** |
| Plant sterols / stanols | `STERT` | mg |
| Organic acids | `OA` | g |

Fineli-internal values (`CHOCDF`, `FIBT`, `FIBINS`, `PSACNCS`, `FAFRE`, `FACIDCTG`, `NT`, `ASH`,
fatty acid isomers, individual sugars `GLUS`/`FRUS`/`GALS`/`MALS`/`SUCS`, `TRP`, `MYRIC`,
`QUERCE`) are analytical details; set them only when a source states them directly.

## %RI / %DV only?

Some labels give vitamins and minerals only as a percentage of the reference intake. Convert with
the EU adult reference intakes (per day): vitamin A 800 µg, D 5 µg, E 12 mg, K 75 µg, C 80 mg,
B1 1.1 mg, B2 1.4 mg, niacin 16 mg, B6 1.4 mg, folate 200 µg, B12 2.5 µg, calcium 800 mg,
iron 14 mg, iodine 150 µg, magnesium 375 mg, phosphorus 700 mg, potassium 2000 mg, zinc 10 mg,
selenium 55 µg, copper 1 mg. (US %DV uses different references — check which one the label uses.)
Remember to scale per-portion percentages to per 100 g.
