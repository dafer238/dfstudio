# Changelog

All notable changes to DeltaF Studio (formerly DF Studio) are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.10.1] - 2026-12-28

### Fixed
- **Parametric tables: rows far from the script's values could converge to
  another solution of the equations**, such as the trivial one with zero
  flow, although the rows around them did not (1.10.0; in 1.9.1 it depended
  on the number of processor cores). The first rows of a table, among them
  the last one, started from the solution of the script; now only the one
  nearest to it does, and the others continue from one another. Run again
  the tables made with 1.10.0 that have such rows.

## [1.10.0] - 2026-12-28

A faster version, with the same solutions as 1.9.1 except where 1.9.1 was
wrong: the next section lists every fix that changes a number.

### Results that change
The solution of a model changes if it has one of these:
- **Negative temperatures with a unit**: `T = -10 [C]` in a K model gave
  -283.15 K instead of 263.15 K (and `-40 [F]` in a °C model, -4.44 °C instead of -40 °C); the
  same in `$Guess`, `$Bounds` and `$Constant`. Literals in the model's own
  unit were right.
- **`ifelse(x = 1, a, b)`** gave `a` whatever `x` was.
- **Real mixtures whose fractions do not add up to 1**
  (`'Methane[90]&Ethane[10]'`) are normalised, as documented.
- **Arguments given by name to a user function** were taken by position.
- **Degrees mode** (`$UnitSystem ... deg`): `sin(30 [deg])` gave 0.00914;
  `atan2` answered in radians.
- **Units with powers without `^`** (`h-1`, `kJ kg-1 K-1`) lost the sign of
  the power; `mPa-s` was read as MPa·s.
- `T1 = 300; P1 = 5 {bar}` gave the unit to both equations.
- **Edited functions**: after changing a `Function`, a call with the same
  arguments could return the value of the old version.
- **Results that depend on a block that failed** were computed from its
  leftover values and shown as solved. They are now marked as not solved,
  and no time is spent iterating on them.
- **Parametric tables**: the last digits can differ from those of 1.9.1 (at
  most 1e-7 in relative terms in the tables compared), because the rows start
  from other neighbours; see *Changed*.

These no longer give a number, but an error or a warning:
- **`t_sat(Water, T=...)` and `p_sat(Water, P=...)`** took the value as the
  other quantity: now an error.
- **Studies that vary the range of a `Duplicate` or `Sum`** kept the range of
  the script: now an error.
- **A name a function reads but never sets** (a typing mistake) is reported.

The solution was right, but the value shown, drawn or exported was not:
- **Arrays with elements in different units** (`P[1] = 1 [bar]`,
  `P[2] = 500 [kPa]`): the Arrays table and its CSV, the exported tables, the
  state table and cross labels of the cycle diagram and the array plots
  wrote each element in its own unit under the heading of the first (1 and
  500 under *bar*). Every element is now in the unit of the heading.
- **Charts with values in different units**: in bar, waterfall, pie, Sankey
  and distribution charts, `500 [kW]` and `2 [MW]` were drawn as 500 and 2;
  an expression such as `W_1 + W_2` added them so. All are now taken in the
  unit of the first. Pressures, temperatures, duties and mass flows typed in
  the composite curves, psychrometric chart and phase diagrams are read in
  the unit the field asks for.
- **An angle of a model in degrees shown in radians** kept its number.
- **Changing the display unit of a parametric output** left the numbers in
  the old unit under the new heading.
- **Removing an output while its table runs** put values under the wrong
  heading.
- The results of a component of the cycle diagram kept the old units and
  decimals after changing them, until the next solution.

### Changed
- **Faster solves, with the same results**: models dominated by property
  calls solve faster (4.8 to 23 times on the sCO2 projects, 1.5 to 3 times on
  small cycles; 4 cores). The solutions, the iterations
  and the start-up are those of 1.9.1, bit by bit:
  - a property at a state already calculated is taken from memory instead of
    repeating CoolProp's iteration, and one flash gives every output the
    model asks for at that state;
  - a trial step of Newton's method is given up as soon as the residuals
    known so far rule it out;
  - the costly equations of a block are shared between the processor cores.
- **Faster compilation while typing**: the molar mass of an ideal gas is
  looked up once, not at every use (the largest sCO2 model: 62 ms to 8 ms).
- The `solve_bench` example (`cargo run --release -p dfcore --example
  solve_bench -- model.df`) measures the time and memory of compiling and
  solving a model.
- **Parametric tables keep their results** when the script, the columns or
  the rows change, with a notice above the table and its plots that they are
  out of date and why. The notice goes away when the equations and inputs are
  again those the table was solved for.
- **Faster export, reports and files**, with the same output: figures have
  the same pixels and vector content as in 1.9.1, tables the same values.
  JPEG and PNG images are encoded, PDF pages, attached files and project
  sections compressed, and component results of a report computed on all
  cores; component results are computed once per report instead of twice;
  coordinates are written without the general number formatter; images need
  about half the memory; looking for unsaved changes no longer copies the
  project. PNG files are several times smaller. `cargo test --release -p
  dfapp --features bench-io bench_io -- --nocapture` measures time and
  memory of each operation.
- **Parametric tables give the same results on any computer**: the rows a row
  starts from depended on the number of processor cores, which changed the
  last digits. They are now solved from coarse to fine, each from the
  interpolation of its two solved neighbours, in an order that depends only
  on the table, so the results are the same to the last bit on any number
  of cores (unless a row reaches the time limit).
- **Parametric tables: less work and memory**: the equations that no input
  changes are solved once for the whole table, goal seek or optimisation; a
  row that fails in a directly computed equation is not tried again from
  other start values; rows keep only what the table needs. Tables with many
  rows without a solution are much faster.
- **Large parametric tables no longer slow the window down**: only the rows
  in view are formatted on each frame (20 000 rows: 0.4 ms instead of 12 ms).
- **Lighter interface**: the window is drawn again only when something
  changes (before, it was redrawn without pause, also with nobody at the
  keyboard). The curves of the property, psychrometric and mixture diagrams
  are kept between solutions and computed on several threads, and the tables
  of variables and arrays, the routes of the cycle diagram and the
  dependency graph are no longer worked out again in every frame. What is
  drawn does not change. The `ui_bench` benchmark (`cargo test --release -p
  dfapp --features uibench ui_bench -- --ignored --nocapture`) times a frame
  of each part of the interface.

### Fixed
Lost data:
- **Closing and opening the program** lost the parametric results, and the
  next save of the `.df` dropped its attached files and study results.
- **Projects that opened empty** after an optimisation whose first points
  had no solution: the tables, plots, cycle diagram and studies were in the
  file but could not be read. These files now open in full.
- **A part of a project that cannot be read** (damaged, or written by a
  newer version) no longer empties the others. The status line names it, and
  Save asks for a new file instead of overwriting the original.
- **Data of a newer version** in a project was announced as kept, but lost
  on the next save.
- **Saving a script** (`.dfs`, `.txt`) no longer risks losing it if the
  program or the disk fails halfway: the old version stays until the new one
  is complete.
- A failed auto-save was reported as saved.
- Scripts and CSV files in Windows-1252 (ANSI) lost their accents, and a CSV
  file with a byte order mark (Excel "CSV UTF-8") its first column name.

Crashes:
- A function that calls itself without end, `$Bounds` with the lower bound
  above the upper one, a malformed `$Control`, a huge `Sum` range, and a goal
  seek after the script changed closed the program.
- A 3D plot or colour bar of values that differ only in the last digits used
  all the memory and closed the program.
- **Abort when the program ends** ("double free or corruption") if another
  thread was still calculating properties, or ending, at that moment.
- Closing the program could end in a crash (after the project had been
  saved or the changes discarded): the analysis thread freed its CoolProp
  states while the library was being unloaded.

Other:
- **Letters in PDF reports**: Ñ, Á, Ü, ¿, ç, €, typographic quotes and
  other characters of Western European languages were printed as `?`.
- **`dfstudio --report`** solves with the files attached to the project or
  next to it (`$Include`, lookup tables) and with its initial values.
- **Parametric rows no longer use up each other's time limit**: a row waiting
  for a gradient computed in parallel could be given another row to solve
  meanwhile, whose time counted against its own limit and whose function
  warnings could mix with its own.
- An idle window kept a processor core busy.
- The Dependencies view could show the tables of an earlier model when a
  new analysis took the place in memory of an old one.
- Parameter matching did not read the files of `$Include` and lookup tables,
  and ignored the Initial values table.
- Contour lines were missing where z is constant along a row or column of the
  table, and came out in pieces with coordinates above about 1e7 (a pressure
  in Pa).
- The fluid of a script with decimal commas was not found by the property
  diagrams, composite curves and cycle diagram, and one named in a comment
  counted.

## [1.9.1] - 2026-12-10

### Added
- **Hide the Variables panel** of the Equations tab with the chevron on its
  title row or Ctrl+Shift+B, as the side panels of the cycle and plot
  windows; a thin strip shows it again.

### Changed
- **Cold start no longer depends on the order of the equations**: the
  robust start-up's tearing sweep visits a block's equations and unknowns in
  an order of their own (equation text, variable name), so any arrangement
  of the script tears the same variables and follows the same path. When
  the first start fails, the sampled starts are screened by their leftover
  residual and iterated from the best one, instead of in sequence. On the
  multiple-recompression sCO2 model, six arrangements of each of two
  versions of the script now all solve in 9-11 s from a cold start (before:
  7 s to over 60 s, two of twelve not solved within 60 s). The
  `order_bench` example (`cargo run --release -p dfcore --example
  order_bench -- model.df`) times a model under shuffled equation orders.
- **Export settings per plot**: changes in a plot's export window (size,
  fonts, label and legend sizes, colours, lines, markers, ticks, grid,
  preset) apply to that plot only. The plot keeps its own style, on screen,
  in exported and copied figures, in the report and in its Python script,
  and saves it with the project; the other plots keep the shared style
  (*View > Plot style*). **Use shared** and **Apply to all plots** in the
  export window undo or spread it. Projects from earlier versions open with
  every plot in the shared style.

### Fixed
- **Status of a live solve**: while a value is typed digit by digit, each
  keystroke starts a live solve. The status line next to the spinner showed
  the state of the solve still queued (nothing) while an older one ran, and
  the spinner stopped when that older solve finished although the newest
  still ran. Now a newer solve stops the one it supersedes (whose result is
  discarded), so the solve of the text on screen starts at once instead of
  after the time limit of an intermediate value; the status line always
  describes the solve that runs, including its compile and analysis; and
  the spinner stays until the newest result.
- **Live solve no longer drifts to another solution while a value is
  typed**: each solve used to start from the last result, including those
  of half-typed values. On the multiple-recompression sCO2 model, typing
  730 → 7 → 630 → 747 °C ended with a converged cycle of negative
  efficiency (η_net -0.45 at 630 °C, -0.39 at 747 °C) instead of the
  solution a cold start finds (+0.4255 and +0.4759). Solves now start from
  the last converged solution that stood 5 s with no edit; the latest
  result is tried only when that fails, and a failed solve no longer
  overwrites the start values. The *Live solve while typing* option
  explains this on hover.
- **Report title block**: a long subtitle (unit system, size, solve status)
  wraps short of the date, at its separators, instead of running under it.

## [1.9.0] - 2026-12-09

### Added
- **Exchanger chain (T-Q)**: a view of the composite-curves plot that draws
  every heat exchanger of the cycle diagram on one duty axis, each in its
  own interval with its own hot and cold profiles, ordered by cold-side
  temperature (or as in the diagram), with separators, names and, on
  request, each exchanger's minimum approach. Unlike the composite curves,
  no line joins the streams of two different exchangers.
- **Custom order of the exchanger chain**: the side panel lists the
  exchangers in drawing order, with arrows to move each one up or down.
- **ΔT labels on the exchanger chain**: *Minimum approach* labels each
  exchanger's marker with its smallest temperature difference, at the
  plot's *Decimals*.
- **Labels and legends moved by hand**: on every plot, the legend and any
  label (state numbers, isobar pressures, process and data labels, chart
  annotations, exchanger names) can be dragged on screen; dragging
  elsewhere still pans. Moved labels are saved with the project, used in
  exported figures and Python scripts, and put back in their automatic
  place by **Reset labels**. Labels not moved keep their automatic
  placement.
- **Legend positions at the middle of each side** (upper centre, lower
  centre, centre left, centre right), besides the corners, Best and
  Outside.
- **Legend size and label size** sliders in the plot style (0.5 to 2 ×),
  on screen, in exported figures and in Python scripts.
- **Lock menu for plots**, next to Export and Copy: lock everything, or
  each of labels and legend, pan, zoom, and the plot's data and settings,
  so that a finished plot is not changed by mistake; exporting and copying
  stay available. Locks are saved with the project.
- **1.5-column figure width** in the export window for every journal
  preset (IEEE and SciencePlots had only one and two columns), and the
  one, one-and-a-half and two-column buttons for the cycle diagram too,
  which set the scale that makes the figure that wide.

### Changed
- **Parametric tables retry failed rows from their neighbours**: after all
  rows are solved, each row that did not converge is solved again from the
  solution of the nearest converged row (inputs scaled by their range), and
  again (at most three passes, each from a closer neighbour) while this
  converges new rows. Two-input grids, whose parallel chunks begin far
  from the base point, converge in regions they missed before.

### Fixed
- **Exchanger chain no longer lags**: its profiles (a few hundred property
  calls per exchanger) and the composite curves are computed once per
  solution and cycle diagram, and a plot's chart once per change, instead
  of on every change of a slider, a colour or the style; moving a label
  does not recompute the chart.
- **Decimals of the exchanger chain**: the *Decimals* setting applies to
  its labels (it had no effect in that view).
- **Solve time limit honoured by Newton**: the first Newton runs of a block
  now stop at the solve's time limit as the robust start-up does, so a model
  (or a parametric row) that cannot be solved fails within about that limit.
  A block with slow iterations (functions with loops, such as a pinch check
  over a heat exchanger) could before run its 60 short Newton iterations
  regardless: a failing row of a recompression cycle took 92 s with a 2 s
  limit, and now takes 9 s.
- **Python scripts follow the legend position**: `ax.legend` gets the
  style's position (it was always matplotlib's `best`).
- **Screen legend of property diagrams** lists the same entries as the
  exported figure.
- **IEEE two-column width**: 181.9 mm (7.16 in, IEEE's page width), not
  181 mm.

## [1.8.2] - 2026-12-08

### Fixed
- **Symbols in exported figures**: the Q̇ of the heat-integration (pinch)
  axes is typeset like any other dotted name, so its dot sits centred over
  the letter in every format; an accent typed as a Unicode combining mark
  (`Q̇`) is also drawn over its letter in PDF, SVG, PNG and JPEG.
- **Degree sign**: temperature units on degree scales show as °C, °F and °R
  (also inside compound units such as kJ kg⁻¹ °C⁻¹), on screen and in every
  export, whenever *View > Units > With exponents* is on (the default);
  values in plot labels and tooltips (pinch, wet-bulb lines, component
  charts) too.
- Names with a superscript (`h|o_f` → h°f) are typeset in free text such as
  titles, axis labels and plot annotations.

## [1.8.1] - 2026-12-08

### Added
- **Parametric table progress and Stop**: while a table runs, the rows
  appear as they are solved, a line next to the spinner gives the rows done,
  the rows being solved and, for a slow row, its block, method and residual,
  and **Stop** ends the run.

### Changed
- **Faster parametric tables**: a function with a loop (such as an exchanger
  pinch search) is differentiated by forward differences with its arguments
  evaluated in parallel, and each row after the second of a block starts
  from the extrapolation of the two before. The RC and MRC sCO2 models over
  24 turbine inlet temperatures take 13-14 s instead of 28-30 s (4 cores).
- Parametric tables use the project's time limit (*Solve > Time limit*)
  for each row; they used the default.

## [1.8.0] - 2026-12-07

### Added
- **Cold start without initial values for harder models.** The robust
  start-up now iterates on the few torn variables of a block with Newton's
  method, replaying the block's causal order from them so every iterate is
  a consistent state (the sequential-modular method of flowsheet
  simulators), from up to 64 start points. The five native sCO2 benchmark
  models (Brayton, recuperated Brayton, RC, MRC, Echogen) and a native EIB
  model solve with no initial values; RC, MRC and Echogen did not before.
- **Fluid-aware start values.** An unknown enthalpy, entropy or density
  that is an input of a property call starts from its value at the known
  pressure and a nearby temperature, or from the exact inversion of the
  call when its output is known (h from T and P), instead of 1 kJ/kg.
- Seed ranges per fluid: torn temperatures and pressures are spread over
  the range of the known states of their own fluid.
- A single torn variable is also bracketed over its range and bisected,
  which crosses jumps such as u(T, P) at saturation (closed systems heated
  through the phase change).
- **Live solver status** next to the spinner: block, method (Newton, tear
  iteration and start, continuation and λ), residual and whether it is
  falling, and the time used, to decide whether to wait or stop.
- `dfs run --time-limit s` sets the robust start-up time limit.
- **New plot menu**: *+ New plot…* in the Plots tab lists every kind in
  groups (charts, distributions, maps and flows, thermodynamics), replacing
  the separate XY / property / 3D buttons.
- **Charts** that read any data (table columns, arrays, the optimisation
  history, or typed expressions of the solution's variables), drawn on
  screen as exported and following the plot style presets: bar charts
  (grouped, stacked, 100 %), waterfall (cascade) charts, pie and donut
  charts, scatter plots coloured by a variable, histograms, box plots,
  violin plots, contour maps and heat maps, Sankey and Grassmann diagrams.
- **Thermodynamic charts**: composite and grand composite curves (T-Q,
  pinch analysis; the pinch is marked, or for a threshold problem, which
  has none, the closest approach of the curves), T-x-y / P-x-y diagrams and
  phase envelopes of binary mixtures, and the psychrometric chart.
- **P-T phase diagram**, and on every property diagram the supercritical
  region and the Widom line (maximum of c_p along supercritical isobars).
- **Copy and paste colours.** Every colour picker has a hex field and Copy
  and Paste buttons: copy a colour in one picker and paste it in another.
  Paste also reads `#rrggbb`, `#rrggbbaa` or `r, g, b` text copied in
  another program.
- **Opacity** in the colour pickers of series lines and markers, bars, pie
  slices, waterfall steps, histogram, box and violin fills, composite and
  VLE curves, psychrometric processes and Sankey nodes and bands, kept on
  screen, in every export and in the Python script. Older projects open
  fully opaque.

### Changed
- Default time limit of the robust start-up: 15 s (was 10 s). Projects
  keep the limit they were saved with.
- An equation that calls a costly user function (one with a loop) is not
  solved by scalar iteration during the start-up; it stays a residual.
- Evaluating part of an equation (an argument of a property call) no longer
  evaluates the rest of it.

### Fixed
- Exporting a figure no longer stops when an axis label starts with a
  character of several bytes, such as `°C`.
- The Python export of plots writes names with accents or combining
  characters (`Q̇`) as valid Python strings.
- Selecting another plot no longer marks the project as having unsaved
  changes.
- The clipboard icon and other symbols in the colour picker drew as boxes:
  egui's monochrome emoji fonts are now bundled.

## [1.7.3] - 2026-12-06

### Added
- **Report units**: the *Export report (PDF)* window has a *Units* choice,
  *display units* (default) or *model units*. With model units every value
  of the report is in the model's unit system (`$UnitSystem`), whatever the
  Units menu sets.

### Fixed
- The report, the exported tables and the component panels now give every
  quantity in the display units, also those that are no variable: component
  results (specific work, isentropic outlet enthalpy, pressure drops,
  temperature differences), the component streams tables (which were always
  in bar, C, kJ/kg) and the CoolProp columns of the States table (s,
  dT_sat). The axes and isobar labels of T-s and P-h plots are in the
  display units too; they were in the model units.
- The optimisation note of the report no longer repeats the optimum in
  model units (the Optimum table gives it in the report's units).

## [1.7.2] - 2026-12-06

### Added
- **Unsaved changes indicator**: while the project differs from its last
  save, the title bar shows `*` after the file name and the status bar shows
  *Unsaved changes* in orange. The comparison covers everything a save
  writes (script, settings, studies and results, plots, cycle diagram,
  attached files); panning and zooming the diagram do not count, and undoing
  back to the saved state clears the mark.
- **Save before losing changes**: *File > New*, *Open*, *Open recent*,
  *Load example*, dropping a file on the window and closing the window ask
  first while there are unsaved changes: *Save* (then go on, if the save
  succeeded), *Don't save* or *Cancel* (also Esc).
- Goal seek and optimisation results (values, history, result lines) are
  saved in the `.df` file and restored when it is opened.
- The PDF report footer shows the version of DeltaF Studio that wrote it.

### Changed
- State tables (cycle States table, component streams, exported tables)
  start with m, P, T, h, s, x, followed by the other columns as before.

### Fixed
- Opening a file or starting a new project no longer keeps anything of the
  previous project: optimisation and goal seek results, the cycle diagram,
  plots, parametric tables, initial values, editor and diagram undo
  histories and the warm start are reset, then filled from the opened file
  only. A study or solve still running for the previous project is
  discarded.

## [1.7.1] - 2026-12-05

### Changed
- **New models use SI model units, shown in Engineering units.** A new
  model, and a script without `$UnitSystem` run with `dfs`, is evaluated in
  SI (K, Pa, J, kg, m, s), which is coherent and absolute: no unit factors
  and no `abstemp` are needed. Values the script gives no unit are shown in
  the new *display unit system* (SI, Engineering or Imperial; Engineering
  by default: °C, bar, kJ/kg, kW), a new last step in the order of display
  units; *Units > Show those variables in* toggles them between the display
  unit system and the model units. Units from the
  script, presets and per-variable choices still take precedence. Projects
  keep the model unit system they were saved with, and scripts with a
  `$UnitSystem` line keep theirs; a script without one that relied on the
  former Engineering default needs `$UnitSystem Eng`.

## [1.7.0] - 2026-12-05

### Added
- **Robust start-up of Newton blocks**: a block that Newton's method cannot
  solve from its start values (e.g. a recuperated cycle started from the
  automatic 25 °C / 1 bar / 1 values) is solved again from a consistent
  start built by a tearing sweep of its own equations, then by Newton and
  Newton or fixed-point homotopies followed by pseudo-arclength
  continuation, from up to eight start points. Converged points that are
  singular (such as the zero-flow solution of a cycle) are rejected and
  deflated. Blocks Newton already solves are unaffected. The fallback has
  a 10 s budget per solve, so a model that cannot be solved fails in about
  that time. See docs/HOW_IT_WORKS.md §5.2.
- **Stop** button next to the spinner while a model is solving: stops the
  solve, keeps the values reached so far and marks the blocks not solved.
- *Solve > Time limit* for the robust start-up (saved with the project),
  and a *Model not solved* window after a failed solve: whether the time
  limit was reached (*Solve again* with a longer limit) and which variables
  of the failing block would help most with an initial value.
- `abstemp(T)`: absolute temperature in the model's degree size (K from °C,
  R from °F), for radiation, ideal gases and temperature ratios.
- `in_unit(x, unit)` and `from_unit(y, unit)`: a value in a named unit and
  back, whatever the model unit system, for correlations fitted in fixed
  units (temperature offsets, difference units and custom units included).
- Unit warnings for silent traps: a **unit factor** warning when a term's
  number is not in the model unit of its quantity (in Engineering, `v*dP`
  with bar is 100× too small, `c^2/2` and `g#*z` are in J/kg, `U*A*dT` in W);
  `T^3`/`T^4` of a °C or °F temperature (suggests `abstemp`); `in_unit` or
  `from_unit` with a unit of another quantity.
- **Units guide** (docs/UNITS.md, *Help > Units guide*): model units,
  literals, temperatures, property functions and constants, inferred
  dimensions, display units, unit factors, conversions, custom units and a
  checklist of traps.

### Changed
- `sigma#` (Stefan–Boltzmann) is now in model units like `R#`: 5.67e-11
  kW/m²-K⁴ in Engineering instead of the SI value, which gave radiation
  powers 1000 times too large in kW models.
- `g#` carries the dimension of an acceleration (m/s²), so `g#*z` is
  recognised as a specific energy and checked.

## [1.6.1] - 2026-12-03

### Added
- **dF and dR** temperature-difference units (a degree Fahrenheit or a
  rankine of difference, 5/9 K), next to dK and dC.
- *Units > Units per quantity*: **Temperature difference** (dC, dK, dF,
  dR), separate from absolute temperature, and **Dimensionless (per unit /
  percent)**, to show every `-` or `%` value per unit or in percent.

### Fixed
- A variable written in a temperature-difference unit (`{dC}`, `[dK]`)
  offered the absolute temperature units in its unit dropdown; choosing one
  lost the difference unit and added the scale offset (a 20 dC difference
  shown as 293.15 K). It now offers dC, dK, dF and dR, converted by the
  degree size alone, and display presets give it the difference unit of
  their temperature unit (dK in SI, dF in Imperial). An absolute unit saved
  for a difference by an earlier version is ignored.

## [1.6.0] - 2026-12-03

### Added
- *Process labels* option on property diagrams, independent of *State
  numbers*.
- Variable names written in free text are typeset everywhere in plots and
  exported figures: titles, axis labels and legend entries typed by hand,
  process labels (`eta_s` → η with subscript s), annotations and data
  labels; `[...]` in such text is shown as a unit.
- Figure export: major tick **step** for each axis (automatic by default).
- The right y axis of exported figures **lines up with the left one**
  (shared grid lines and round values), as on screen.
- *Isobar labels* option on property diagrams.
- SVG export: *Editable text* option (text as shapes by default).
- Figure export: hand-set **axis limits** (x, y and right y), automatic by
  default, remembered per figure; either end can be set alone.
- **Label placement** without overlaps, on screen and in exported figures:
  state numbers, isobar labels, process labels and data labels keep clear
  of each other, the plot frame, the legend, markers and curves, with
  optional **leader lines** (on by default) and **boxes**.
- **Data labels** on XY plots (off by default): the y value at every point
  or at selected points (`1, 3, 5-8`).
- Plot style: **grid colour and opacity** and **legend background colour
  and opacity** (true transparency in PDF and SVG).
- Figure export of plots, the cycle diagram and the component charts (T-s,
  T-Q, energy chain) as PDF, SVG, EMF, PNG and JPEG, from an **Export…**
  window with a live preview, a zoomed-region option and remembered
  settings, and **Copy** to the clipboard (vector EMF on Windows).
- Journal plot styles (*View > Plot style*): IEEE (default), Science,
  Nature, Elsevier, Presentation and Classic, with colour-blind-safe
  palettes, editable fonts, widths, ticks, legend and figure size, and a
  dark background option. The style drives both the screen and the export.
- **Export** menu with the figure actions; the matplotlib script export
  moved there.
- *Export > Tables*: every result table (variables, arrays, initial values,
  parametric tables, goal seek and optimisation, cycle KPIs and states,
  component streams and results) as an Excel workbook grouped in five
  sheets, or as CSV (one file, or one file per table), in display units and
  decimals; CSV follows the decimal and list separators of the equations.
- *Export > Report (PDF)…*: the whole project in one vector PDF, in the
  order the model is built and solved (equations, initial values, results,
  parametric tables, goal seek and optimisation, plots, cycle flowsheet,
  KPIs and states, then each component with its streams, results and
  charts). Paper size and orientation and the sections are selectable and
  kept with the project; tables are set densely (several columns for long
  tables, column groups for wide ones).

### Fixed
- The axis labels of plots on screen touched the side panel divider and
  the edges of the plot background; the plot now has padding inside it.
- XY plots whose x values go back and forth (two-input parametric tables)
  no longer show a filled band.
- PDF and SVG figures looked different from the preview in some viewers
  (narrower, other fonts, shifted text): text is now drawn with the glyph
  shapes of the bundled fonts (searchable in PDF), and PDF streams are
  compressed. Bold serif text uses Liberation Serif Bold.
- The *Markers*, *cycle lines* and *cycle markers* style options had no
  effect on property diagrams; each style option now changes only its own
  aspect of the series, keeping colours set by hand.

## [1.5.1] - 2026-11-26

### Added
- Result tables show values with the same number of decimal places (3 by
  default, *View > Numbers*) and align each column on the decimal point:
  Variables sidebar, Solution variables and arrays, parametric tables, the
  cycle's States table and PDF report, component streams and results.
  Values that would keep fewer than two significant digits, and values from
  1e7 on, are in scientific notation (`1.234e-8`). Copying the States table
  now keeps full precision.

## [1.5.0] - 2026-11-26

### Added
- Units written without a separator are read as a product: `kJ/kgK` and
  `W/m2K` are kJ/(kg K) and W/(m² K), as `kJ/kg/K` already was. Only
  common symbols of different dimensions are split (`kg`, `K`, `m`, `N`,
  `kJ`, ...), so `ct`, `pax` or `tCO2` stay custom units and `kgg` still
  gets *did you mean 'kg'*.
- Units accept `**` for powers, as in Python (`m**3/kg`, `W/m**2-K`), as
  well as `^`.
- Units are shown with exponents (`kJ/kg-K` → kJ kg⁻¹ K⁻¹, thin spaces
  between factors) in unit columns, headers, the cycle diagram, the PDF
  report and plots. *View > Units > As written* restores `kJ/kg`.
- Variable names are typeset outside the editor, following EES's formatted
  equations: Greek letters (`eta_th` → η with subscript th), subscripts
  (`_`, several at one level or nested with `__`), superscripts (`|`,
  `h|o_f` → h° with subscript f), accents (`m_dot` → ṁ, `_bar`, `_hat`,
  `_tilde`, `_vec`, `_ddot`), `_star`, `_prime`, `_infinity` and array
  indices (`T[1]` → T₁). They show in the Variables panel, Solution,
  Initial values, Dependencies, parametric tables, the cycle diagram, its
  PDF report and plot axes, legends and read-outs. *View > Variable names*
  switches back to the names as written, or adds a column with them to the
  Variables panel and the Solution variables.
- Custom units: any unit name that is not built in (`[EUR]`, `[EUR/yr]`,
  `[kg-CO2/MWh]`, `[pax]`) is a custom unit, a dimension of its own that
  combines with the physical units, is converted and is unit-checked.
  SI prefixes are inferred from the other names in the script: with `EUR`
  or `kEUR` used, `MEUR` is 10⁶ EUR. The first use of each gets an info note
  with a button that adds a `$CustomUnits` line; `$CustomUnits a b` also
  lets a script use names of built-in units (`a` is otherwise the ampere).
  A name one letter away from a built-in unit gets a *did you mean* warning
  (`kgg` → `kg`). The unit columns and *Units per quantity* offer the
  custom units of the script and their k, M and G multiples.
- Built-in units take SI prefixes not in the table: `Mt`, `kt`, `hPa`,
  `kbar`, `nm`, `mA`.
- *File > Open recent*, under *Open…*: the last 10 files opened or saved
  (`.df`, `.dfs`, `.ees`), newest first, with their full path on hover.
  Files no longer on disk are dimmed, and *Clear recent files* empties the
  list. The list is kept between sessions.

### Fixed
- Cycle diagram: a stream's automatic fluid now comes first from the
  script's property calls for that state (also inside `Duplicate`), and the
  colour preset is only a fallback. With the Recuperated Brayton template,
  the red exhaust-gas streams 4 to 6 showed fluid *none*, so the recuperator
  report used linear h on the hot side with a false internal-pinch warning
  and the turbine had no isentropic efficiency; they are now air.
- Component process diagrams (T-s, P-h, ...) leave out the saturation dome
  when it is far from the process, so the axes fit the process: a gas
  compressor's T-s line was a sliver at the edge of the air dome's scale.
- Hiding a left sidebar now slides it smoothly into its thin strip, as on
  the right; before, the sidebar vanished halfway and the strip popped in
  at the end.

## [1.4.1] - 2026-11-16

### Fixed
- Windows: DeltaF Studio did not start on computers without OpenGL 2.0,
  such as virtual machines and remote sessions without a GPU ("egui_glow
  requires opengl 2.0+"). It now falls back to Direct3D 12, with Windows'
  software renderer when there is no GPU, and on other systems to Vulkan or
  Metal.
- `dfs` without arguments, `dfs --help` and `dfs --version` print the usage
  or the version and exit with 0 (without arguments it used to exit with 2).
  The release workflow now starts both executables without arguments, as
  winget's validation does.
- Occasional crash (double free or segmentation fault) when several
  threads computed properties at the same time, for example in parallel
  parametric tables: CoolProp creates its configuration on first use without
  a lock, so two threads could both create it. It is now created once, when
  CoolProp is loaded.

## [1.4.0] - 2026-11-10

### Added
- Cycle diagram (Diagram and Components sub-tabs) and Plots: the sidebars
  can be hidden for a larger view, with `Ctrl+B` (left), `Ctrl+Shift+B`
  (right) or the small arrow in the first row of each sidebar; the choice is
  remembered.

### Changed
- Cycle diagram, Components tab: the selected sub-tab (for example the T-Q
  diagram) stays selected when another component is picked in the list.
  Each component kind always shows all its sub-tabs; one that cannot be
  computed yet says what it needs (solve the model, connect the streams,
  set the stream fluid).

### Fixed
- Cycle diagram, Components tab: the scroll bar of the component list sits
  at the edge of the sidebar instead of next to the names.

## [1.3.0] - 2026-11-10

### Added
- Mixture editor: properties at a reference state chosen by the user
  (15 °C and 101.325 kPa by default, ISO 13443): molar mass in kg/kmol,
  density in kg/m³, cp in kJ/kg-K, and LHV and HHV in kJ/kg (also kJ/kmol
  and MJ/Nm³) at the reference temperature, by Kirchhoff's law as in
  ISO 6976.
- Mixture editor: a flow of the mixture or of its flue gas in kg/s, kg/h,
  t/h, kmol/s, kmol/h, Nm³/s, Nm³/h, Nm³/day or Sm³/h, shown in the other
  units with the thermal input. 1 Nm³ is 44.61503 mol (ideal gas at 0 °C
  and 101.325 kPa, DIN 1343).
- Combustion products itemised: fuel, air and each product in mol %,
  dry mol %, mass %, kmol, kg and Nm³ per second, hour or day, with the O2
  content wet and dry and the water dew point of the flue gas.

### Fixed
- The button that clears the Library search showed a box instead of ×.

## [1.2.0] - 2026-11-10

### Added
- Humid air under other names: `HumidAir`, `Humid_Air`, `MoistAir`,
  `Moist_Air`, `AirWater` and `Air_H2O` are the same as `AirH2O` in the
  humid-air functions (`humrat(HumidAir, T=T, P=P, R=0.5)`), in any case.
- Thermophysical functions, as in EES: `kinematicviscosity`,
  `thermaldiffusivity`, `isentropicexponent` (the real-fluid exponent
  −(v/P)(∂P/∂v)ₛ, cp/cv for an ideal gas), `isothermalcompress` (in 1/model
  pressure unit), `volexpcoef` (1/K), and the fluid constants `v_crit`,
  `t_triple`, `p_triple`, `acentricfactor` and `normalboilingpt`. The ideal
  gas gives the isentropic exponent, compressibility and expansion
  coefficient too, and the liquids of DeltaF Studio the kinematic viscosity,
  diffusivity and expansion coefficient.
- Special functions: `erf`, `erfc`, `gamma_`, `factorial`, Bessel functions
  of order 0 and 1 (`bessel_j0` ... `bessel_k1`), and `average(a, b, ...)`.
- `Call Error('message XXXF2', x)` in functions and procedures stops the
  calculation with the message, the value written in place of `XXX`.
- Export simplified script: `PropsSI`, `Props1SI` and `HAPropsSI` are
  written as the named property and `AirH2O` functions, with their SI
  arguments converted to model units (`T + 273.15`, `P*1e5` and a trailing
  `/1000` simplify away). `For` and `While` loops become a guarded
  `Repeat ... Until`, `ElseIf` a nested `If`, `not` a flipped comparison,
  and the operands of `and` / `or` get parentheses, since EES evaluates
  them left to right. `atan2` becomes a helper function written at the top,
  and functions and procedures are moved before the first equation.
- Lookup tables from CSV or text files attached to the project (or next to
  the script): `lookup`, `interpolate` (cubic), `interpolate1` (linear),
  `interpolate2` (quadratic), `interpolate3` and `interpolate2dm`, as in
  EES. A header `T [K]` gives a column a unit, converted to the model units;
  `;` or tab separators accept a decimal comma.
- `integral(f, x, a, b)`: 20-point Gauss–Legendre quadrature of an
  expression, also of property calls (`integral(cp(Air, T=T)/T, T, 300, 600)`).
- String variables (`F$ = 'R134a'`, `G$ = F$`) for fluid, table and column
  names; `$Constant Name# = value [unit]` and `$Constant Name#$ = 'text'`;
  `$Include file` (one level) for shared functions and equations.
- Arrays inside functions and procedures (`T[i] := ...`), and procedure
  outputs into array elements.
- `Module` / `Subprogram`: a block of equations instantiated at each
  `Call` with its own local variables (`pump1.h1`, `pump2.h1`).
- `enthalpy_formation`, `lhv` and `hhv` of fuels and of mixtures
  (`lhv('Methane[0.9]&Ethane[0.1]')`), from NIST-JANAF formation enthalpies.
- `Call Warning('text XXXF2', x)` in functions and procedures: the solve
  goes on and the message is listed after it.
- Molar unit system (`$UnitSystem SI MOLAR C kPa kJ`): h, u, s, cp, cv, v
  and density per kmol, as in EES.
- Ideal-gas mixtures: `enthalpy('Nitrogen[0.75]&CO2[0.1]&Water[0.15]::Ideal', T=T, P=P)`,
  the Gibbs–Dalton mixture of the components' ideal-gas properties with
  thermochemical reference states, so that the enthalpies of reactants and
  products balance (adiabatic flame temperature of methane in air: 2327 K).
  It needs no binary interaction parameters (flue gas with SO2).
- Property call builder: a mixture editor with fractions in mol % (default),
  mass % or vol % (= mol % for gases), presets (natural gas with and
  without sulfur as H2S, lean natural gas, dry air, biogas, syngas, LPG,
  R407C, R410A, R404A), the products of complete combustion of the mixture
  with an excess-air ratio λ, and its heating values.

### Fixed
- `=` compares in the condition of `If`, `ElseIf`, `While` and `Until`
  (`If x = 1 Then`), as in EES; it was a syntax error.
- `PropsSI` results no longer take the model unit of their property: they
  are SI (J/kg, Pa, K), and were shown as kJ/kg, bar or °C.
- Export simplified script: an argument written in parentheses, such as
  `T=(T1 + T2)/2`, lost its opening parenthesis.
- Mixtures at high temperature: CoolProp's flash from P with h, s, u or
  density fails above about the highest temperature of a component's
  equation (natural gas from 300–500 °C, syngas from 700 °C), so expansions
  of hot gases had no solution. The state is now found by a search in T on
  P–T states, to machine precision.
- A `$Constant` cannot redefine a built-in constant (`c#`, `g#`, ...).

## [1.1.0] - 2026-11-09

### Added
- Fluid aliases: every fluid can be written under its usual names, in any
  case. `CO2`, `CarbonDioxide` and `R744` are the same fluid; so are
  `Water`, `H2O` and `Steam`, `Propane`, `C3H8` and `R290`, `N2` and
  `Nitrogen`, and so on (chemical formulas, ASHRAE refrigerant numbers and
  EES names for about 40 common fluids, plus all of CoolProp's own
  aliases). Mixture components and backend-prefixed names are mapped too
  (`'CarbonDioxide[0.9]&Ar[0.1]'`, `'IF97::Steam'`). The fluid table of the
  Library shows the other names of each fluid and finds a fluid by any of
  them, and completion offers them.
- Property model in the fluid name: `CO2::Ideal` (ideal gas) and
  `CO2::Real` (real fluid), with any alias. Without a suffix one state
  input still gives the ideal gas and two the real fluid. The ideal gas now
  takes two inputs too: `entropy(CO2::Ideal, T=T, P=P)` gives
  s°(T) − R ln(P/1 atm), and `density`, `volume`, `pressure`,
  `temperature` (from P and s, P and v, h, ...), `soundspeed` and
  `compressibilityfactor` follow P v = R T. The Library builder's ideal-gas
  option writes `Fluid::Ideal`.
- *File > Export simplified script…*: the equations rewritten in the
  classic EES-style syntax, to copy to the clipboard or save as text. One
  equation per line, numbers converted to model units with the original in
  a comment, a `$UnitSystem` line, the unit of each computed variable as a
  comment, fluid names by property model (formula for the ideal gas, full
  name for the real fluid), and `ifelse`, `pow`, `**` and `d=`
  translated. Whatever has no equivalent is marked *NOT TRANSLATED* on its
  line and listed in a header. Also `dfs export model.dfs`.
- Property diagrams: *Compute processes* joins consecutive states by the
  process they describe instead of a straight line. Each segment is
  classified from its two states by the ratio of the actual to the
  isentropic enthalpy change: compression and expansion follow the path of
  constant polytropic efficiency that ends at the outlet (labelled with the
  isentropic efficiency), throttling keeps h constant, and heat transfer
  follows the isobar (or P linear in h between the inlet and outlet
  isobars when there is a pressure loss).

## [1.0.3] - 2026-11-06

### Fixed
- Windows: `dfstudio.exe` and `dfs.exe` failed to start on a Windows
  installation without the Microsoft Visual C++ Redistributable
  (`STATUS_DLL_NOT_FOUND`, VCRUNTIME140.dll). The C runtime is now linked
  statically, and the release workflow checks that no executable depends
  on the Visual C++ runtime.

## [1.0.2] - 2026-11-05

### Added
- Windows: an MSIX package for the Microsoft Store, with the `dfstudio`
  command and the `.df`, `.dfs` and `.ees` file associations (the `dfs`
  command-line solver comes with the installer and winget). The
  Store signs it, so it installs without the SmartScreen warning.
- Windows: winget manifest (`dafer238.DeltaFStudio`); each release is
  submitted to winget automatically.
- Windows code signing through the SignPath Foundation open-source program
  (pending approval): the release workflow can have SignPath sign
  `dfstudio.exe`, `dfs.exe` and the installer. The policy is in
  `CODE_SIGNING.md` and at https://deltafstudio.com/code-signing.
- `dfs.exe` carries the icon and version information (product name and
  version) on Windows, like `dfstudio.exe`; the installer too.
- Monochrome icons before the main tab names (Equations, Solution,
  Analysis, Plots, Define cycle), so the tabs tell apart at a glance.
- A plot of a parametric table without results (not run since it was
  created or changed) says so and points to Run table, instead of an
  empty plot.

### Changed
- Define cycle: the component groups of the palette start collapsed, and
  the component, stream, stream label and text locks start off, in new
  diagrams. Diagrams saved with locks on keep them.

### Fixed
- Plots: the y-axis label no longer touches the divider of the left panel.
- Parametric table: adding an output column to a table with results (after
  a run, or opened from a `.df` project) closed the program. The results
  are now cleared when a column is added, as they already were when one
  was removed.

## [1.0.1] - 2026-11-04

### Changed
- Renamed the product from DF Studio to DeltaF Studio, to avoid confusion
  with an unrelated product of the same name. The name changes in the window
  title, menus, dialogs, installer, Start menu and desktop shortcuts, macOS app
  bundle, Linux desktop entry, release file names (`DeltaF_Studio-<version>-*`)
  and documentation. Everything else keeps `dfstudio`: the executables
  (`dfstudio`, `dfs`), the crates, the Python package `dfpy`, the `.df` and
  `.dfs` file formats and the repository. Projects saved by DF Studio open
  unchanged.
- The website moved to https://deltafstudio.com. The support links in
  *Help > Support DeltaF Studio* point there; the old dfstudio.neodafer.com
  addresses, including the payment links in 1.0.0, redirect to it.
- Windows: upgrading from 1.0.0 or earlier keeps the existing install folder
  and file associations and replaces the old "DF Studio" shortcuts with
  "DeltaF Studio" ones.

## [1.0.0] - 2026-11-04

First stable release.

### Support
- *Help > Support DF Studio*: how the project is funded and the payment
  options (GitHub Sponsors; one-time, monthly or yearly payments through
  Stripe; managing a subscription). The same information is in the README,
  on the website and behind the repository's *Sponsor* button.
- DF Studio stays free software under the AGPL-3.0, unchanged. Personal,
  academic and educational use is free of charge. Commercial users are asked,
  not required, to consider paying; the licence places no limit on
  commercial use.

## [0.3.0] - 2026-11-04

### Editor
- Completion follows the context: fluids after `enthalpy(` (the model's
  first, then common ones), the missing state inputs after a comma, and
  variables of the right quantity after `P=`, `T=` ... (pressures first
  after `P=`); units of the left-hand variable's quantity after `12 [`.
  Matches inside names (`cond` finds `P_cond`) and fuzzy matches are
  offered after the prefix matches.
- The completion list is taller and its height is set in *Edit >
  Suggestions shown* (rows). Scrolling it with the mouse wheel or the
  arrow keys no longer jumps back to the first suggestion; Page Up/Down
  move a page.
- Only Tab accepts a suggestion; Enter inserts a new line.
- *Insert* menu and Library window: a property call builder (fluid
  model: HEOS, IF97, incompressible, mixture, humid air; property; valid
  state inputs with the model's variables of the right quantity; preview
  of the code and *Evaluate*), and searchable lists of property and math
  functions, fluids (with molar mass and critical point), state inputs,
  constants, keywords and directives (as templates) and units, all
  insertable at the cursor. Also under *Help > Library*.

### Tabs and studies
- Fewer top-level tabs, with sub-tabs: **Solution** (Variables, Arrays),
  **Analysis** (Parametric table, Optimization: goal seek and
  optimisation) and **Define cycle** (Diagram, Components).
- Several parametric tables per project, each with its own inputs,
  outputs and rows (*+ New table*, name, duplicate, delete); XY and 3D
  plots choose their table. Projects store every table and keep the first
  one where older versions read it, so their files still open.
- The results of goal seek and optimisation are shown below their own
  *Run* / *Optimise* button instead of at the top of the tab.
- The optimisation convergence plot shows the objective in display units
  and has the hover tooltip of the other plots.

### Plots
- Separate colours for the line and the markers of a series (e.g. a black
  dashed line with red square markers); also in the Python export
  (`mfc`, `mec`). Older plots keep one colour for both.
- With several series on the same y axis, the automatic axis label lists
  their names separated by spaces instead of disappearing (one unit when
  they share it).

### Units
- *Units > Units per quantity*: choose the display unit of each physical
  quantity (temperature, pressure, specific and molar enthalpy, mass and
  molar flow, ...) on top of a preset, e.g. Engineering with mass flows in
  t/h. A preset resets these choices; a unit set for a single variable in
  the Variables panel still wins over its quantity. Saved in `.df` files
  (`unit_prefs`); older files open unchanged.
- New quantities: molar enthalpy/energy (kJ/kmol, J/mol, ...), molar
  entropy/heat capacity, molar flow rate, amount of substance. A per-mass
  value is not shown per mole (that needs the fluid's molar mass): define
  `h_m = h*molarmass(Fluid)` and choose its unit (User guide §5.1).
- `molarmass(Fluid)`, `Tcrit(Fluid)` and `Pcrit(Fluid)` carry their
  dimension, so the variables computed from them get a unit.

### Fixed
- Molar quantities in the metric unit systems count the amount of
  substance in kmol, consistent with the molar mass in kg/kmol: `R#` is
  8.314 kJ/kmol-K in Engineering (was 0.008314, so `R#/molarmass(...)`
  was 1000 times too small) and `h*molarmass(...)` is in kJ/kmol.

## [0.2.1] - 2026-11-03

### Cycle diagram
- Pump drawn with the triangle along the flow, inlet and outlet opposite
  each other; mixer inlets opposite each other with the outlet at 90°;
  splitter outlets opposite each other at 90° to the inlet. Diagrams saved
  by 0.2 or earlier keep their streams where they were.
- Mixers and splitters have a connection point on each side.
- Connection points on the canvas: with streams unlocked, the free points
  of the selected component show as circles; drag a stream end onto one
  to move the port there.

## [0.2.0] - 2026-11-03

### Cycle diagram
- Component library in collapsible groups with monochrome icons that follow
  the theme: turbines, compressors and fans, pumps, heat exchangers, HRSG
  (economizer, evaporator, superheater, duct burner, SCR, duct, stack,
  fan), condensers and cooling (water-cooled condenser, air-cooled
  condenser, cooler, cooling tower), valves and piping, sources and sinks,
  electrical, annotations. The Components tab uses the same groups.
- Turbine and compressor connection points at five stages on each tilted
  casing line (diagrams saved by 0.1 keep their points).
- Right sidebar with *KPI* and *States* tabs, and below them all the
  diagram settings (lock, stream labels, title, PDF export, fit view). The
  left sidebar keeps the palette, the templates and the selected
  component's or stream's settings.
- The state table adds mass flow, entropy, vapour quality,
  superheating/subcooling degree, density, cp and the fluid, and has a
  *Copy table (TSV)* button.
- The PDF report keeps the label style, state numbering, label size and
  positions, stream colours and the cross unit legend of the canvas, and
  uses the same state table.

### Solver
- Automatic starting values: 25 °C for temperatures, 1 bar for pressures and
  0.5 for qualities instead of 1 in model units (1 K and 1 Pa in SI).
- Automatic bounds for variables used directly as property inputs
  (temperature above 0 K, pressure above 0, quality 0 to 1), which never
  exclude a valid solution.
- Warm start keeps the last converged value of each variable when a later
  solve fails, and starts from the solution saved in a `.df` project when it
  is opened.
- *Equations > Initial values*: guesses and bounds per variable with a unit
  picker, the value each variable started from and its source; saved in the
  project.

### Plots
- Logarithmic axes are drawn as on log paper: decade lines and fainter
  lines at 2..9 times each decade (and 1.1, 1.2, ... when zoomed in), with
  labels at the decades.
- *Export Python* uses the SciencePlots style when installed, LaTeX text when
  LaTeX is available (labels escaped), a journal-column figure size, and
  minor grid lines on log axes.

### Interface
- Monochrome icons, following the light or dark theme, on the entries of
  the File, Edit, Solve, Units, View and Help menus, with the keyboard
  shortcuts right-aligned.
- The toolbar's Solve button is hidden while *Solve > Live solve while
  typing* is on (F2 still solves).

### Examples
- New recuperated Brayton example (air, recuperator by effectiveness, LMTD
  function).
- Every example sets the mass flow of each state (`m[i]` with `Duplicate`),
  so the cycle diagram shows the flow of every stream, and is commented to
  introduce the language and the cycle.
- The example projects include a solved parametric table, a goal seek or an
  optimisation and plots (property diagram, XY or 3D).

### Verification
- Tests of the property pipeline against IAPWS-95 (Tables 7 and 8),
  IAPWS-IF97 (Tables 5 and 15), NIST-JANAF and exact thermodynamic
  identities in five unit systems; solver tests against closed-form
  solutions and a direct CoolProp calculation. See `docs/VERIFICATION.md`.
- `examples/ees_crosscheck.dfs`: a 199-equation model that runs unchanged in
  EES, for comparing the two programs.

### Fixed
- The solver could report convergence at a spurious root created by
  clearing a denominator (for example an LMTD at dT1 = dT2, where the
  equation is 0/0), with an infinite residual. Such points are refused, the
  block is retried on the equations as written, and a solution whose
  residual cannot be evaluated is never reported as converged.
- `Steam_IAPWS` (EES) now maps to IAPWS-95 like `Water`, as in EES; it was
  read as IAPWS-IF97. `R718` is accepted as water.
- `converttemp(...)` results were labelled and display-converted as model
  temperatures; they are plain numbers now.
- A rare crash ("double free or corruption") when several threads created
  CoolProp states at the same time, e.g. a parametric table or optimisation
  starting its workers: creating a state now has exclusive access to
  CoolProp. The states of a worker thread are released when it ends, so
  repeated studies no longer accumulate memory.

## [0.1.1] - 2026-11-03

### Distribution
- Windows installer: options, checked by default, to add a Start menu
  entry, add DF Studio to the PATH (the user PATH for a per-user install,
  the system PATH for an all-users install; removed on uninstall), and open
  `.df`/`.dfs` and `.ees` files with DF Studio on double-click. DF Studio is
  also listed under *Open with* for these file types.

## [0.1.0] - 2026-11-03

First public release.

### Equation solver
- Equations in any order, arrays, `Duplicate`, `Sum`, `Function` and
  `Procedure` blocks with `If`, `Repeat`, `While` and `For`.
- Live structural analysis while typing: determined, pending and
  over-specified variables, degrees of freedom.
- Block decomposition of the system; explicit evaluation where possible,
  Newton's method with exact derivatives, line search and a
  Levenberg–Marquardt fall-back elsewhere.
- Unit systems, unit literals, per-variable display units and dimensional
  checking.

### Properties
- CoolProp real fluids, mixtures and incompressibles; ideal gases with
  thermochemical reference states; humid air; liquid metals, molten salts
  and thermal oils.
- Temperature–enthalpy and temperature–internal-energy states.

### Studies and plots
- Parametric tables solved in parallel, goal seek, multi-variable matching,
  optimisation (Brent, Nelder–Mead, differential evolution), `$Control`
  loops.
- XY, 3D and property diagrams (T–s, P–h, h–s, P–v, T–h); export to a
  matplotlib script.

### Cycle diagram
- Flowsheet bound to the state arrays, KPIs, component reports (balances,
  pinch, UA, exergy), PDF report.
- Templates: simple Rankine, simple Brayton, vapour-compression
  refrigeration.
- Undo and redo of diagram edits.

### Editor and files
- Completion, signature help, find and replace, formatting, auto save.
- `.df` project files (single checksummed file with studies, plots,
  diagram, results and attachments); `dfs` command line; `dfpy` Python
  reader.
- Opens EES files (text and binary) to help move existing models.

### Distribution
- Windows installer (all users or current user, no administrator rights
  needed for the latter) and portable zip; universal macOS DMG; Linux
  AppImage. Example projects included.

[Unreleased]: https://github.com/dafer238/dfstudio/compare/v1.10.1...HEAD
[1.10.1]: https://github.com/dafer238/dfstudio/compare/v1.10.0...v1.10.1
[1.10.0]: https://github.com/dafer238/dfstudio/compare/v1.9.1...v1.10.0
[1.9.1]: https://github.com/dafer238/dfstudio/compare/v1.9.0...v1.9.1
[1.9.0]: https://github.com/dafer238/dfstudio/compare/v1.8.2...v1.9.0
[1.8.2]: https://github.com/dafer238/dfstudio/compare/v1.8.1...v1.8.2
[1.8.1]: https://github.com/dafer238/dfstudio/compare/v1.8.0...v1.8.1
[1.8.0]: https://github.com/dafer238/dfstudio/compare/v1.7.3...v1.8.0
[1.7.3]: https://github.com/dafer238/dfstudio/compare/v1.7.2...v1.7.3
[1.7.2]: https://github.com/dafer238/dfstudio/compare/v1.7.1...v1.7.2
[1.7.1]: https://github.com/dafer238/dfstudio/compare/v1.7.0...v1.7.1
[1.7.0]: https://github.com/dafer238/dfstudio/compare/v1.6.1...v1.7.0
[1.6.1]: https://github.com/dafer238/dfstudio/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/dafer238/dfstudio/compare/v1.5.1...v1.6.0
[1.5.1]: https://github.com/dafer238/dfstudio/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/dafer238/dfstudio/compare/v1.4.1...v1.5.0
[1.4.1]: https://github.com/dafer238/dfstudio/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/dafer238/dfstudio/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/dafer238/dfstudio/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/dafer238/dfstudio/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/dafer238/dfstudio/compare/v1.0.3...v1.1.0
[1.0.3]: https://github.com/dafer238/dfstudio/compare/v1.0.2...v1.0.3
[1.0.2]: https://github.com/dafer238/dfstudio/compare/v1.0.1...v1.0.2
[1.0.1]: https://github.com/dafer238/dfstudio/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/dafer238/dfstudio/compare/v0.3.0...v1.0.0
[0.3.0]: https://github.com/dafer238/dfstudio/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/dafer238/dfstudio/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/dafer238/dfstudio/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/dafer238/dfstudio/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/dafer238/dfstudio/releases/tag/v0.1.0
