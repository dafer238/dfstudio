# Units in DeltaF Studio

DeltaF Studio converts units for you. It reads `10 [bar]` as a pressure,
guesses which quantity each variable is, shows values in the unit you
choose, and flags terms that do not add up. This saves a lot of work. It
also means a mistake can stay hidden behind a plausible-looking number.
This guide explains what the program does with units, what it does not
do, and which cases need you to say what you mean.

Contents

1. [The rule behind everything: model units](#1-the-rule-behind-everything-model-units)
2. [The model unit system](#2-the-model-unit-system)
3. [Numbers with a unit: `[unit]` literals](#3-numbers-with-a-unit-unit-literals)
4. [Temperatures: absolute values, differences and `abstemp`](#4-temperatures-absolute-values-differences-and-abstemp)
5. [Property functions and built-in constants](#5-property-functions-and-built-in-constants)
6. [Inferred units (dimensions)](#6-inferred-units-dimensions)
7. [Display units](#7-display-units)
8. [When the model units do not multiply out: unit factors](#8-when-the-model-units-do-not-multiply-out-unit-factors)
9. [Correlations in fixed units: `in_unit` and `from_unit`](#9-correlations-in-fixed-units-in_unit-and-from_unit)
10. [`convert` and `converttemp` (EES style)](#10-convert-and-converttemp-ees-style)
11. [Custom units](#11-custom-units)
12. [Checklist of traps](#12-checklist-of-traps)

## 1. The rule behind everything: model units

**Every number in every equation is in the model unit of its quantity.**
The model unit system (section 2) fixes one unit per quantity: K for
temperature, Pa for pressure, J/kg for specific enthalpy in SI (the
default), or °C, bar and kJ/kg in Engineering, and so on.
Equations are evaluated on those numbers as they stand.

Everything else follows from this rule:

* A number written with a unit, `10 [bar]`, is converted to the model unit
  when the script is compiled (section 3).
* A number written without a unit, `P = 10`, is taken as already in the
  model unit: 10 bar in Engineering, 10 Pa in SI.
* Property functions take their inputs in model units and return model
  units (section 5).
* Display units only change how a value is shown, never the value the
  equations use (section 7).
* **Equations do not convert anything.** In `w = v*dP`, the program
  multiplies the two numbers it holds. The result is right only if the
  product of the two model units is the model unit of the result. That
  holds in a coherent system such as SI, and not always in a mixed one such
  as Engineering (bar, kJ). See section 8.

## 2. The model unit system

Choose it in the *Units* menu, or write it in the script, where it takes
precedence and travels with the file:

```
$UnitSystem SI C bar kJ mass
```

| Preset | Temperature | Pressure | Energy | Mass / length / time |
|---|---|---|---|---|
| Engineering | °C | bar | kJ (kJ/kg, kW, kJ/kg-K) | kg, m, s |
| SI | K | Pa | J (J/kg, W, J/kg-K) | kg, m, s |
| SI kPa | K | kPa | kJ | kg, m, s |
| Imperial | °F | psia | Btu (Btu/lbm, Btu/s) | lbm, ft, s |

**The default is SI model units with Engineering display units.** A new
model, and a script without `$UnitSystem` run from the command line, is
evaluated in SI (K, Pa, J, kg, m, s), while values the script gives no unit
are shown in the display unit system, Engineering by default: °C, bar,
kJ/kg and kW (section 7). SI is coherent
and absolute: every product of model units is the model unit of the
result, with a factor of 1, and temperatures are absolute. A formula that
is dimensionally right on paper is therefore also numerically right: no
unit factor (section 8) and no `abstemp` (section 4) is ever needed. What
remains to the user is to give every number its unit (`T_amb = 25 [C]`,
not `T_amb = 25`, which is 25 K), to write differences in a delta unit
(`dT_pinch = 5 [dK]`), and to convert empirical fits with fixed units
(section 9). A project saved with another model unit system, or a script
with a `$UnitSystem` line, keeps its own. Before version 1.7.1 the default
was Engineering.

`$UnitSystem` takes a preset and then words that change single units:
temperature `K C F R`; pressure `Pa kPa bar MPa atm psia`; energy
`J kJ Btu`; angles `DEG RAD`; and `MASS` or `MOLAR` for specific properties
per kg or per kmol.

Two things to know:

* **In a kJ system, every energy-like quantity is scaled by 1000.** This
  covers every unit containing m²/s²: kJ/kg, kW, kJ/kg-K, kJ/kmol. Other
  quantities stay SI: velocity in m/s, a heat-transfer coefficient in
  W/m²-K, a thermal conductivity in W/m-K. This is why some products need a
  factor in a kJ system (section 8).
* **Changing the model unit system changes the meaning of every number
  written without a unit.** `P = 10` is 10 bar in Engineering and 10 Pa in
  SI. Numbers written with a unit, `P = 10 [bar]`, keep their meaning.
  Write the unit on inputs, and a model can then be switched between unit
  systems safely.

## 3. Numbers with a unit: `[unit]` literals

A number followed by a unit in brackets is converted to the model unit
when the script is compiled:

| Written | Engineering (°C, bar, kJ) | SI (K, Pa, J) |
|---|---|---|
| `P = 10 [bar]` | 10 | 1 000 000 |
| `P = 150 [psia]` | 10.342 | 1 034 214 |
| `T = 300 [K]` | 26.85 | 300 |
| `W = 5 [MW]` | 5000 (kW) | 5 000 000 (W) |
| `m = 36 [t/h]` | 10 (kg/s) | 10 |
| `dT = 5 [dK]` | 5 (a difference) | 5 |
| `dT = 5 [K]` | **−268.15** (an absolute temperature) | 5 |

Units combine with `*`, `/`, `-`, `^` and a numeric power: `kJ/kg-K`,
`W/m^2-K`, `m^3/kg`, `kg/m3`. SI prefixes apply: `kPa`, `MW`, `mbar`,
`kt`.

**A unit after an equation** (after a space at the end) does not convert
anything. It tells the program which unit the variable *computed* by that
equation is in, so the variable is shown in that unit and checked against
it:

```
a = b - c/d + e [bar]      // d is the unknown: d is given the unit bar
```

**Trailing comments** in braces, `h[1] = ... {kJ/kg}`, set the display
unit of the variable on the left (section 7). They never convert.

## 4. Temperatures: absolute values, differences and `abstemp`

Temperature is the one quantity whose scales differ by an offset
(0 °C = 273.15 K). Every other unit differs from another of its quantity by
a factor only. Three cases follow.

### 4.1 Absolute temperatures in the model unit

In a °C model, every temperature in an equation is in °C, including
inside `T^4` and `T1/T2`. Most equations need nothing else: `Q = m*cp*(T2 -
T1)`, an LMTD and property calls are all right in °C, because they use
differences or convert internally.

Some laws need the **absolute** temperature:

* radiation, `σ·T⁴`;
* ideal gases, `p·v = R·T`;
* the Carnot efficiency, `1 − T_c/T_h`;
* the exergy terms `T₀·s`;
* Arrhenius and Clausius–Clapeyron forms, `exp(−E/(R·T))`.

Write `abstemp(T)` there. It gives T in the absolute scale of the model's
degree: T + 273.15 in a °C model, T + 459.67 in a °F model (rankine), and T
itself in a K or R model.

```
$UnitSystem Engineering
A = 251 [m^2]
T_s = 823 [K]                  // 549.85 °C
T_0 = 298 [K]
eps = 0.87
Q_rad = eps*sigma#*A*(abstemp(T_s)^4 - abstemp(T_0)^4)   // 5583.1 kW
eta_carnot = 1 - abstemp(T_0)/abstemp(T_s)               // 0.638
```

Written as `T_s^4` in a °C model, the radiation loss would come out as
1131.8 kW instead of 5583.1. The program warns about `T^3` and `T^4` of a
temperature in a °C or °F model and suggests `abstemp`.

The alternative is a model in K (`$UnitSystem SI`, or
`$UnitSystem Engineering K`). Then every temperature is already absolute
and you can still *show* °C (section 7).

### 4.2 Temperature differences

A difference converts by the degree size only: 10 K of difference is 10 °C
of difference and 18 °F of difference. Write differences without a unit, or
with a difference unit: `[dK]`, `[dC]`, `[dF]`, `[dR]` (also `[deltaC]` and
the like). **Never write `[K]` or `[C]` on a difference.** `dT_pinch = 5 [K]`
in a °C model is the absolute temperature 5 K, which is −268.15 °C. Use
`{dK}` as the display unit of a pinch or an approach.

### 4.3 A temperature in a fixed scale

A correlation fitted in a fixed scale (an Antoine equation in °C, a cp
polynomial in K) needs the temperature in that scale whatever the model
uses: `in_unit(T, K)`, `in_unit(T, C)` (section 9).

## 5. Property functions and built-in constants

**Property functions work in model units on both sides.** `enthalpy(Water,
T=T1, P=P1)` reads T1 in the model temperature unit and P1 in the model
pressure unit, and returns kJ/kg in Engineering and J/kg in SI. No
conversion is ever needed around a property call. In particular you never
convert a temperature to K for CoolProp: the program does it. The same
water at 298 K and 1 bar gives 104.29 kJ/kg in Engineering and
104 291.7 J/kg in SI.

Specific properties are per kg with `MASS` and per kmol with `MOLAR`. Mass
and molar quantities are different quantities, not two units of one, so
`h*molarmass(Water)` is the way from kJ/kg to kJ/kmol.

**Built-in constants:**

| Constant | Value | In the model |
|---|---|---|
| `R#` | 8.314462618 J/mol-K | model units (8.314 kJ/kmol-K in Engineering) |
| `sigma#` | 5.670374419e-8 W/m²-K⁴ | model units: power, area and degree of the model (5.670e-11 kW/m²-K⁴ in Engineering, with absolute temperatures: `abstemp`) |
| `g#` | 9.80665 m/s² | the model unit of acceleration (m/s²; in Imperial, see below) |
| `k#`, `h#`, `c#`, `N_A#` | CODATA 2018 | SI, always |
| `pi`, `e#` | | numbers |

`g#·z` is a specific energy in m²/s², which is J/kg. In a kJ system it
needs `convert(J, kJ)`, or `/1000` (section 8). The Imperial system has no
unit of acceleration of its own, so there `g#` stays in m/s². Write
`32.174 [ft/s^2]`, or work with `in_unit` and `from_unit`.

## 6. Inferred units (dimensions)

The program works out the **dimension** of each variable from the
equations: what it is (a pressure, a specific enthalpy, a mass flow), not
which unit. Every value is in the model unit of its dimension, so the
dimension is all it needs. The sources are:

* units written on numbers (`10 [bar]`) and after equations;
* display units given in the script (`{kJ/kg}`, `$Units`);
* property functions, which know the dimensions of their inputs and
  result;
* the equations themselves. Both sides of an equation and all terms of a
  sum share a dimension; products and quotients combine dimensions. With
  `Q = m*(h2 - h1)`, a mass flow m and specific enthalpies make Q a power.

This repeats until nothing changes. A plain number without a unit fits any
dimension (it is a "wildcard"), so `eta = 0.85` stays without a known
dimension. Write `eta = 0.85 [-]` to make it dimensionless.

The inferred dimensions are used for three things:

1. **The unit column:** the dropdown of each variable offers only
   compatible units.
2. **Display presets** and *Units per quantity* apply by dimension.
3. **The unit check:** an equation whose terms have different dimensions
   (`h + T`) is marked in the Problems panel.

What inference does not do:

* **It never changes a value.** If the numbers in an equation are not in
  model units, inference cannot know (section 8).
* **It cannot see through functions whose result is a plain number.**
  `converttemp`, `in_unit` and `abstemp` return plain numbers on purpose
  (sections 9 and 10). An expression built from them has no known
  dimension, unless it goes back through `from_unit`.
* **It may guess a dimension you did not mean** when an equation mixes
  quantities through plain numbers. Check the unit column of key results,
  and write units on inputs.

## 7. Display units

Display units decide how a value is **shown**: in the Variables panel, the
Solution tab, tables, plots and reports. They never change the values the
equations use. A model in K can show every temperature in °C; a model in
kW can show MW.

Ways to set them, from the most specific:

1. **Per variable:** the unit column of the Variables panel or of the
   Initial values table.
2. **Per quantity:** *Units > Units per quantity* (every mass flow in t/h).
3. **Preset:** *Units > Display units preset* (Engineering, SI, Imperial).
4. **From the script:** `$Units T[*] = C, W_net = MW`, a trailing
   `{unit}`, or a `[unit]` after the equation (`T_1 = 300 [K]` is shown in
   K).
5. **The display unit system or the model units**, as chosen in the
   *Units* menu. *Display unit system* (SI, Engineering or Imperial;
   Engineering for a new model, with dC for a difference) and *Show those
   variables in: Display unit system / Model units*. With the defaults, an
   SI model is shown in °C, bar, kJ/kg and kW; switching to *Model units*
   shows K, Pa and J/kg, and an Engineering model shown in *SI* reads in
   K, Pa and J/kg. Unlike a preset (3), this step never overrides a unit
   the script gives.

Temperature differences are offered only difference units (dK, dC, dF,
dR), so a 20 K difference is never shown as 293.15 K. See the
[user guide](USER_GUIDE.md#5-units), section 5.1, for the order in which
these apply and how they are saved in the project.

## 8. When the model units do not multiply out: unit factors

Section 1 said equations do not convert. In a **coherent** system, such as
SI (Pa, J, m, kg, s) or a kPa-kJ system, the product of model units is
always the model unit of the result: kPa × m³/kg = kJ/kg. In a mixed
system it is not:

| Term (Engineering: bar, kJ, m, kg, s) | Units of the numbers | Model unit of the result | The number is |
|---|---|---|---|
| `v*dP` (pump work) | m³/kg × bar = 100 kJ/kg | kJ/kg | 100 × too small |
| `P*V` | bar × m³ = 100 kJ | kJ | 100 × too small |
| `c^2/2` (kinetic energy) | m²/s² = J/kg | kJ/kg | 1000 × too large |
| `g#*z` (potential energy) | m/s² × m = J/kg | kJ/kg | 1000 × too large |
| `U*A*dT` | W/m²-K × m² × K = W | kW | 1000 × too large |
| `k*A*dT/L` | W/m-K × m² × K / m = W | kW | 1000 × too large |
| `P/(R*T)` (density) | bar / (kJ/kg-K × K) | kg/m³ | 100 × too small (and T must be absolute) |

**The program checks this.** It follows the units of the numbers through
every term. When a term's number is not in the model unit of its quantity,
the Problems panel shows a **unit factor** warning with the factor to
multiply by. A term that contains a plain number other than a simple one
(½, 2, π, …) is not checked, because that number may already be the
conversion factor.

Ways to fix a term:

```
$UnitSystem Engineering
v = 0.001 [m^3/kg]
dP = 150 [bar]
c = 200 [m/s]

w_pump = v*dP*convert(bar*m^3/kg, kJ/kg)          // 15 kJ/kg  (convert gives 100)
ke = c^2/2*convert(m^2/s^2, kJ/kg)                 // 20 kJ/kg  (convert gives 0.001)
w_pump2 = from_unit(in_unit(v, m^3/kg)*in_unit(dP, kPa), kJ/kg)   // 15 kJ/kg, in any unit system
```

The last form is right in every unit system, because each number is taken
in a unit you name (section 9). The `convert` forms are right only in the
unit system they were written for.

## 9. Correlations in fixed units: `in_unit` and `from_unit`

Many engineering equations are fits with fixed units: an Antoine equation
in mmHg and °C, a cp polynomial in K, a cost function in k€ and MW, a pump
curve in m³/h and m, a friction factor with the pressure in MPa. They need
each input in exactly the unit of the fit, whatever the model uses:

* **`in_unit(x, unit)`** is the number of x expressed in `unit`, given x
  in model units: `in_unit(P, MPa)`, `in_unit(T, K)`, `in_unit(m_dot,
  t/h)`. Temperatures take their scale offset into account (`in_unit(T,
  K)` is 298.15 for T = 25 °C). Difference units convert by the degree size
  (`in_unit(dT, dF)` is 18 for 10 K).
* **`from_unit(y, unit)`** reads the plain number y as a value in `unit`
  and converts it to the model unit. The result carries the dimension of
  `unit`, so it is shown and checked like any other value.

```
$UnitSystem Engineering
"Antoine equation for water: P in mmHg, T in °C"
T_w = 80 [C]
P_sat = from_unit(10^(8.07131 - 1730.63/(233.426 + in_unit(T_w, C))), mmHg)   // 0.4727 bar

"Cost correlation: C in k€, power in MW"
W_el = 1135.6 [kW]
C_turb = from_unit(1450*in_unit(W_el, MW)^0.7, kEUR)

"Ideal-gas density: p in kPa, R in kJ/kg-K, T in K give kg/m³"
P = 1 [bar]
T = 25 [C]
R = R#/molarmass(Air)
rho = from_unit(in_unit(P, kPa)/(in_unit(R, kJ/kg-K)*in_unit(T, K)), kg/m^3)  // 1.1685 kg/m³
```

All three stay right if the model is switched to SI or Imperial.

The program warns if `in_unit` or `from_unit` is given a unit of another
quantity than the variable (`in_unit(P, K)` for a pressure P).

**Choosing between the three tools:**

| You need | Use |
|---|---|
| an absolute temperature in a physical law (radiation, ideal gas, Carnot) | `abstemp(T)`, with `sigma#` and `R#` in model units |
| a value in the unit a correlation was fitted in | `in_unit(x, unit)` |
| to bring a correlation's result back into the model | `from_unit(y, unit)` |
| a fixed conversion factor | `convert(from, to)` |

`abstemp` and `in_unit(T, K)` agree in a °C or K model. In a °F model,
`abstemp` gives rankine, which matches `sigma#` and `R#` in Imperial model
units, while `in_unit(T, K)` gives kelvin.

## 10. `convert` and `converttemp` (EES style)

These work as in EES:

* `convert(from, to)` is the factor between two units of the same
  dimension: `convert(bar, kPa)` is 100 and `convert(m^2/s^2, kJ/kg)` is
  0.001. It is a plain number, fixed when the script is compiled.
* `converttemp(from, to, T)` converts a temperature value between scales:
  `converttemp(C, K, 25)` is 298.15.

Both assume you know which unit the value is in when you write the
equation. That is the model unit, so the equation is tied to one unit
system. `converttemp(C, K, T)` is wrong as soon as the model is in K.
`in_unit` and `from_unit` do not have this problem.

Do not combine `convert` with a unit on the same number:
`10 [bar]*convert(bar, kPa)` converts twice.

## 11. Custom units

Any unit name that is not a built-in unit is a **custom unit**: EUR, USD,
pax, CO2, trips. Each is a dimension of its own, combined with physical
units as usual: `[EUR/kWh]`, `[kg-CO2/MWh]`, `[MEUR/yr]`.

* SI prefixes apply when the bare name is also used in the script: with
  `EUR` or `kEUR` somewhere, `MEUR` is 10⁶ EUR.
* Values are held in the custom unit without a prefix, times the model unit
  of the physical part: `[MEUR/yr]` is held in EUR/s.
* The unit check, display units, `in_unit` and `from_unit` treat them like
  physical units: `in_unit(C_inv, kEUR)` for `C_inv = 12 [MEUR]` is 12 000.
* There are no factors between different custom units. EUR and USD are
  unrelated: write the exchange rate as a variable,
  `rate = 1.08 [USD/EUR]`.
* `$CustomUnits EUR pax` declares them. Undeclared ones get an info note.
  A name one letter away from a built-in unit gets a warning (`kgg`).

See the [user guide](USER_GUIDE.md#52-custom-units-currencies-people-emissions-)
for all the details.

## 12. Checklist of traps

| Symptom | Cause | Fix |
|---|---|---|
| A radiation loss or an ideal-gas density is far off in a °C model | `T^4` or `P/(R*T)` with T in °C | `abstemp(T)`; the program warns on `T^3` and `T^4` |
| A pinch of 5 K becomes −268 °C | `5 [K]` on a difference | `5 [dK]`, or no unit |
| Pump work 100× too small, kinetic energy 1000× too large (Engineering) | the model units do not multiply out (bar·m³/kg, m²/s²) | a **unit factor** warning gives the factor; use `convert`, or `in_unit`/`from_unit` |
| Results change after switching the unit system | inputs written without units | write `[unit]` on every input |
| A correlation gives nonsense in another unit system | it was written for the model units of one system | `in_unit` for its inputs, `from_unit` for its result |
| A value looks right but is in another unit than shown | a `{unit}` comment or display unit never converts | check the inferred unit in the unit column; display units only change the view |
| A heat-transfer duty is 1000× too large in kW | U in W/m²-K stays SI in a kJ system | the unit factor warning; multiply by `convert(W, kW)` |
| `converttemp(C, K, T)` is wrong after switching the model to K | it assumes the model scale | `in_unit(T, K)` or `abstemp(T)` |
| Imperial potential energy is off | `g#` has no Imperial unit of acceleration | `32.174 [ft/s^2]`, or `in_unit`/`from_unit` |
| kJ/kg and kJ/kmol cannot be converted in the unit column | mass and molar quantities differ by the molar mass | `h*molarmass(Fluid)` |

When in doubt, check two things. First, the **unit column** of a key result
shows the quantity the program inferred. Second, the **Problems panel**
lists unit-check conflicts, unit factors and temperature warnings, so a
model with a clean Problems panel and units on its inputs is consistent.
