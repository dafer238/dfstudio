# DeltaF Studio user guide

DeltaF Studio is an equation-oriented environment for thermodynamic modelling.
You write the equations of a model in any order; DeltaF Studio works out which
equation determines which variable, solves the system with CoolProp
properties, and post-processes the results (tables, studies, plots, a
flowsheet with component reports, PDF reports).

This guide shows how to use the program. Related documents:

* [LANGUAGE.md](LANGUAGE.md): the equation language;
* [HOW_IT_WORKS.md](HOW_IT_WORKS.md): how a model is analysed and solved,
  with the algorithms, tolerances and references (useful for a methodology
  section);
* [ARCHITECTURE.md](ARCHITECTURE.md): code organisation, design decisions and
  the `.df` file format;
* [MIGRATING_FROM_EES.md](MIGRATING_FROM_EES.md): running existing EES
  models in DeltaF Studio.

Contents

1. [Installation and start-up](#1-installation-and-start-up)
2. [A first model in five minutes](#2-a-first-model-in-five-minutes)
3. [The window](#3-the-window)
4. [Writing equations](#4-writing-equations)
5. [Units](#5-units)
6. [Solving, and understanding why a model does not solve](#6-solving-and-understanding-why-a-model-does-not-solve)
7. [Results: the Solution tab](#7-results-the-solution-tab)
8. [Studies: the Analysis tab and control loops](#8-studies)
9. [Plots](#9-plots)
10. [Cycle diagram (Define cycle tab)](#10-cycle-diagram)
11. [Component results](#11-component-results)
12. [Files: `.dfs`, `.df`, auto save, attachments](#12-files)
13. [Command line and Python](#13-command-line-and-python)
14. [Keyboard shortcuts](#14-keyboard-shortcuts)
15. [Troubleshooting](#15-troubleshooting)

---

## 1. Installation and start-up

Download the installer for your system from the
[releases page](https://github.com/dafer238/dfstudio/releases):

| System | File | Notes |
|---|---|---|
| Windows 10/11 (x64) | `DeltaF_Studio-<version>-windows-x64-setup.exe` | The installer asks whether to install **for all users** (needs administrator rights, installs to `C:\Program Files\DeltaF Studio`) or **for you only** (no administrator rights, installs to `%LOCALAPPDATA%\Programs\DeltaF Studio`), then offers these options, all checked by default except the desktop icon: a Start menu entry; adding DeltaF Studio to the PATH (your user PATH for a per-user install, the system PATH for an all-users install), so `dfstudio` and `dfs` run from any terminal; and opening `.df`/`.dfs` and `.ees` files with DeltaF Studio on double-click. A portable `.zip` is also provided. |
| macOS 11+ (Apple silicon and Intel) | `DeltaF_Studio-<version>-macos-universal.dmg` | Drag *DeltaF Studio* to *Applications*. The app is not notarised by Apple: the first time, right-click it and choose *Open*. |
| Linux (x86-64, glibc 2.38 or newer: Ubuntu 24.04, Debian 13, Fedora 39 or later) | `DeltaF_Studio-<version>-linux-x86_64.AppImage` | `chmod +x` the file and run it. `./DeltaF_Studio-*.AppImage dfs run model.dfs` runs the command-line solver. |

Other ways to install on Windows, after the direct downloads above, which
always have the latest version:

* **winget**: `winget install dafer238.DeltaFStudio` in a terminal installs
  the same installer (add `--scope user` to install for you only).
  `winget upgrade dafer238.DeltaFStudio` updates it; new versions reach
  winget automatically with each release. If Windows shows a security
  warning when you download the installer or the portable zip, install with
  winget instead.
* **Microsoft Store**:
  [DeltaF Studio in the Microsoft Store](https://apps.microsoft.com/detail/9NSJN0W1J4D3).
  The Store version installs without any warning and updates itself, but
  new versions reach it later than the other options, after Microsoft
  reviews each one. It contains the desktop app only, with the `dfstudio`
  command and the file associations; the `dfs` command-line runner comes
  with the installer and winget.

Every package from the releases page contains the desktop app, the `dfs`
command-line runner, the CoolProp library and the example projects (in the
`examples` folder of the installation; open them with *File > Load
example…*). Examples installed under Program Files are read-only: use *Save
as* to keep your changes.

On Windows, if another program was already chosen as the default for
`.ees` files, Windows keeps that choice and may ask which program to use
the next time you open one: pick DeltaF Studio and *Always*. DeltaF Studio is
also listed under *Open with* for every file type it registers. On macOS,
double-clicking a `.df` or `.dfs` file starts DeltaF Studio but does not load
the file yet; use *File > Open* or drop the file on the window.

To build from source instead (Rust ≥ 1.85; CoolProp is fetched
automatically as a prebuilt library; see [BUILDING.md](BUILDING.md)):

```bash
cargo build --release
./target/release/dfstudio                       # desktop app
./target/release/dfstudio model.df              # open a project or script
./target/release/dfs run examples/rankine.dfs   # command line
```

The app restores the last session (script, settings, plots, diagram) when it
starts without a file. You can also drag a `.df` or `.dfs` file onto the window.

## 2. A first model in five minutes

1. *File > New* (`Ctrl+N`) and type:

   ```
   "Simple Rankine cycle"
   P[1] = 0.1 [bar];  x[1] = 0                    "pump inlet: saturated liquid"
   h[1] = enthalpy(Water, P=P[1], x=x[1]);  s[1] = entropy(Water, P=P[1], x=x[1])
   P[2] = 100 [bar]
   h_s[2] = enthalpy(Water, P=P[2], s=s[1])
   eta_p = 0.8
   h[2] = h[1] + (h_s[2] - h[1])/eta_p
   ```

   While you type, the variable names and the line numbers turn **green**
   (determined), **orange** (more equations needed) or **red**
   (over-specified). The Variables panel on the right counts the open
   degrees of freedom.
2. Press **F2** (or *Solve*). Values appear in the Variables panel; the
   status bar reports the number of blocks and the largest residual.
3. Click a variable in the panel: the editor dims every line that does not
   contain it, so you see at once where it is used.
4. *File > Save as…* and choose `.df` (full project) or `.dfs` (text script).
   For a new project the first *Save as* switches **auto save** on.

`File > Load example…` opens the examples folder to pick a model. Each
example is a commented script that introduces the language, with a cycle
diagram, a solved parametric table, a goal seek or optimisation and plots:

| Example | Shows |
|---|---|
| Simple Rankine | property calls with two inputs, an efficiency equation solved for its unknown, `Duplicate`, a two-input parametric table and its 3D surface, a T-s diagram, goal seek |
| Simple Brayton | real-gas air, back-work ratio, efficiency and specific work against the pressure ratio (two y axes), optimisation of the pressure ratio |
| Recuperated Brayton | a heat exchanger by its effectiveness, a user `Function` (LMTD), property calls inside `Duplicate`, goal seek and optimisation |
| Refrigeration | saturation functions, superheat and subcooling, a mass flow that results from the capacity, P-h diagram, goal seek on the COP |

The installers write these projects from the scripts in the `examples`
folder of the source tree (`dfstudio --write-examples DIR`).

## 3. The window

| Area | Content |
|---|---|
| Menu bar | File, **Edit**, Solve, Units, View, Help |
| Toolbar | Solve button and the tabs: Equations, Solution (sub-tabs Variables, Arrays), Analysis (Parametric table, Optimization), Plots, Define cycle (Diagram, Components) |
| Variables panel (Equations tab) | status, role, value and display unit of every variable |
| Problems panel (bottom) | errors, warnings, over-specified equations, failed blocks; click to jump to the line |
| Status bar | last action, auto-save indicator, compile / analysis / solve times |

The Equations tab has two sub-views: **Editor** and **Dependencies**
(section 6.3).

### 3.1 Variable names (View > Variable names)

Outside the editor, variable names are typeset as in EES's formatted
equations: `eta_th` shows as η with subscript th, `m_dot` as ṁ, `T[1]` as T
with subscript 1. This applies to the Variables panel, the Solution tab
(variables and arrays), Initial values, the Dependencies graph and panel,
parametric table headers, study results, the cycle diagram and its PDF
report, and plot axes, legends and read-outs. Text boxes, drop-down lists
and selectors keep the names as written.

| Written | Shown | Rule |
|---|---|---|
| `T_sat` | T with subscript sat | `_` starts a subscript |
| `eta_is_t` | η with subscript is,t | further `_` parts join the same subscript |
| `T_c__1` | T, subscript c, which has its own subscript 1 | `__` goes one level deeper (`___` two, ...) |
| `x\|2`, `h\|o_f` | x², h° with subscript f | `\|` starts a superscript; a lone `o` is the degree sign; super- and subscripts of one symbol are stacked |
| `eta`, `Delta_P` | η, Δ with subscript P | a part that is exactly a Greek letter's name; capitals only where they differ from Latin letters (`Nu` stays Nu) |
| `m_dot`, `x_ddot`, `v_bar`, `u_hat`, `a_tilde`, `F_vec` | ṁ, ẍ, v̄, û, ã, F⃗ | accents on the symbol they follow (also inside a script: `W_c__dot`) |
| `T_star`, `c_prime`, `T_infinity` | T*, c′, T with subscript ∞ | |
| `T[1]`, `T_in[1,2]` | T₁, T with subscript in,1,2 | array indices are subscripts |

*View > Variable names > As written* shows every name exactly as in the
script, as before. *Show raw names too* adds a column with the name as
written to the Variables panel and the Solution variables. Copied tables and
CSV files always use the names as written.

### 3.2 Units with exponents (View > Units)

Compound units are shown with exponents instead of `/`, with a thin space
between factors (as in the SI Brochure): `kJ/kg` as kJ kg⁻¹, `kJ/kg-K` as
kJ kg⁻¹ K⁻¹, `W/(m^2*K)` as W m⁻² K⁻¹, `m^3/kg` as m³ kg⁻¹. Degree
scales get their sign: `C` as °C, `F` as °F, `R` as °R, and the differences
`dC`, `dF` as °C, °F (a temperature difference is written in the scale's
unit, SI Brochure §2.3.1); `kJ/kg-C` is kJ kg⁻¹ °C⁻¹. Other simple units
(`kW`, `bar`, `K`) do not change. This applies wherever a unit is shown:
unit columns and the closed unit drop-downs, column headers, value labels
of the cycle diagram and the PDF report, plot axes, legends and read-outs.
Open drop-down lists, text boxes, copied tables, CSV and Python exports keep
the units as written, and units are always typed the usual way.
*View > Units > As written* shows `kJ/kg` everywhere, as before.

### 3.3 Numbers in result tables (View > Numbers)

Values in result tables have the same number of decimal places, 3 by
default (*View > Numbers > Decimal places*, 0 to 10), and each column is
aligned on the decimal point, so that values can be compared at a glance.
A value is in scientific notation when fixed notation would keep fewer than
two significant digits (below 0.01 with 3 decimals) or when it is 10⁷ or
more: `1.234e-8`, `1.235e9`, which can be pasted into a script as it is.
Exact zero is `0.000`.

For example, a column with 300.15, 101325, 0.005, 0.00000001234 and
1234567890 is shown as

```text
   300.150
101325.000
     5.000e-3
     1.234e-8
     1.235e9
```

This applies to the Variables sidebar, Solution (variables and arrays),
parametric tables, the cycle's States table and its PDF report, and the
streams and results of components. Text boxes, the cycle diagram's labels,
plot ticks and read-outs keep their own formats, and copied tables, the
Arrays *Export CSV…* and Python exports keep full precision. *Export >
Tables* (section 7.1) writes the numbers as they are shown.

## 4. Writing equations

The full syntax is in [LANGUAGE.md](LANGUAGE.md). In short:

* one equation per line, or several separated by `;`, in any order and with
  the unknown on either side: `h[2] - h[1] = w_p`;
* comments: `"..."`, `{...}` (both may span lines) and `// ...`;
* arrays `T[1]`, `T[i+1]` with `Duplicate i = 1, N ... End`, `Sum(...)`;
* properties: `enthalpy(CO2, P=P[1], T=T[1])` and the other property
  functions, in model units; `PropsSI`, `HAPropsSI` in SI;
* `Function` / `Procedure` for logic (`If`, `Repeat`, `While`, `For`).

### 4.1 Editor aids

* **Live structure.** Each edit is re-analysed about 120 ms after you stop
  typing; with *Solve > Live solve while typing* the determined part is also
  solved, and the toolbar's Solve button is hidden (F2 still solves).
* **Completion** (`Ctrl+Space`, or while typing): functions, property
  names, fluids, variables, directives and, inside `[...]`, units.
  Signature help appears inside calls. The list follows what is being
  written:
  * after `enthalpy(` it opens by itself with the fluids, those the model
    already uses first, then common working fluids, then every other one;
  * after `enthalpy(Water, ` it offers the state inputs not given yet
    (`P=`, `T=`, `h=` ...), and after `P=` the variables that are
    pressures first (by their inferred dimension, else by their name, e.g.
    `P_cond`), then the rest;
  * after `12 [` the units, those of the left-hand variable's quantity first;
  * at the start of a line variables, keywords and directives; inside an
    expression variables, functions and constants.

  A name that starts with the typed text comes first, then one where it
  starts a word (`cond` finds `P_cond`), then a fuzzy match. **Tab**
  accepts the selected suggestion; `Enter` starts a new line and closes the
  list; arrow keys, Page Up/Down and the mouse wheel move through it.
  *Edit > Suggestions shown* sets the height of the list, in rows.
* **Insert menu / Library.** *Insert* opens the Library window at one of
  its sections; *Help > Library* opens it too. Every entry can be searched
  and put at the editor's cursor (double-click or *Insert*):
  * **Property call builder**: choose the fluid model (pure and pseudo-pure
    fluids, water IAPWS-IF97, incompressible liquids and solutions,
    mixtures, humid air), the fluid, the property and its state inputs. The
    inputs offer only valid names for the chosen function (one input for
    `t_sat`, three with `P` for humid air, the ideal-gas option) and a list
    of the model's variables of the right quantity, with their values. The
    call is shown as it will be written (with `;` in decimal-comma
    scripts); *Evaluate* computes it, with the numbers given or with the
    model's current values, before it is inserted.
  * **Mixture editor** (model *Mixture*, *Edit…* next to the mixture):
    components with their fractions in mol % (default), mass % or vol %
    (equal to mol % for gases), with the other basis and the molar masses
    alongside; presets (natural gas without sulfur, with sulfur as H2S,
    lean; dry air; biogas; syngas; LPG; R407C, R410A, R404A); the molar
    mass, LHV and HHV of the mixture; and *Combustion products of this
    fuel*: complete combustion with dry air at an excess-air ratio λ, with
    the air/fuel ratio, which replaces the mixture by its products. The
    *Ideal-gas mixture* option writes `'...::Ideal'`, for hot gases and for
    components CoolProp has no interaction parameters for (it warns when so).
    The editor gives the properties of the mixture at a reference
    temperature and pressure (15 °C and 101.325 kPa by default, ISO 13443):
    M (kg/kmol), density (kg/m³), cp (kJ/kg-K), and LHV and HHV (kJ/kg,
    kJ/kmol, MJ/Nm³) with reactants and products at the reference
    temperature (Kirchhoff's law, as ISO 6976). A *Flow* of the mixture or
    of its flue gas, in mass, molar or normal-volume units (Nm³/s, Nm³/h,
    Nm³/day, Sm³/h; 1 Nm³ = 44.61503 mol, ideal gas at 0 °C and 1 atm), is
    shown in the other units with its thermal input, and gives the flows of
    fuel, air and every combustion product (mol %, dry mol %, mass %, kmol,
    kg and Nm³ per second, hour or day).
  * **Property functions**, **math functions**, **constants**, **keywords
    and directives** (inserted as a template, e.g. a `Duplicate ... End`
    block), **state inputs** with their unit in the model, and **units** by
    quantity.
  * **Fluids**: every fluid by group (CoolProp, liquids and heat-transfer
    fluids, humid air) with molar mass, critical temperature and pressure;
    *Builder* uses it in the property call builder.

  A whole line (a builder call with a result variable, a template) goes on
  a new line after the cursor's line, or into it when it is empty.
* **Bracket matching.** Hover over a `(`, `[` or `{` (or its closing
  partner), or put the caret next to one, and both brackets of the pair
  are highlighted in blue; a bracket without a partner is highlighted in
  red. Braces are matched as (nested) comments.
* **Clipboard.** `Ctrl+C`, `Ctrl+X` and `Ctrl+V` use the system clipboard,
  so text can be copied to and from other programs.
* **Focus** a variable by clicking it in the Variables panel (click again,
  or `Esc`, to clear): lines that do not contain it are dimmed and its
  occurrences are marked.

### 4.2 Edit menu

| Command | Effect |
|---|---|
| Undo / Redo (`Ctrl+Z`, `Ctrl+Y` or `Ctrl+Shift+Z`) | editor history |
| Find (`Ctrl+F`), Replace (`Ctrl+H`) | opens the find bar above the editor; see below |
| Format script (`Shift+Alt+F`) | indents the bodies of `Function`, `Procedure`, `Duplicate`, `If`, `Repeat`, `While`, `For`; aligns trailing comments at the *comment column*; puts one space around top-level `=` and `:=` and after `;` and `,`; removes trailing spaces and repeated blank lines. The equations never change; formatting is undoable. |
| Format on save | format before every save (on by default) |
| Format when the editor loses focus | format when you click outside the editor (on by default) |
| Comment column, Indent | layout options (default 60 and 4) |

### 4.3 Find and replace

`Ctrl+F` (or *Edit > Find*) opens the find bar; `Ctrl+H` (or *Edit >
Replace*) opens it with the replace row. A selection on one line becomes
the search text; a selection over several lines becomes the search range.

* Every match is highlighted, and the bar shows "k of N". `Enter` or `F3`
  goes to the next match, `Shift+Enter` or `Shift+F3` to the previous one
  (both wrap around).
* **Aa** matches case; **ab|** matches whole words only (`T` then skips the
  `T` in `T_1`); **In selection** limits search and replace to the text
  selected when it is switched on (marked in blue in the line numbers).
* **Find all** lists every match with its line; click one to go to it.
* **Replace** (or `Enter` in the replace field) replaces the selected match
  and moves to the next one. **Replace all** replaces every match (in the
  selection, when *In selection* is on); **Before cursor** and **After
  cursor** replace only the matches before or from the cursor (the start
  of the selection).
* Each replacement is one undo step (`Ctrl+Z` in the editor). `Esc` closes
  the bar.

## 5. Units

The [units guide](UNITS.md) (also *Help > Units guide*) explains in depth
how model units, unit literals, inferred dimensions, display units,
conversions and custom units work, with the traps to avoid and worked
examples. In short, DeltaF Studio separates three things:

1. **Model unit system**: the units in which every equation is evaluated
   (*Units* menu, or `$UnitSystem` in the script, which takes precedence).
   A new model is in SI, and values the script gives no unit are shown in
   the display unit system, Engineering by default (°C, bar, kJ/kg, kW): SI
   needs no unit factors and no `abstemp`. *Units > Show those variables
   in* switches them between the display unit system and the model units.
   Presets: Engineering (°C, bar, kJ), SI (K, Pa, J), SI kPa (K, kPa, kJ),
   Imperial (°F, psia, Btu), or a custom one: `$UnitSystem SI C bar kJ`.
2. **Unit literals**: a number followed by `[unit]` is *converted* to the
   model unit system: `P = 10 [bar]` gives 1000 in a kPa model. Use
   `[dK]`, `[dC]`, `[dF]`, `[dR]` (or `[deltaC]`, ...) for temperature
   *differences*: they convert by the degree size alone (1 dC = 1 dK =
   1.8 dF = 1.8 dR), without an offset; `dT = 5 [K]` is read
   as an absolute temperature (−268.15 °C in a °C model). Write differences
   without a unit or with `[dK]`.
   **Absolute temperatures in equations.** Every equation is evaluated in
   the model units, so in a °C model `T` is in °C, also in `T^4` or `T1/T2`.
   Property calls need nothing: they take temperatures in the model unit and
   convert them themselves. Where an equation needs the *absolute*
   temperature (radiation, ideal-gas laws, Carnot efficiency, temperature
   ratios), write `abstemp(T)`: T + 273.15 in a °C model, T + 459.67 in a °F
   model, T itself in a K or R model. The Stefan–Boltzmann constant `sigma#`
   is in model units, so `Q = eps*sigma#*A*(abstemp(T_s)^4 - abstemp(T_0)^4)`
   gives Q in the model power unit (kW in Engineering) in any unit system.
   Alternatively, choose K as the model temperature unit and show °C with
   display units.
   A unit at the end of an equation, after a space, applies to the
   variable the equation computes: in `a = b - c/d + e [bar]`, where `d` is
   the unknown, `d` is given the unit bar (shown in bar, and checked
   against bar). The value is in model units, like every other value.
3. **Display units**: how a value is shown. Set them per variable in the
   Variables panel, with `$Units T[*] = C, W_net = MW`, with a trailing
   comment `h[1] = ... {kJ/kg}`, per quantity with *Units > Units per
   quantity*, or all at once with *Units > Display units preset*. Only
   dimensionally compatible units are offered; the dimension of each
   variable is inferred from the equations.

### 5.1 Starting from a preset and changing single quantities

*Units > Units per quantity* lists the physical quantities (temperature,
pressure, specific enthalpy, mass flow rate, molar enthalpy, ...) with the
unit each is shown in and, in brackets, how many variables of the model
have that quantity. Pick a unit to show **every** variable of that quantity
in it; *Preset* (or *As in the script*, before any preset) goes back. For
example: *Display units preset > Engineering*, then *Units per quantity >
Mass flow rate > t/h*: temperatures in °C, pressures in bar, enthalpies in
kJ/kg and mass flows in t/h. Quantities you changed are shown in bold.

Two entries are not dimensions of their own:

- **Temperature difference**: temperature variables written in a
  difference unit in the script (`dT_sh = 5 [dK]`, `dT_lm = ... {dK}`).
  They are offered dC, dK, dF and dR, here and in the unit dropdown of each
  variable, never C, K, F or R (which would add the scale offset). A preset
  shows them in the difference unit of its temperature unit: dK in SI, dC
  in Engineering, dF in Imperial.
- **Dimensionless (per unit / percent)**: `-` shows every dimensionless
  value per unit (0.85), `%` in percent (85 %). It covers values written in
  `[-]` or `[%]` and ratios computed from dimensional values, not angles
  (`deg`, `rad`), nor a bare number without a unit, whose dimension is not
  known: write `eta = 0.85 [-]` to include it. Presets leave it alone.

A value is shown in the first unit found in this order:

| | Set with | Reset by |
|---|---|---|
| 1. the variable's own unit | unit column of the Variables panel or the Initial values table | a preset; a new unit for its quantity; *Clear per-variable units* |
| 2. the unit of its quantity | *Units per quantity* | a preset |
| 3. the unit of the last preset | *Display units preset* | another preset; *Reset display units* |
| 4. the script's unit | `$Units`, `{unit}`, `[unit]` after the equation | |
| 5. the display unit system (Engineering for a new model), or the model unit system | *Units > Display unit system* and *Show those variables in* | choosing *Model units* |

Dimensionless values (`-`, `%`) are only changed per variable. The preset
and the per-quantity units are saved in the `.df` file (`unit_prefs` in the
`PROJ` section); files from earlier versions open with their per-variable
units and no preset.

**Mass and molar units.** kJ/kg and kJ/kmol are different quantities, not
two units of one: converting needs the molar mass of the fluid, and a
variable does not know which fluid it belongs to (a cycle may carry water
and CO₂). So *Specific enthalpy* offers only per-mass units, and molar
units apply to variables whose dimension is per amount of substance.
Define those in the script, for example

```
h_m[1] = h[1]*molarmass(Water)    // kJ/kmol in the Engineering system
```

and choose their unit under *Molar enthalpy / energy*. The amount of
substance is counted in kmol in the metric unit systems, as the molar
mass is in kg/kmol, so `h*molarmass(...)` is in kJ/kmol and
`R#/molarmass(Nitrogen)` is the specific gas constant in kJ/kg-K.

The structural check also flags equations whose terms have different
dimensions (Problems panel, grey "unit check" entries).

### 5.2 Custom units (currencies, people, emissions, ...)

Any unit name that is not a built-in unit is a **custom unit**: `EUR`,
`USD`, `pax`, `CO2`, `trips`. DeltaF Studio does not interpret it; each
custom unit is a dimension of its own, combined with the physical units as
usual:

```
C_inv = 12 [MEUR]
c_om  = 300 [kEUR/yr]
OM    = c_om*20 [yr]
Total = C_inv + OM [EUR]          // 18e6 EUR
c_el  = 0.25 [EUR/kWh]
Cost  = c_el*P*t                  // P in kW, t in h: EUR
e_CO2 = 0.2 [kg-CO2/kWh]           // converts to t-CO2/MWh
```

* **Prefixes.** `k`, `M`, `G`, `m`, ... (all SI prefixes, case-sensitive)
  are read on a custom unit when the rest of the name is also used in the
  script, directly or with another prefix: with `EUR` or `kEUR` somewhere,
  `MEUR` is 10⁶ EUR and `mEUR` 10⁻³ EUR. Otherwise the name is a unit of its
  own, so `pax` is never pico-`ax`.
* **Model unit.** Values are held in the custom unit without prefix, times
  the model unit of the physical part: `[MEUR/yr]` is held in EUR/s,
  `[EUR/kWh]` in EUR/kJ (kJ systems). A plain number without a unit is in
  that model unit, as for physical quantities.
* **Unit checking** treats custom units like physical ones: adding `EUR` to
  `EUR/yr` or to `USD` is flagged. There are no conversion factors between
  different custom units (EUR and USD are unrelated).
* **Notes and typos.** The first use of each custom unit gets an info note
  in the problems list, with a button that adds a
  `$CustomUnits EUR pax` line to the script; declared units have no note. A
  name one letter away from a built-in unit gets a warning instead (`kgg`:
  *did you mean 'kg'?*).
* **Names of built-in units.** Built-in units win: `a` is the ampere, `t`
  the tonne, `d` a day. Declare a name with `$CustomUnits a b` to use it as a
  custom unit in that script. A number is never a unit, and digits at the
  end belong to the name (`CO2`), unlike `m3` for built-in units.
* **Display units.** The unit column of the Variables panel and the Initial
  values table offer, for a custom quantity, every compatible unit written in
  the script plus its k, M and G multiples (`EUR/yr`, `kEUR/yr`,
  `MEUR/yr`). *Units > Units per quantity* lists each custom quantity of the
  model under *Custom units*. Display presets leave custom units as they
  are.
* A `{MEUR}` comment sets the display unit only with a custom unit the
  script already uses in `[...]` (so `{inlet}` stays a comment).

Built-in units also take the usual prefixes when the name is not in the
table: `Mt`, `kt`, `hPa`, `kbar`, `nm`, `mA`.

## 6. Solving, and understanding why a model does not solve

### 6.1 What happens when you press Solve

1. The equations are matched to the unknowns (each equation determines one
   variable) and split into the smallest blocks that must be solved together
   (Dulmage–Mendelsohn decomposition and Tarjan's strongly connected
   components; see [HOW_IT_WORKS.md](HOW_IT_WORKS.md) §4).
2. Blocks are solved in order. A block with one equation in one unknown,
   written explicitly, is a direct assignment; any other block is solved by
   Newton's method with line search, starting from the guesses.
3. If Newton's method cannot solve a block from its start values, a robust
   start-up tries again without guesses (a consistent start built from the
   block's own equations, continuation, several start points; see
   [HOW_IT_WORKS.md](HOW_IT_WORKS.md) §5.2), within the **time limit** set in
   *Solve > Time limit* (15 s by default, saved with the project; 0 turns it
   off). While a model is solving, the line next to the spinner shows the
   block being solved, the method in use (Newton, the robust start-up's tear
   iteration and start number, continuation), the residual and whether it is
   still falling, and the time used: a residual that keeps falling is worth
   waiting for, one that stops falling over several starts suggests initial
   values are needed. **Stop** ends the solve and keeps the values reached so
   far.
4. The status bar reports blocks, iterations and the largest scaled
   residual; a failed block is named in the Problems panel. After an
   explicit solve that fails, the *Model not solved* window says whether the
   time limit was reached (with *Solve again* with a longer limit) and which
   variables of the failing block would help most with an initial value:
   those the rest of the block follows from. An initial value for any other
   unknown of that block helps too; values for variables outside it do not.
   *Open Initial values* takes you to the table to enter them, and *Show the
   block in Dependencies* shows every unknown of the block with its equations
   and residuals.

### 6.2 Degrees of freedom and roles

The Variables panel header shows *determined / pending / over-specified*
counts and the open degrees of freedom. The role filter shows one group:

* **Inputs**: set directly by a constant (`x = 5 [bar]`) or fixed by a
  study;
* **Calculated**: computed from the equations;
* **Pending/over**: not determined yet (missing specifications) or
  over-specified (an equation too many: the Problems panel names it).

### 6.3 Dependencies view (Equations > Dependencies)

For the focused variable it shows how it is computed:

* the **block** that computes it, its type (explicit or Newton), iterations,
  residual and message; the matched equation and the other equations of the
  block, each with its residual;
* **Reads**: the variables the block uses (its direct inputs);
* **Read by**: the variables computed directly from it;
* **Solve path**: every block that must be solved before it, in order.

The **graph** below shows the whole model (default) or the focused variable
with everything upstream (blue) and downstream (orange), limited by
*Depth* if you wish. An edge u → v means "the block computing v reads u";
boxes group variables solved simultaneously. Click a node to focus it,
double-click it to open its equation; `Ctrl+scroll` zooms.

Typical uses: find why a variable is not free (e.g. a split fraction fixed by
an isothermal-mixing specification and a pinch constraint in the same
block), find the large Newton block that fails, see what a change of input
affects.

### 6.4 Convergence tips

* Give guesses close to the expected solution in *Equations > Initial
  values* (section 6.5) or in the script: `$Guess h[3] = 3000, T[5] = 400`
  (state enthalpies and entropies of a cycle help most).
* Bound variables that must stay in a range: `$Bounds x = 0 .. 1`.
  Temperatures, pressures and qualities used as property inputs are bounded
  automatically.
* Check that the unit system matches the literals (section 5).
* A singular Jacobian usually means the specification is not independent
  (e.g. the sum of balances that does not involve the unknowns): look at the
  failing block in the Dependencies view.
* Once a model has solved, the next solve starts from the previous solution
  (warm start). A `.df` project keeps its last solution, so a model that
  needed good guesses solves again right away when the project is reopened.

### 6.5 Initial values (Equations > Initial values)

Like EES's Variable Information, this table lists, for each variable solved
iteratively (in a Newton block):

| Column | Meaning |
|---|---|
| Start | Value the last solve started from, and where it came from: *guess*, *last* (last solution) or *auto* |
| Guess | Starting value. Empty: the last solution, else an automatic value (25 °C for temperatures, 1 bar for pressures, 0.5 for qualities, 1 otherwise) |
| Lower, Upper | Bounds. Empty: none, or the automatic bound shown in grey (temperature above 0 K, pressure above 0, quality 0 to 1, for variables used as property inputs) |
| Unit | Unit of the start, guess, bounds and solution; the same display unit as in the other tabs |
| Solution | Current value |

Type a value and press Enter; clear a cell to go back to automatic. Values
keep their unit: changing the unit converts them. A guess or bound typed
here replaces a `$Guess` or `$Bounds` of the script (whose values are shown
in grey). *All variables* lists every variable, *Use last solution as
guesses* copies the current solution into the Guess column, and the table is
saved in the `.df` project.

## 7. Results: the Solution tab

* **Variables** sub-tab: every variable with value and unit (filter, sort,
  *Copy table (TSV)* for Excel), block statistics and control-loop logs.
* **Arrays** sub-tab: one column per array, one row per index (the state table
  of a cycle). *Copy table (TSV)* and *Export CSV…* write it in display
  units with full precision.

### 7.1 Exporting all tables (Export > Tables)

*Export > Tables as Excel (XLSX)…* writes every result table of the project
to one workbook, grouped in a few sheets, in the order the model is built
and studied:

| Sheet | Tables |
|---|---|
| Variables | every variable (value, unit, role); arrays (one column per array, one row per index); initial values (guesses and bounds set) |
| Parametric | each parametric table: inputs, outputs, whether each run converged |
| Optimisation | goal-seek result; optimum (objective, decision variables, bounds) and the convergence history |
| Cycle | KPIs and the States table of the cycle diagram |
| Components | for each component, in the order of the Components sub-tab: its streams, then every result (section, quantity, value, unit, note) |

Values are in the display units and with the decimal places of the
tables in the app (*View > Numbers*). In the workbook they are numbers,
not text, with a number format that shows the same decimals; Excel or
LibreOffice shows them with the decimal separator of its own language.

*Tables as CSV…* writes the same tables one after the other in a single
file, each under a `# Sheet: table` line; *Tables as CSV, one file each…*
writes one file per table into a folder. CSV files follow the separators of
the equations (detected from the script; *Edit > Decimal and list
separators*, section 12): `1.5` and `,` between
values, or `1,5` and `;` for Spanish and other European conventions,
so that Excel opens them correctly in either language. They are UTF-8 with
a byte order mark, so units such as `°C` or `m³` read correctly.

*Export > Tables to include* chooses the groups to write (all by default;
kept with the project). Parametric tables, goal seek and optimisation
appear once they have been run in the session.

### 7.2 Report (Export > Report (PDF)…)

A vector PDF of the whole project, written directly (no LaTeX or other
tool), with the sections in the order the model is built, studied and
solved:

1. **Equations**, with line numbers (comments in grey);
2. **Initial values**: the guesses and bounds set;
3. **Results**: every variable (value, unit, role) and the arrays table;
4. **Parametric tables**;
5. **Goal seek and optimisation**: results and the convergence plot;
6. **Plots** of the Plots tab, in the current plot style (section 9);
7. **Cycle**: the flowsheet, the KPIs and the States table;
8. **Components**: for each component, its streams, its results by
   section and its charts (T-s, T-Q, energy chain).

The window sets the paper (A4, A3, A5, Letter, Legal), the orientation,
the units and the sections (all by default); the choices are kept with the
project. **Units** is either *display units* (default) or *model units*:
- *display units*: every value as the app shows it (the Units menu: a unit
  chosen for a variable, then for its quantity, the preset, the script's
  unit, the display unit system). Quantities that are no variable
  (component results such as specific work or pressure drops, the CoolProp
  columns of the state tables, the axes of T-s and P-h plots) follow the
  quantity choices, the preset and the display unit system.
- *model units*: every value in the unit system of the model
  (`$UnitSystem`), whatever the Units menu sets. Initial values stay in the
  unit they were entered in.
Sections follow one another without page breaks, so short ones share a
page; long narrow tables (the variables) are set in two or three columns,
and tables wider than the page are split into groups of columns that
repeat the first one. Values have the decimals of the tables in the app
(*View > Numbers*), and variable names are typeset as on screen. Pages
carry the project name and *page / pages* at the foot. The cycle's
*Export PDF report…* button (Diagram settings) still writes the one-page
flowsheet report.

## 8. Studies

The **Analysis** tab has two sub-tabs.

* **Parametric table**: choose input columns (each row fixes them; their
  `x = constant` equations are disabled automatically) and output columns,
  fill rows (linear spacing), run. Rows are solved in parallel: first a few
  spread over the table, then those between them, each starting from its
  solved neighbours. While the table runs, rows appear as they are solved, and the line
  next to the spinner gives the rows done and those being solved and, for a
  row that takes longer than a second, its block, method and residual;
  **Stop** ends the run (rows not started stay empty). *Copy (TSV)* exports
  the table. A project holds any number of
  tables, each with its own inputs, outputs and rows: the bar above the
  table selects one, and *+ New table*, *Name*, *Duplicate* and *Delete*
  manage them. Plots choose their table in *Table* (shown when there is
  more than one).
  The results stay when the script or the table changes, and a notice above
  the table (and above the plots that draw it) says that they are of an
  earlier version of the model and why: the equations or the input columns
  changed, the inputs changed in some rows, or an output added since is not
  computed. Run the table to update them, or undo the change: the notice goes
  away when the equations, the unit system, the files the script reads and
  the inputs are again those the table was solved for. Comments, layout,
  `$Guess`, `$Units` and the script's own value of an input column do not
  matter. Only *Clear* and *full grid* delete results. They are kept in the
  `.df` file and when the program is closed and opened again, and follow the
  display units. A variable that sets a `Duplicate` or `Sum` range or an
  array index cannot be an input: those are fixed when the script is
  compiled.
* **Optimization** holds goal seek and optimisation; the result of each
  is shown next to its own *Run* / *Optimise* button.
  * **Goal seek / parameter matching**: conditions `Y = value` or
    `Y1 = Y2` with as many varied variables as conditions.
  * **Optimisation**: maximise or minimise a variable over bounded decision
    variables (Brent for one variable, Nelder–Mead, differential evolution),
    with a convergence plot (best objective per evaluation, in display
    units; hover for the values). *Apply to script* writes the optimum into
    the `X = value` equations (keeping literal units) and re-solves.
* **Control loops** in the script: `$Control vary P[7] to make T[2] = 333`
  are applied on every solve.

To free a variable for a study it must be an input: if it is *calculated*
(section 6.2), remove one of the specifications that determine it.

## 9. Plots

The Plots tab holds any number of plots, saved with the project.

**Colours.** A colour button opens a picker with a hex field and **Copy**
and **Paste**: copy a colour in one picker and paste it in another (Paste
also takes `#rrggbb`, `#rrggbbaa` or `r, g, b` text copied elsewhere).
Where the element can be translucent (series lines and markers, bars,
slices, waterfall steps, histogram, box and violin fills, composite and
VLE curves, psychrometric processes, Sankey nodes and bands) the picker
also has an **opacity** slider; the button then shows the colour over a
checkerboard. Opacity is kept in every export (PNG, SVG and PDF; EMF, which
has no transparency, mixes the colour with the background) and in the
Python script (`alpha=`).

* **XY**: columns of a parametric table, arrays by index, or the
  optimisation history. Per series: line colour, line style and width;
  marker colour, shape and size (the marker colour follows the line colour
  until you change it; right-click its button to make it follow again, so
  e.g. a black dashed line with red square markers is possible); legend
  text and **Right y axis** (secondary axis, e.g. efficiencies next to
  powers; its grid is aligned with round numbers of the left axis).
  **Data labels** (off by default) write the y value next to the points:
  *All values*, or *Values at* a list of point numbers counted from 1,
  with ranges (`1, 3, 5-8`). They are shown with the decimals of
  *View > Numbers* and placed like the other labels (below).
  An empty *y label* / *y2 label* is filled automatically from the series
  on that axis: one series gives `name [unit]`, several give their names
  separated by spaces, with one unit when they share it
  (`W_net Q_in [kW]`) or each its own (`eta_th [-] W_net [kW]`).
* **Property diagram**: T-s, P-h, P-v, h-s and T-h with saturation dome,
  isobars through the states (*Isobar labels* shows or hides their
  pressures) and the cycle path; *State numbers* and *Process labels*
  show or hide the two kinds of labels independently; map the arrays holding
  T, P, h, s, v and give the state order (`1,2,3,4,1; 5,6`).
  Without further options, consecutive states at equal pressure are joined
  along the isobar and the others by a straight line. **Compute
  processes** joins every pair of consecutive states by the process the two
  states describe, classified from the ratio r of the actual to the
  isentropic enthalpy change, r = (h_b − h_a)/(h_s(P_b, s_a) − h_a):
  * *compression* (pressure rise, 1 ≤ r ≤ 5) and *expansion* (pressure
    drop, 0.05 ≤ r ≤ 1): the path at the constant polytropic (small-stage)
    efficiency that ends at the outlet state (Dixon & Hall, 2014, ch. 2),
    labelled with the isentropic efficiency η_s = 1/r or r;
  * *throttling* (pressure drop, |r| < 0.05): h constant;
  * *heating* and *cooling* (anything else, including equal pressures):
    along the isobar, or, with a pressure loss, with P varying linearly with
    h between the inlet and outlet isobars; phase-change points are
    included, so the path is flat across the dome.
* **3D**: x, y, z from a parametric table (surface for a full grid,
  scatter otherwise).

**+ New plot…** opens a menu of every kind, in four groups. Every chart
reads any data: the columns of a parametric table, the arrays of the
solution, the optimisation history, or values typed as **expressions** of
the solution's variables (`W_PT`, `W_comp_el - W_MC - W_AC`,
`m[5]*(h[5] - h[6])`, with `+ - * / ^`, `abs sqrt exp ln log10 min max`
and `pi`), evaluated in the display units; the panel shows each value as
you type. Variables of one quantity are all taken in the unit of the first
one (or in that of the axis or field they are typed for), so powers in kW
and MW can be added or drawn together. Every chart is drawn on screen from the same description as the
exported figure, so the journal presets (IEEE, Elsevier, ...), fonts, sizes
and colours apply to it as to the other plots, and *Export* writes it as
SVG, PDF, EMF, PNG, JPEG or a Python (matplotlib) script.

* **Charts**
  * **Bar chart**: typed values (one bar per item, several series side by
    side) or table rows (one group per row, one bar per column); grouped,
    stacked or 100 % stacked, vertical or horizontal; bar width, gap,
    outline, value labels (outside, inside or centred), sorting, and each
    bar its own colour for a single series.
  * **Waterfall (cascade)**: items marked *Start*, *+ Add*, *− Subtract*
    or *= Total* (a total is the running sum); colours for increases,
    decreases and totals, connectors and value labels. E.g. from the gross
    to the net power through each auxiliary consumption.
  * **Pie / donut**: hole size, start angle and direction, exploded slices,
    labels (name, value and/or percentage, inside or outside, hidden below
    a share), and a centre text (`{total}` for the sum).
  * **Scatter coloured by a variable**: x, y and a third column as colour
    (colour maps viridis, plasma, inferno, magma, cividis, coolwarm and
    single-hue scales, reversible, with a colour bar), optionally a fourth
    as marker size.
* **Distributions** of one or more columns: **histogram** (bins by number,
  width, Sturges, Freedman–Diaconis or automatic, the larger of the last
  two as numpy's `auto`; counts, probability or density, cumulative;
  overlaid, stacked or side by side), **box plot** (quartiles by linear
  interpolation, as numpy; whiskers at 1.5 IQR after Tukey (1977), at the
  extremes, or at the 5th/95th percentiles; mean, outliers, jittered
  points) and **violin plot** (Gaussian kernel density with Scott's or
  Silverman's bandwidth, with an inner box or quartile lines).
* **Maps and flows**
  * **Contour map / heat map** of z(x, y) on a full grid, such as a
    two-input parametric table: filled contours, contour lines with values,
    both, or a heat map of cells with their values; levels by number or
    typed, colour map and colour bar, smoothing of the filled bands.
  * **Sankey / Grassmann diagram**: flows *from* → *to* with any value
    (energy, exergy, mass, cost). A flow ends in a node, as an **output**
    (arrow to the right, e.g. the net power), as a **loss** (arrow turning
    down, e.g. the stack) or as **destroyed** (a band narrowing to a point,
    for exergy destruction). Nodes are placed in columns by their longest
    path from a source; a flow back to an earlier column (e.g. the
    compressor work fed back from the generator) is drawn as a loop under
    the diagram. The Grassmann look draws every band in one colour with
    thin nodes (Szargut, Morris & Steward, 1988; Bejan, Tsatsaronis &
    Moran, 1996). Values, percentages of the input, colours by source,
    target or one colour, node colours, labels and columns can be set.
* **Thermodynamics**
  * **Property diagram** (above), also **P-T**, with the **supercritical
    region** (T > T_c and P > P_c) shaded and the **Widom line**, the
    locus of the maximum of c_p along supercritical isobars up to three
    times P_c (Simeoni et al., 2010; Banuti, 2015). Both can be shown on
    every property diagram.
  * **Composite curves (T-Q, pinch)**: hot and cold streams between two
    states of the model (the fluid's real T(h), across phase changes) or
    with linear T(Q) from inlet and outlet temperatures and a duty. Views:
    hot and cold **composite curves**, the **grand composite curve** of the
    problem-table cascade, or each stream alone; ΔT_min (a number or an
    expression), the minimum hot and cold utilities, the pinch and the
    recovered heat (Linnhoff & Hindmarsh, 1983; Kemp, 2007). The
    **Exchanger chain** view needs no streams: it draws every heat
    exchanger of the cycle diagram with its four streams connected side by
    side on one duty axis, each in its own interval with its own hot and
    cold profiles (those of its T-Q chart), so that no line joins two
    different exchangers. The exchangers are ordered by the duty-weighted
    mean temperature of their cold side (cooler, recuperators, then the
    heat-input exchangers), as listed in the diagram, or in a **custom**
    order: the side panel lists the exchangers in drawing order, and the
    ⏶/⏷ arrows move one up or down (which switches to the custom order;
    an exchanger added later goes after the others, by cold-side
    temperature). Any exchanger can be left out with its box, and dashed
    separators, the exchanger names and each exchanger's **minimum
    approach** can be shown: a dashed marker between the hot and cold
    profiles where they are closest, labelled with that temperature
    difference (`ΔT = 4.7 °C`) to the plot's *Decimals*. The names and the ΔT labels can be dragged on the plot; a
    moved label keeps its place within its exchanger's interval when the
    order changes or exchangers are left out. The profiles are computed
    once per solution (and per cycle diagram), so restyling the plot, its
    colours or its labels does not compute them again.
  * **Mixture phase diagram (T-x-y, P-x-y)** of a binary mixture with
    CoolProp's Helmholtz-energy mixture model, of the GERG-2008 form
    (Kunz & Wagner, 2012; Bell et al., 2014):
    bubble and dew curves at a pressure or a temperature, or the phase
    envelope of one composition with the pure fluids' vapour-pressure
    curves, and states of the model as marks. Points where CoolProp's flash
    fails (near mixture critical points) are left out and counted above
    the chart.
  * **Psychrometric chart** at any pressure (a number or a variable) from
    CoolProp's humid-air model (ASHRAE RP-1485; Herrmann, Kretzschmar &
    Gatley, 2009): relative humidity, wet-bulb, enthalpy and volume lines,
    and the model's air states (T with w, RH or h per kg of dry air)
    joined in the given order (`19,20`).

**Logarithmic axes** (*log x*, *log y*; on by default for the pressure
of P-h and P-v diagrams) are drawn as on log paper: strong lines at each
decade and fainter lines at 2, 3, ... 9 times the decade, which crowd
towards the next decade. Decades are labelled; within a few decades 2 and 5
are labelled too, and every line when less than a decade is visible.

**Plot style** (*View > Plot style*) sets the look of every plot, on
screen and in exported figures, from a journal preset: **IEEE** (the
default: serif, 8 pt, black/red/blue/green with cycling line styles and
markers, 88.9 × 66.7 mm single column), **Science** (SciencePlots defaults),
**Nature** (sans serif, 7 pt, 89 mm), **Elsevier** (sans serif, 8 pt,
90 mm), **Presentation** (14 pt, 160 × 100 mm) and **Classic**
(Okabe–Ito colours). The palettes follow SciencePlots and Paul Tol's
colour-blind-safe schemes. Choosing a preset restyles the series of every
plot; the colours, line styles, widths and markers set afterwards on a
series are kept. *Dark plot background* inverts the background and text;
*Customize…* opens the export window, where every value of the style
(typeface, font size, line, marker and axes widths, ticks in or out, minor
and mirrored ticks, grid, legend position and frame, figure size) can be
changed. The style is saved with the project.

**A plot's own style.** The export window of a plot (its **Export…**
button) edits that plot only: the first change there (size, font size,
label size, legend, colours, preset...) gives the plot its own copy of the
style, used for it on screen, in exported and copied figures, in the report
and in its Python script, and saved with the project. The other plots keep
the shared style, and *View > Plot style* no longer changes this one.
**Use shared** drops the plot's own style; **Apply to all plots** makes it
the shared style of every plot. *View > Plot style > Customize…* edits the
shared style.

**Exporting a figure.** The **Export…** button of a plot, of the cycle
diagram (Diagram settings panel) and of each component chart (T-s, T-Q and
energy-chain charts in the Components sub-tab) opens a window with a live
preview of the file exactly as it will be written. Formats: **PDF**,
**SVG** and **EMF** (vector; EMF pastes into Word and PowerPoint as an
editable picture) and **PNG** and **JPEG** (raster, at the chosen
resolution, 600 dpi by default, stored in the file). *Zoomed region* exports
the part of the plot shown on screen instead of the whole data range. The
format, resolution and last folder are remembered between exports.

**Figure width.** The *Size* of a plot or chart (width × height in mm) has
buttons for the column widths of the style's journal, each setting the
height to 3/4 of the width; the cycle diagram, which is exported at a
*Scale*, has the same buttons, which set the scale that makes the figure
that wide (its text scales with it). The widths follow the publishers'
artwork guidelines:

| Preset | 1 column | 1.5 columns | 2 columns |
|---|---|---|---|
| IEEE, Science (SciencePlots) | 88.9 mm (3.5 in) | 135.4 mm (5.33 in)* | 181.9 mm (7.16 in) |
| Nature | 89 mm | 120 mm (120 to 136 mm allowed) | 183 mm |
| Elsevier | 90 mm | 140 mm | 190 mm |

\* IEEE defines only one-column and two-column (page-wide) figures
(IEEE Author Center, *Resolution and Size*); the 1.5-column width offered is
midway between them, for a figure set across the page that need not fill
it. Sources: Elsevier, *Artwork sizing*; Nature, *Final submission* and
*Nature final artwork* guide. The PDF page of an exported figure is exactly
the width and height set, in points (1 mm = 72/25.4 pt), and a PNG or JPEG
is that size at its resolution.
**Copy** puts the figure on the clipboard: on Windows as a vector picture
(EMF) together with PNG, SVG and a bitmap, so Office, Inkscape and image
editors each take the best one; on macOS and Linux as an image. The same
actions are in the **Export** menu for the current plot or diagram. Text is
set in Liberation Sans or Liberation Serif, metric-compatible with
Arial/Helvetica and Times New Roman, which PDF and EMF readers substitute
for them; 3D plots are not exported yet.

**Axis limits and steps.** The export window has *x axis*, *y axis* and,
for a plot with a right axis, *Right y axis* rows with three fields: from,
to and the major tick *step*. Empty fields keep the automatic values (all
the data with 5 % margins, or the zoomed region, and round steps); a number
fixes that value exactly (`0` to `1`, `-1000` to `10`, step `0.25`), and
each can be set alone. A comma or a point is accepted as the decimal sign.
The step applies to linear axes. The values are remembered for each figure;
*All automatic* clears them.

**Right axis lined up with the left one.** As on screen, the right axis of
an exported figure is scaled so that each major tick of the left axis falls
on a round value of the right axis: both share the same horizontal grid
lines (with or without a grid drawn), in *All data* and in *As zoomed on
screen*. The right axis takes the smallest round step (1, 2, 2.5 or 5 ×
10ⁿ) for which all its data fit. With right-axis limits set by hand, or a
logarithmic left axis, the right axis gets its own ticks instead.

**Labels that do not overlap.** State numbers, isobar pressures, process
labels and data labels are placed, in this order, at the free position
nearest to their point: each label tries eight directions around the point
at growing distances and takes the position with the lowest cost, where
covering another label or the legend costs most, then covering a marker,
then a curve crossing the label, then the distance from the point. Labels
never leave the plot frame. A label that had to move away from its point is
joined to it by a thin **leader line** (on by default; *Labels: leader
lines*), drawn so as not to cross other labels or leaders; **boxes** puts
each label on a filled box with a thin border so it reads over curves and
the grid. This is a greedy form of the point-feature label placement
problem (Christensen, Marks & Shieber, 1995). The same placement is used on
screen.

**Grid and legend.** *Grid* sets the colour of the grid lines (*auto*: a
light grey) and their opacity; *Legend box* the colour of the legend
background (*auto*: the figure background) and its opacity (0 lets the
curves show through, as matplotlib's `framealpha`). Opacity is written as
true transparency in PDF and SVG and blended with the background in EMF,
which has no transparency. *Legend* places the legend at the best free
corner (*Best*), at one of the four corners, at the middle of one of the
four sides (*Upper centre*, *Lower centre*, *Centre left*, *Centre right*)
or outside the axes, at the right. *Legend size* and *Label size* scale the
text of the legend and of the labels (state numbers, isobar pressures,
process and data labels, chart annotations and the names of the exchanger
chain) from 0.5 to 2 times their default size; they are part of the style
and apply to every plot, on screen, in exported figures and in Python
scripts.

**Moving the legend and labels by hand.** On screen, drag the legend or
any label of a plot to put it where it reads best; dragging anywhere else
still pans the plot. A dragged legend keeps its place (as a fraction of
the axes) until a *Legend* position is chosen again in the style, which
puts every plot's legend back at that position. A dragged label is
centred where it was dropped and keeps that place in data coordinates
(it follows the axes when the plot is zoomed or panned); the labels not
moved keep their automatic placement.
**Reset labels** (in the plot's side panel, under *Grid* and *Legend*)
puts every moved label of the plot back in its automatic place. Moved
labels and the legend are saved with the project and used in exported
figures and Python scripts (`loc`/`bbox_to_anchor` of `ax.legend`).

**Locking a plot.** The **Lock** menu next to *Export…* and *Copy* keeps a
finished plot from being changed by mistake; exporting and copying stay
available. *Lock all* locks everything at once; each part can also be
locked on its own:

* *Labels and legend*: they can no longer be dragged, and *Reset labels*
  and a new *Legend* position in the style leave them where they are.
* *Pan*: dragging and scrolling no longer move the view (or turn a 3D
  plot).
* *Zoom*: Ctrl + scroll, pinch, box zoom (right-button drag) and dragging
  an axis no longer zoom (a 3D plot's scroll no longer zooms). With both
  pan and zoom locked, double-click no longer resets the view, so the
  region shown, and exported with *As zoomed on screen*, stays as it was.
* *Data and settings*: the plot's side panel is greyed out, the export
  window no longer offers its grid and legend, clicking a legend entry no
  longer hides a series, choosing a style preset leaves its series' colours,
  lines and markers as they are, and the plot cannot be deleted.

The button reads *Lock*, *Partly locked* or *Locked*. The locks are saved
with the project; a copy made with *copy* in the plot list starts
unlocked.

**Text in PDF and SVG.** Text is drawn as the shapes of the glyphs of the
bundled Liberation fonts, so a figure looks the same in every viewer,
whatever fonts are installed where it is opened, and the same as the PNG.
In PDF the text is also written invisibly over the shapes, so it can still
be searched and copied. For an SVG to edit in Inkscape or Illustrator, tick
*Editable text*: the text is then kept as text and shown in the fonts
installed there (Times New Roman or Arial, else a substitute, which can
change sizes and placement).

*Export > Python script (matplotlib)* writes or copies a self-contained
matplotlib script with the data and the current style (`STYLES` and
`FIGSIZE` at the top of the script). It uses
[SciencePlots](https://github.com/garrettj403/SciencePlots) when it is
installed, and LaTeX for the text when a LaTeX installation is found.

Hovering any plot (XY plots, property diagrams and the charts of the
component results) shows a vertical guide and a tooltip with the value of
every computed series at that x; where a curve crosses the guide more than
once (the top and bottom of a cycle in a T-s diagram) each crossing is
listed. Helper lines (saturation dome, isobars, isentrope, pinch marker)
are not read out. The guide snaps to computed points: within 10 px to a
state point, the start or end of a curve or the pinch, otherwise within
6 px to any computed point; only between points is the value interpolated
linearly. On a property diagram the tooltip names the state it snapped to.

## 10. Cycle diagram

The **Define cycle** tab has two sub-tabs: **Diagram** (this section) and
**Components** (section 11). A flowsheet whose streams are bound to state numbers, so labels read
`T[k]`, `P[k]`, `h[k]`, ... of the solution.

Layout: the **left sidebar** holds the component palette, the templates
and, when a component or stream is selected, its settings. The **right
sidebar** has two tabs, **KPI** and **States**, and below them the settings
of the whole diagram: *Lock*, *Stream labels* (style, size, cross
quadrants, stream variables, fluid properties) and *Diagram* (KPI box,
title, *Export PDF report…*, *Fit view*).

* **Templates**: the *Template* row under the palette inserts a complete,
  labelled cycle (simple Rankine, simple and recuperated Brayton,
  vapour-compression refrigeration). In an empty project the template also brings its
  equations, so it solves at once; in an existing drawing it is placed to
  the right, with state numbers that continue after the highest one in use.
* Drag components from the library; drag from an outlet port (red) to an
  inlet port (blue) to connect. `R` rotates, `M` mirrors, `Del` deletes.
* **Component library**, in collapsible groups with an icon each:

  | Group | Components |
  |---|---|
  | Turbines | turbine |
  | Compressors and fans | compressor, fan |
  | Pumps | pump |
  | Heat exchangers | heat exchanger, heater / boiler, cooler / condenser |
  | HRSG | economizer, evaporator, superheater, duct burner, SCR, duct, stack, fan |
  | Condensers and cooling | water-cooled condenser, air-cooled condenser (ACC), cooler, cooling tower |
  | Valves and piping | valve, pipe, mixer, splitter |
  | Sources and sinks | source, sink, stack |
  | Electrical | generator, motor |
  | Annotations | text |

  The specialised items use the results of a general one: economizer,
  evaporator, superheater and water-cooled condenser are two-stream heat
  exchangers (gas or steam = hot side, water = cold side), a fan is a
  compressor, a duct burner a heater, an ACC a cooler, SCR and duct are
  pipes (pressure loss) and a stack is a sink. The Components tab lists the
  diagram's components under the same groups.
* **Connection points** of turbines, compressors, pumps, mixers and
  splitters: select the component and choose, per port, where the stream
  meets it (*Connection points* in the left panel), or unlock streams and
  drag a stream end onto one of the orange circles drawn around the
  selected component. Turbines and compressors have points axially on
  either end face (3 or 4 points) and radially on the tilted upper or lower
  casing line at one of five stages (stage 1 is the first in the flow
  direction: the inlet end of a turbine, the suction end of a compressor);
  pumps have 3 points on each side, mixers and splitters one per side. Each
  machine keeps one inlet and one outlet; a multi-section turbine is drawn
  as turbines in series. Combined with rotate and mirror this gives any
  orientation with short, straight streams.
* Default ports: a pump's triangle points along the flow, with the inlet
  and outlet opposite each other on that axis; a mixer's two inlets are
  opposite each other with the outlet at 90°, and a splitter's two outlets
  are opposite each other at 90° to the inlet. Diagrams saved by 0.2 or
  earlier keep their streams where they were.
* Streams route with as few bends as possible. When you release a moved
  component it snaps (within 15 px) so that a port lines up with the port it
  connects to, which gives straight streams.
* Select a stream to set its **state number**, **colour** (fluid presets)
  and **fluid** (auto: the fluid the script evaluates that state with, as in
  `enthalpy(Air, T=T[4], P=P[4])`, also inside `Duplicate`; else the colour
  preset or the model's main fluid; or a CoolProp name; or *none / mixture*).
* *Stream labels*, two styles:
  * **cross** (default, the usual heat-balance layout): four numbers around a cross,
    P | T over m | h, with the state number just above and a unit legend
    in the top-left corner. The quadrants are detected from the array
    names (`P`, `T`, `m`, `h`) or chosen in the panel;
  * **box**: `T = 550 C` lines for the arrays ticked in the panel, plus
    optionally **density, specific volume and cp** (from CoolProp at the
    stream's P, h).

  Labels follow the zoom (*Resize labels with the view*, on by default;
  off keeps a fixed size on screen), in small (default), medium or large.
  A new diagram uses cross labels centred on the stream line (*Cross: on
  the stream*) without state numbers; *beside the stream* puts the label in
  the middle of its stream, on the side clear of components.
  Hover a stream to see all its values.
* **Lock**: components, streams, stream labels and text can be locked
  against moving or deleting; a new diagram starts with everything locked
  (untick *components* and *streams* in the Lock section to edit it). With labels
  unlocked, drag one to slide it **along its stream**, or choose *Drag
  labels: freely* (or hold Shift) to place it anywhere; *Reset label
  position* undoes it.
* The internal passes of exchangers, heaters, coolers and cooling towers,
  and the outline of turbines, compressors, pumps, valves, pipes, sources
  and sinks, take the colour of their streams. Component colours follow
  the light or dark theme (*View > Theme*).
* **Undo / redo**: `Ctrl+Z` undoes the last diagram edit (move, rotate,
  colour, connection, state number, deletion, labels, KPIs, options) and
  `Ctrl+Y` or `Ctrl+Shift+Z` redoes it; also *Edit > Undo / Redo* while
  the diagram or the Components tab is shown. A drag is one step; pan and
  zoom are not edits. While a text field has the cursor, `Ctrl+Z` undoes
  typing in that field. The history is cleared when another project is
  opened.
* Double-click an empty part of the canvas to fit the drawing to the view.
* **Hide the sidebars** for a larger view: `Ctrl+B` hides or shows the left
  sidebar and `Ctrl+Shift+B` the right one, or click the small arrow at the
  top of a sidebar (and on the thin strip left in its place to bring it
  back). This works in the Diagram and Components sub-tabs and in the Plots
  tab (left sidebar), and the choice is remembered.
* **KPIs** (KPI tab): label + variable; *Suggest* proposes powers, heats and
  efficiencies. The KPI box can be hidden from the canvas.
* **States** tab: one row per state number. The columns are the stream
  variables ticked under *Stream labels*, then the mass flow and the
  entropy from the model (an entropy the model does not compute is taken
  from CoolProp when the fluid's reference matches), then from CoolProp
  at the stream's P and h: vapour quality `x` (or *liquid*, *vapour*,
  *supercritical*), `dT_sat` (degree of superheating `T - T_dew`, positive,
  or of subcooling `T_bubble - T`, negative, at the stream pressure;
  *sat* inside the dome), density, cp and the fluid used. *Copy table
  (TSV)* copies it with names and units for a spreadsheet.
* *Export PDF report…* writes the diagram, the KPI table and the state table
  (A4 or A3 landscape); also `dfstudio --report model.df out.pdf`. The PDF
  keeps the canvas labels: cross or box style, state numbers shown or
  hidden, label size, positions, stream colours and the cross unit legend.

## 11. Component results

Double-click a component on the diagram, or open the **Components** sub-tab of *Define cycle*
(list by type; choose a component and the view: Summary, Streams, a table,
a chart, Parameters). Each report lists the streams in and out (fluid, m, T,
P, h, s, vapour quality x, degree of subcooling or superheating, ρ, cp),
then:

| Component | Results |
|---|---|
| Heat exchanger | duty of each side, heat loss (kW and %), thermal efficiency, effectiveness, end approaches, LMTD, **internal pinch over 400 duty steps plus the points where a stream changes phase** (warning when it is below the end approaches or when the temperatures cross), UA = Σ dQ/LMTD, NTU, area from U, pressure drops, **stepwise T-Q diagram**, process paths |
| Turbine, compressor, pump | power to/from the fluid, pressure ratio, **isentropic efficiency** and isentropic outlet state, volume flows, pump head and hydraulic efficiency, expansion/compression line with the isentrope, shaft connection |
| Generator, motor | machines on the shaft, gearbox/mechanical, electrical and VFD losses, electric power, shaft-to-grid efficiency, energy-chain chart |
| Pipe, valve | pressure drop (absolute, % of outlet and inlet), heat loss, temperature drop, velocity from a diameter |
| Heater, cooler | duty, thermodynamic mean temperature Δh/Δs, exergy of the heat |
| Mixer, splitter | mass and energy balances, inlet temperature difference, split fractions |
| Cooling tower | range, wet-bulb temperature and approach, effectiveness, evaporation, L/G, fan power |
| all with streams | entropy generation and exergy destruction T0·S_gen (dead state T0 set in the Components tab) |

**Parameters** (component panel or the Parameters view) are numbers in SI
or variable names, or products such as `eta_mec_t*eta_mec_gear`: `U` of a
heat exchanger, `eta_mech`, `eta_elec`, `eta_vfd` and the shaft machines of
generators and motors, `RH` and `fan` of a cooling tower, `D` of a pipe.

Process paths are evaluated with CoolProp:

* **compression and expansion** follow a path of constant polytropic
  (small-stage) efficiency: in each of 60 pressure steps
  dh = dh_s/η_p (compression) or η_p·dh_s (expansion), with η_p chosen so
  that the path ends at the outlet state (Dixon and Hall, 2014). Entropy
  then rises monotonically; an outlet below the isentrope (isentropic
  efficiency above 100 %) is flagged;
* **heat exchange and pipes**: P and h linear along the process at 120
  points, plus the exact points where the stream meets the saturation
  lines, so boiling and condensation corners lie on the dome;
* **valves**: isenthalpic, P logarithmic;
* the **T-Q diagram** uses 400 equal duty steps plus the phase-change
  points of both streams; UA and the pinch come from this profile. A
  dashed vertical line marks where the temperature difference is smallest,
  annotated *Pinch* (inside the exchanger), *Min. approach* (at an end) or
  *Cross* (negative), with ΔT and the duty fraction.

A chart opened in its own tab of the Components view fills the panel.

The saturation dome is drawn with 240 points, and only when the process is
near it: the dome is left out when it lies farther from the process than the
process's own extent on either axis (air compressed from 15 to 200 °C, dome
below −140 °C), so the axes fit the process. These profiles show what
happens inside the component, so an internal pinch or a temperature cross
is visible even when the end temperatures look fine.
Streams without a known fluid (e.g. a gas mixture defined by your own
functions) are drawn linear in h. A fluid chosen automatically is used only
if CoolProp reproduces the model's T(P, h) of the state.

## 12. Files

| | `.dfs` (script) | `.df` (project) |
|---|---|---|
| Content | equations only (plain text) | equations + display units, studies, plots, cycle diagram, last solution, tables, attached files, metadata |
| Format | UTF-8 text | binary container, compressed and checksummed (ARCHITECTURE.md §4) |
| Use | version control, diffs, sharing equations | sharing a complete, ready-to-open study |

`dfs pack` and `dfs unpack` convert between them.

**EES files** (`.ees`, `.EES`, text or binary) open directly, so models
written in EES can be run without retyping them: the equations and the
Variable Information (units, bounds, last solution as guesses) are
imported; tables, plots and diagrams are not. See MIGRATING_FROM_EES.md §1.

**Decimal comma.** Scripts written as `1,5` and `f(a; b)` (Spanish
or other European locales) are recognised and solved as they are. *Edit > Decimal
and list separators* converts the whole script between `1.5 / f(a, b)` and
`1,5 / f(a; b)`; formatting keeps the form of the script.

**Open recent** (*File > Open recent*): the last 10 files opened or saved
(`.df`, `.dfs`, `.ees`, newest first); hover a file for its full path. A file
that is no longer on disk is shown dimmed, and one that fails to open leaves
the list. *Clear recent files* empties it.

**Auto save** (*File > Auto save*): saves to the current file 3 s after the
last change. It is off for files you open (so opening a reference model never
modifies it) and switched on for a new project after its first *Save as*.
The status bar shows *auto save* when it is active.

**Unsaved changes.** While the project differs from its last save (the
script, settings, studies and their results, plots, the cycle diagram or
the attached files; panning and zooming the diagram do not count), the
title bar shows `*` after the file name and the status bar shows
*Unsaved changes* in orange. Undoing back to the saved state clears them.
*File > New*, *Open*, *Open recent*, *Load example*, dropping a file on
the window and closing the window ask first while there are unsaved
changes: *Save* (then go on, if the save succeeded), *Don't save*, or
*Cancel* (Esc) to stay with the project.

**One project at a time.** *File > New* and opening a file replace
everything of the previous project: a file opens with its own goal seek and
optimisation results, plots, parametric results and cycle diagram, and with
none of them if it has none. Goal seek and optimisation results are saved in
the `.df` (from 1.7.2).

**Project files** (*File > Project files…*): attach data, images or
references to a `.df`; they travel with it.

**Export simplified script** (*File > Export simplified script…*): the
equations rewritten in the classic syntax of EES-style solvers, to *Copy to
clipboard* or *Save as…* a text file:

* one equation per line (`a = 1; b = 2` is split), `1.5` and `f(a, b)`
  separators, and a `$UnitSystem` line for the model unit system;
* literals with a unit are written in model units (`10 [MPa]` becomes
  `100 [bar]` in a bar model) with the original in a comment, because such
  programs only check bracketed units and do not convert them; the unit of
  the variable each equation computes is added as a `{unit}` comment;
* fluid names follow the property model: the formula for the ideal gas
  (`CO2`, `H2O`, `N2`, `Air`) and the full name for the real fluid
  (`CarbonDioxide`, `Water`, `Nitrogen`, `Air_ha`), the model being the
  `::Ideal` / `::Real` suffix or the number of inputs (LANGUAGE.md);
  ideal-gas h, u, cp and cv keep only T, and an ideal-gas entropy from T
  alone gets P = 1 atm;
* `ifelse(a < b, x, y)` becomes `IF(a, b, x, y, y)`, `pow` and `**` become
  `^`, `d=` inputs become `v=1/(...)`, and `=`
  in a function body becomes `:=`;
* `PropsSI`, `Props1SI` and `HAPropsSI` become the named property and
  `AirH2O` functions, with their SI arguments converted to model units:
  `HAPropsSI('H', 'T', T + 273.15, 'P', P*1e5, 'R', RH)/1000` in a °C–bar
  model becomes `Enthalpy(AirH2O, T=T, P=P, R=RH)`; when no conversion
  written in the script cancels it, the result is converted back to SI
  (`(Enthalpy(Water, T=T, x=0)*1000)`), so the equation keeps its meaning;
* `For` and `While` loops, which EES does not have, become an equivalent
  `Repeat ... Until` behind an `If` (so that a loop that runs zero times
  still runs zero times); `ElseIf` becomes `Else` plus a nested `If` with
  its own `EndIf`; `not` is removed by flipping the comparison
  (`not (a < b)` → `a >= b`); and every operand of `and` / `or` is put in
  parentheses, because EES evaluates them from left to right without
  precedence;
* `atan2(y, x)` becomes `atan2_df(y, x)`, a short function written at the
  top of the export; functions and procedures are moved before the first
  equation, where EES requires them.

A `For` loop is translated as

```
i := a
If (i <= b) Then
Repeat
  ...
  i := i + s
Until (i > b)
EndIf
```

with `>=` / `<` for a negative step, and with the bound and the step kept
in `i_end` / `i_step` when the body changes them (DeltaF Studio evaluates
them once). After the loop `i` is one step past `b`, where DeltaF Studio
leaves the last value; the loop variable should not be used after the
loop.

Anything without an equivalent (`$Guess`, `$Bounds`, `$Units`, `$Control`,
CoolProp backends and mixtures, `PropsSI` outputs without a named function
such as `Phase`, ...) is commented on its line
with *NOT TRANSLATED* and listed, with the line of the original script, in
the header. `dfs export model.dfs` prints the same text.

## 13. Command line and Python

```bash
dfs run model.dfs [--units eng|si|si-kpa|imperial] # solve and print
dfs check model.dfs                                # structure only
dfs info model.df                                  # sections of a project
dfs pack model.dfs -o model.df [--attach f.csv] [--project state.json] [--table name=file.csv]
dfs unpack model.df outdir/                        # script, project.json, results.csv, tables, files
dfs export model.dfs                               # simplified script (one equation per line)
dfstudio --report model.df report.pdf              # cycle report without a window
```

`dfs` exits with status 0 on success, 1 or 2 when the file cannot be read
or the model has errors, and 3 when `dfs run` does not converge, so it can
be used in scripts and continuous integration.

Python reader (standard library only; numpy and pandas optional), from a
clone of the repository: `pip install ./python`.

```python
import dfpy
p = dfpy.load("model.df")
p.results["eta_th"]; p.results.array("T"); p.tables["Parametric"].to_pandas()
```

## 14. Keyboard shortcuts

| Key | Action |
|---|---|
| F2 | solve |
| Ctrl+S / Ctrl+O / Ctrl+N | save / open / new |
| Ctrl+Z, Ctrl+Y (Ctrl+Shift+Z) | undo, redo |
| Shift+Alt+F | format script |
| Ctrl+Space | completion (Tab accepts) |
| Ctrl+F, Ctrl+H | find, find and replace |
| Enter / Shift+Enter, F3 / Shift+F3 | next / previous match |
| Esc | close completion, clear the focus |
| R, M, Del (cycle diagram) | rotate, mirror, delete |
| Ctrl+Z, Ctrl+Y (cycle diagram) | undo, redo diagram edits |
| Ctrl+scroll | zoom (dependency graph, diagram) |
| Ctrl+B, Ctrl+Shift+B | hide / show the left, right sidebar (cycle diagram, plots) |

## 15. Troubleshooting

| Symptom | Cause and remedy |
|---|---|
| A temperature is −268 °C | a temperature difference written with `[K]` or `[C]`: use `[dK]` or no unit |
| A value is 1000× too large | a literal in another unit than intended, or a display unit (e.g. `{kJ/kWh}` on a quantity computed in other units): check section 5 |
| "block n did not converge" | poor guesses or an infeasible specification: open the variable in Dependencies, add `$Guess` values, check the specification range |
| Orange variables remain | degrees of freedom open: add specifications (Variables panel, *Pending/over* filter) |
| Red equation | over-specified: remove it or free one of its variables |
| Cannot vary a variable in a study | it is *calculated*: remove one of the specifications that determine it (Dependencies shows which) |
| Component results show "—" | the stream has no state number, or the arrays are not named T, P, h, s, m, or the fluid is unknown (set it on the stream) |
| CoolProp error for a fluid name | use a CoolProp name or alias (`CO2`, `Water`, `R134a`, `'INCOMP::MEG-30%'`) |
