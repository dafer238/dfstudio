//! Catalogue of selectable display units per physical dimension, display
//! presets, and per-quantity unit choices.
//!
//! A value is shown in the first unit found in this order:
//!
//! 1. the variable's own display unit (Variables panel, Initial values);
//! 2. the unit chosen for its quantity (*Units > Units per quantity*);
//! 3. the unit of the last display preset applied (*Units > Display units preset*);
//! 4. the unit from the script (`$Units`, `{unit}` comment, `[unit]` after
//!    the equation);
//! 5. the display unit system ([`UnitPrefs::display_system`], Engineering
//!    for a new model) or the model unit system, as chosen with
//!    [`UnitPrefs::open_in_model`].

use dfcore::units::{delta_of, is_delta_symbol, parse_unit, Dim, Unit, UnitSystem};
use dfcore::Model;
use std::collections::{BTreeMap, HashMap};

/// Units of a temperature difference: no offset, only the degree size.
pub const DELTA_TEMP_CHOICES: &[&str] = &["dC", "dK", "dF", "dR"];

/// Display units of a quantity of dimension `dim`; for [`Kind::TempDiff`]
/// the temperature-difference units instead of the absolute ones.
pub fn choices_of(dim: Dim, kind: Kind) -> Vec<&'static str> {
    if kind == Kind::TempDiff {
        return DELTA_TEMP_CHOICES.to_vec();
    }
    choices(dim)
}

/// Display units of an absolute (or plain) quantity of dimension `dim`.
pub fn choices(dim: Dim) -> Vec<&'static str> {
    let v: &[&str] = match dim {
        Dim::TEMP => &["C", "K", "F", "R"],
        Dim::PRESSURE => &["bar", "kPa", "MPa", "Pa", "atm", "psia", "mbar"],
        Dim::SPEC_ENERGY => &["kJ/kg", "J/kg", "MJ/kg", "Btu/lbm", "kWh/kg"],
        Dim::SPEC_ENTROPY => &["kJ/kg-K", "J/kg-K", "Btu/lbm-R"],
        Dim::MOLAR_ENERGY => &["kJ/kmol", "J/mol", "kJ/mol", "MJ/kmol", "Btu/lbmol"],
        Dim::MOLAR_ENTROPY => &["kJ/kmol-K", "J/mol-K", "Btu/lbmol-R"],
        Dim::ENERGY => &["kJ", "J", "MJ", "GJ", "kWh", "MWh", "Btu"],
        Dim::POWER => &["kW", "W", "MW", "GW", "hp", "Btu/h"],
        Dim::MASS_FLOW => &["kg/s", "kg/h", "t/h", "kg/min", "lbm/s", "lbm/h"],
        Dim::MOLAR_FLOW => &["kmol/s", "mol/s", "kmol/h", "lbmol/s", "lbmol/h"],
        Dim::DENSITY => &["kg/m^3", "g/cm^3", "lbm/ft^3"],
        Dim::SPEC_VOLUME => &["m^3/kg", "L/kg", "ft^3/lbm"],
        Dim::VELOCITY => &["m/s", "km/h", "ft/s"],
        Dim::VISCOSITY => &["Pa-s", "lbm/ft-s"],
        Dim::CONDUCTIVITY => &["W/m-K", "kW/m-K", "Btu/hr-ft-R"],
        Dim::MOLAR_MASS => &["kg/kmol", "g/mol", "kg/mol", "lbm/lbmol"],
        Dim::AMOUNT => &["kmol", "mol", "lbmol"],
        Dim::MASS => &["kg", "g", "t", "lbm"],
        Dim::LENGTH => &["m", "mm", "cm", "km", "in", "ft"],
        Dim::TIME => &["s", "min", "h", "day", "yr"],
        Dim::NONE => &["-", "%"],
        _ => &[],
    };
    v.iter().copied().filter(|u| parse_unit(u).map(|p| p.dim == dim).unwrap_or(false)).collect()
}

/// Display units offered for a variable of dimension `dim` in `model`: the
/// catalogue for physical quantities; for custom units (`EUR/yr`) every
/// compatible unit written in the script, the model unit, and their k, M and
/// G multiples (`kEUR/yr`, `MEUR/yr`).
pub fn choices_for(model: &Model, dim: Dim) -> Vec<String> {
    choices_for_kind(model, dim, Kind::Plain)
}

/// Display units offered for variable `i` of `model`, of dimension `dim`:
/// a temperature difference (written in `dK`, `dC`, ...) is offered the
/// difference units, not the absolute ones.
pub fn choices_for_var(model: &Model, i: usize, dim: Dim) -> Vec<String> {
    choices_for_kind(model, dim, var_kind(model, i, dim))
}

fn choices_for_kind(model: &Model, dim: Dim, kind: Kind) -> Vec<String> {
    if !dim.has_custom() {
        return choices_of(dim, kind).into_iter().map(str::to_string).collect();
    }
    model.with_units(|| {
        let mut seen: Vec<String> = Vec::new();
        let mut written: Vec<&str> = model.vars.iter().filter_map(|v| v.unit_hint.as_deref()).collect();
        written.extend(model.display_units.values().map(String::as_str));
        let mu = model.unit_system.unit_for(dim).symbol;
        let mut base = vec![mu];
        base.extend(written.into_iter().map(str::to_string));
        let fits = |u: &str| parse_unit(u).is_ok_and(|p| p.dim == dim);
        // a custom unit alone (no SI part): its root name and factor
        let custom_root = |t: &str| {
            parse_unit(t).ok().filter(|p| p.dim.si_part().is_none()).and_then(|p| {
                let mut it = p.dim.1.iter();
                match (it.next(), it.next()) {
                    (Some((id, 1)), None) => Some((dfcore::units::custom_name(id), p.factor)),
                    _ => None,
                }
            })
        };
        for u in base {
            let u = u.trim().to_string();
            if !fits(&u) {
                continue;
            }
            // `kEUR/yr` → `EUR/yr`, then its multiples
            let first = u.split(['/', '-', '*', ' ', '^']).next().unwrap_or("").to_string();
            let root = custom_root(&first).map(|(r, _)| format!("{r}{}", &u[first.len()..]));
            for v in [Some(u.clone()), root.clone()].into_iter().flatten() {
                if fits(&v) && !seen.contains(&v) {
                    seen.push(v);
                }
            }
            if let Some(r) = root {
                for p in ["k", "M", "G"] {
                    let v = format!("{p}{r}");
                    if fits(&v) && !seen.contains(&v) {
                        seen.push(v);
                    }
                }
            }
        }
        seen
    })
}

/// Declare custom units in a script: append them to its `$CustomUnits` line,
/// or add one after the leading directives (`$UnitSystem`, ...).
pub fn declare_custom_units(text: &str, names: &[String]) -> String {
    if names.is_empty() {
        return text.to_string();
    }
    let add = names.join(" ");
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if let Some(l) = lines.iter_mut().find(|l| l.trim_start().to_lowercase().starts_with("$customunits")) {
        let keep = l.trim_end_matches('\r').trim_end().to_string();
        *l = format!("{keep} {add}");
        return lines.join("\n");
    }
    let at = lines.iter().take_while(|l| l.trim_start().starts_with('$')).count();
    lines.insert(at, format!("$CustomUnits {add}"));
    lines.join("\n")
}

/// A physical quantity whose display unit can be chosen for all the
/// variables of that dimension at once.
pub struct Quantity {
    /// Stable key, stored in project files.
    pub key: &'static str,
    pub label: &'static str,
    pub dim: Dim,
    /// Which variables of the dimension the quantity covers.
    pub kind: Kind,
    /// Shown on hover in the menu.
    pub note: &'static str,
}

/// Variables of one dimension that are different quantities for display.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// Every variable of the dimension (an absolute temperature, for
    /// temperatures).
    Plain,
    /// A temperature difference: a temperature variable whose unit in the
    /// script is a difference unit (`dT_sh = 5 [dK]`, `{dC}`). It converts
    /// by the degree size alone (1 dC = 1 dK = 1.8 dF = 1.8 dR).
    TempDiff,
    /// A dimensionless value written in `-` or `%`, or computed without a
    /// unit (efficiencies, fractions, ratios); not angles.
    Ratio,
}

/// Unit symbols of a [`Kind::Ratio`] variable.
fn is_ratio_symbol(s: &str) -> bool {
    matches!(s.trim(), "" | "-" | "1" | "%")
}

/// The unit a variable has in the script: its `$Units` entry, or the unit
/// written with it (`[unit]`, `{unit}`).
fn script_unit(model: &Model, i: usize) -> Option<&str> {
    model.display_units.get(&(i as u32)).or(model.vars.get(i)?.unit_hint.as_ref()).map(String::as_str)
}

/// The kind of quantity of variable `i`, of dimension `dim`. Units chosen
/// in the app do not change it: it comes from the script, so a temperature
/// difference stays one whatever unit it is shown in.
pub fn var_kind(model: &Model, i: usize, dim: Dim) -> Kind {
    let u = script_unit(model, i);
    if dim == Dim::TEMP && u.is_some_and(is_delta_symbol) {
        Kind::TempDiff
    } else if dim.is_none() && !dim.has_custom() && u.is_none_or(is_ratio_symbol) {
        Kind::Ratio
    } else {
        Kind::Plain
    }
}

/// Whether `unit` is a display unit of quantity `q` (an absolute
/// temperature unit is not one of a temperature difference, nor the reverse).
pub fn unit_fits(q: &Quantity, unit: &str) -> bool {
    let Ok(p) = parse_unit(unit) else { return false };
    p.dim == q.dim
        && match q.kind {
            Kind::TempDiff => is_delta_symbol(unit),
            Kind::Ratio => is_ratio_symbol(unit),
            Kind::Plain => !is_delta_symbol(unit),
        }
}

const MASS_BASIS: &str = "Mass-specific (per kg). A per-mole value needs the molar mass of the fluid, which a variable does not carry, so it is a different quantity: define it in the script, e.g. h_m = h*molarmass(Water), and choose its unit under the molar quantity.";

pub const QUANTITIES: &[Quantity] = &[
    Quantity { kind: Kind::Plain, key: "temperature", label: "Temperature", dim: Dim::TEMP, note: "" },
    Quantity {
        kind: Kind::TempDiff,
        key: "temperature_difference",
        label: "Temperature difference",
        dim: Dim::TEMP,
        note: "Temperature variables written in a difference unit in the script (dT_sh = 5 [dK], {dC}). They convert by the degree size alone, without the offset of the absolute scales: 1 dC = 1 dK = 1.8 dF = 1.8 dR.",
    },
    Quantity { kind: Kind::Plain, key: "pressure", label: "Pressure", dim: Dim::PRESSURE, note: "" },
    Quantity { kind: Kind::Plain, key: "specific_energy", label: "Specific enthalpy / energy", dim: Dim::SPEC_ENERGY, note: MASS_BASIS },
    Quantity { kind: Kind::Plain, key: "specific_entropy", label: "Specific entropy / heat capacity", dim: Dim::SPEC_ENTROPY, note: MASS_BASIS },
    Quantity {
        kind: Kind::Plain,
        key: "molar_energy",
        label: "Molar enthalpy / energy",
        dim: Dim::MOLAR_ENERGY,
        note: "Variables whose dimension is energy per amount of substance, e.g. h_m = h*molarmass(Water) or a literal in [kJ/kmol].",
    },
    Quantity {
        kind: Kind::Plain,
        key: "molar_entropy",
        label: "Molar entropy / heat capacity",
        dim: Dim::MOLAR_ENTROPY,
        note: "Variables whose dimension is entropy per amount of substance, e.g. R# or a literal in [kJ/kmol-K].",
    },
    Quantity { kind: Kind::Plain, key: "energy", label: "Energy", dim: Dim::ENERGY, note: "" },
    Quantity { kind: Kind::Plain, key: "power", label: "Power / heat rate", dim: Dim::POWER, note: "" },
    Quantity { kind: Kind::Plain, key: "mass_flow", label: "Mass flow rate", dim: Dim::MASS_FLOW, note: "" },
    Quantity { kind: Kind::Plain, key: "molar_flow", label: "Molar flow rate", dim: Dim::MOLAR_FLOW, note: "" },
    Quantity { kind: Kind::Plain, key: "density", label: "Density", dim: Dim::DENSITY, note: "" },
    Quantity { kind: Kind::Plain, key: "specific_volume", label: "Specific volume", dim: Dim::SPEC_VOLUME, note: "" },
    Quantity { kind: Kind::Plain, key: "velocity", label: "Velocity", dim: Dim::VELOCITY, note: "" },
    Quantity { kind: Kind::Plain, key: "viscosity", label: "Dynamic viscosity", dim: Dim::VISCOSITY, note: "" },
    Quantity { kind: Kind::Plain, key: "conductivity", label: "Thermal conductivity", dim: Dim::CONDUCTIVITY, note: "" },
    Quantity { kind: Kind::Plain, key: "molar_mass", label: "Molar mass", dim: Dim::MOLAR_MASS, note: "" },
    Quantity { kind: Kind::Plain, key: "amount", label: "Amount of substance", dim: Dim::AMOUNT, note: "" },
    Quantity { kind: Kind::Plain, key: "mass", label: "Mass", dim: Dim::MASS, note: "" },
    Quantity { kind: Kind::Plain, key: "length", label: "Length", dim: Dim::LENGTH, note: "" },
    Quantity { kind: Kind::Plain, key: "time", label: "Time", dim: Dim::TIME, note: "" },
    Quantity {
        kind: Kind::Ratio,
        key: "dimensionless",
        label: "Dimensionless (per unit / percent)",
        dim: Dim::NONE,
        note: "Dimensionless variables written in - or % or computed as a ratio (efficiencies, fractions, pressure ratios): show them all per unit (0.85) or in percent (85 %). A bare number without a unit (eta = 0.85) has no known dimension: write eta = 0.85 [-] to include it. Angles (deg, rad) are left alone, and display presets do not change this choice.",
    },
];

/// Key in [`UnitPrefs::quantities`] of a quantity with custom units, e.g.
/// `custom:EUR/s` (the dimension in model base units).
pub fn custom_key(dim: Dim) -> String {
    format!("custom:{dim}")
}

/// The catalogue entry of a dimension and kind.
pub fn quantity_of(dim: Dim, kind: Kind) -> Option<&'static Quantity> {
    QUANTITIES.iter().find(|q| q.dim == dim && q.kind == kind)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum DisplayPreset {
    ModelUnits,
    SI,
    Engineering,
    Imperial,
}

impl DisplayPreset {
    pub const ALL: [DisplayPreset; 4] = [DisplayPreset::ModelUnits, DisplayPreset::SI, DisplayPreset::Engineering, DisplayPreset::Imperial];
    pub fn label(self) -> &'static str {
        match self {
            DisplayPreset::ModelUnits => "Model unit system",
            DisplayPreset::SI => "SI (K, Pa, J)",
            DisplayPreset::Engineering => "Engineering (C, bar, kJ)",
            DisplayPreset::Imperial => "Imperial (F, psia, Btu)",
        }
    }
    pub fn unit_for(self, dim: Dim, model: &UnitSystem) -> Unit {
        match self {
            DisplayPreset::ModelUnits => model.unit_for(dim),
            DisplayPreset::SI => Unit::si(dim),
            DisplayPreset::Engineering => {
                let mut u = UnitSystem::engineering().unit_for(dim);
                if dim == Dim::POWER {
                    u = parse_unit("kW").unwrap();
                }
                u
            }
            DisplayPreset::Imperial => UnitSystem::imperial().unit_for(dim),
        }
    }
}

/// Display units chosen for whole quantities: the last preset applied and
/// the units picked per quantity on top of it.
#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct UnitPrefs {
    /// Last display preset applied; `None`: units from the script.
    pub preset: Option<DisplayPreset>,
    /// Unit symbol per quantity, by [`Quantity::key`].
    pub quantities: BTreeMap<String, String>,
    /// Display unit system: the units of the variables that nothing above,
    /// nor the script, gives a unit (unless [`Self::open_in_model`]).
    /// Engineering for a new model, so that SI model units read as °C, bar,
    /// kJ/kg and kW. `None` (files before 1.7.1): the model units.
    #[serde(alias = "fallback")]
    pub display_system: Option<DisplayPreset>,
    /// Show those variables in the model units instead of the display unit
    /// system.
    pub open_in_model: bool,
}

impl UnitPrefs {
    pub fn is_empty(&self) -> bool {
        self.preset.is_none() && self.quantities.is_empty() && self.open_system().is_none()
    }

    /// Units of the variables that get no unit otherwise: the display unit
    /// system, or `None` for the model units.
    pub fn open_system(&self) -> Option<DisplayPreset> {
        self.display_system.filter(|p| !self.open_in_model && *p != DisplayPreset::ModelUnits)
    }

    /// Apply a preset: every quantity takes the preset's unit.
    pub fn set_preset(&mut self, p: DisplayPreset) {
        self.preset = Some(p);
        self.quantities.clear();
    }

    /// The unit picked for a quantity (not the preset's).
    pub fn chosen(&self, q: &Quantity) -> Option<&str> {
        self.quantities.get(q.key).map(String::as_str).filter(|u| unit_fits(q, u))
    }

    /// The unit the last preset gives quantity `q`: for a temperature
    /// difference the difference unit of the preset's temperature unit (C
    /// gives dC); dimensionless values have none.
    pub fn preset_unit(&self, q: &Quantity, model: &UnitSystem) -> Option<String> {
        preset_unit(self.preset?, q.dim, q.kind, model)
    }

    /// Display unit for every variable of dimension `dim` and kind `kind`,
    /// if the quantity choices or the preset set one.
    pub fn unit_for(&self, dim: Dim, kind: Kind, model: &UnitSystem) -> Option<String> {
        if dim.has_custom() {
            // presets do not know custom units: only a choice for the quantity applies
            return self.quantities.get(&custom_key(dim)).filter(|u| parse_unit(u).is_ok_and(|p| p.dim == dim)).cloned();
        }
        let q = quantity_of(dim, kind);
        if let Some(u) = q.and_then(|q| self.chosen(q)) {
            return Some(u.to_string());
        }
        preset_unit(self.preset?, dim, kind, model)
    }
}

fn preset_unit(p: DisplayPreset, dim: Dim, kind: Kind, model: &UnitSystem) -> Option<String> {
    // dimensionless values keep their unit (presets do not turn % into -)
    if dim.is_none() {
        return None;
    }
    let u = p.unit_for(dim, model);
    if kind == Kind::TempDiff {
        return delta_of(&u.symbol).map(str::to_string);
    }
    // compound units without a readable symbol keep the script's unit
    parse_unit(&u.symbol).ok().filter(|p| p.dim == dim).map(|_| u.symbol)
}

/// Display unit of a quantity that is no variable of the model (component
/// results, property-plot axes, columns computed from CoolProp): the
/// quantity choice or preset of `prefs`, else its display unit system, else
/// the model unit. `None`: the model unit. A temperature difference takes
/// the difference unit of the same degree size (dK, dC, dF, dR).
pub fn dim_unit(prefs: Option<&UnitPrefs>, dim: Dim, kind: Kind, model: &UnitSystem) -> Unit {
    let pick = prefs.and_then(|p| p.unit_for(dim, kind, model).or_else(|| p.open_system().and_then(|s| preset_unit(s, dim, kind, model))));
    if let Some(u) = pick.and_then(|s| parse_unit(&s).ok()).filter(|u| u.dim == dim) {
        return u;
    }
    let u = model.unit_for(dim);
    if kind == Kind::TempDiff {
        if let Some(d) = delta_of(&u.symbol).and_then(|s| parse_unit(s).ok()) {
            return d;
        }
    }
    u
}

/// Model unit of every variable that has a dimension, as a display-unit map:
/// with it every value shows in the model's unit system (a report or table
/// "in model units"). Variables without a dimension keep the script's unit.
pub fn model_units_map(model: &Model) -> HashMap<String, String> {
    model.with_units(|| {
        let mut out = HashMap::with_capacity(model.vars.len());
        for (i, v) in model.vars.iter().enumerate() {
            let Some(d) = model.var_dim(i as u32) else { continue };
            if d.is_none() || d.has_custom() {
                continue;
            }
            if let Some(u) = preset_unit(DisplayPreset::ModelUnits, d, var_kind(model, i, d), &model.unit_system) {
                out.insert(v.name.clone(), u);
            }
        }
        out
    })
}

/// Display unit of every variable: the per-variable choices over the
/// per-quantity ones (see the module documentation for the order).
pub fn effective_units(model: &Model, per_var: &HashMap<String, String>, prefs: &UnitPrefs) -> HashMap<String, String> {
    model.with_units(|| effective_units_in(model, per_var, prefs))
}

fn effective_units_in(model: &Model, per_var: &HashMap<String, String>, prefs: &UnitPrefs) -> HashMap<String, String> {
    if prefs.is_empty() && per_var.is_empty() {
        return HashMap::new();
    }
    let mut out = HashMap::with_capacity(model.vars.len());
    for (i, v) in model.vars.iter().enumerate() {
        let Some(d) = model.var_dim(i as u32) else {
            if let Some(u) = per_var.get(&v.name) {
                out.insert(v.name.clone(), u.clone());
            }
            continue;
        };
        let kind = var_kind(model, i, d);
        if let Some(u) = prefs.unit_for(d, kind, &model.unit_system) {
            out.insert(v.name.clone(), u);
        }
        if !out.contains_key(&v.name) && !model.display_units.contains_key(&(i as u32)) && v.unit_hint.is_none() {
            if let Some(u) = prefs.open_system().and_then(|p| preset_unit(p, d, kind, &model.unit_system)) {
                out.insert(v.name.clone(), u);
            }
        }
        if let Some(u) = per_var.get(&v.name) {
            // a temperature difference is never shown in an absolute unit
            // (that would add the scale offset), nor the reverse; such a
            // choice, from an older version, is ignored
            if d != Dim::TEMP || is_delta_symbol(u) == (kind == Kind::TempDiff) {
                out.insert(v.name.clone(), u.clone());
            }
        }
    }
    // per-variable units of names the model does not have (yet) are kept
    for (k, u) in per_var {
        if !out.contains_key(k) && model.var(k).is_none() {
            out.insert(k.clone(), u.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{run, Request};
    use crate::app::display_in;

    const SCRIPT: &str = "m_dot = 10 [kg/s]\nh = 2500 [kJ/kg]\nQ = m_dot*h\nM = molarmass(Water)\nh_m = h*M\nT = 25 [C]\nP = 2 [bar]\n$Units P = kPa\n";

    /// The scripts of these tests are written in the Engineering system.
    fn analyse(s: &str) -> crate::analysis::Analysis {
        let opts = dfcore::CompileOptions { unit_system: Some(UnitSystem::engineering()), ..Default::default() };
        run(Request { gen: 1, text: s.into(), opts, solve: true, solve_opts: Default::default(), warm: None, fallback: None, init: Default::default() })
    }

    fn shown(a: &crate::analysis::Analysis, units: &HashMap<String, String>, name: &str) -> (f64, String) {
        let i = a.model.var(name).unwrap() as usize;
        display_in(units, a, i, a.solution.as_ref().unwrap().x[i])
    }

    #[test]
    fn declare_line() {
        let n = vec!["EUR".to_string(), "pax".to_string()];
        assert_eq!(declare_custom_units("$UnitSystem SI\nx = 1 [EUR]", &n), "$UnitSystem SI\n$CustomUnits EUR pax\nx = 1 [EUR]");
        assert_eq!(declare_custom_units("x = 1\n$CustomUnits USD\n", &n), "x = 1\n$CustomUnits USD EUR pax\n");
    }

    /// Custom units: the dropdown offers the script's spellings and their
    /// multiples; a choice for the quantity applies to all its variables.
    #[test]
    fn custom_quantities() {
        let a = analyse("C = 12 [MEUR]\nc_om = 300 [kEUR/yr]\nOM = c_om*20 [yr]\nTotal = C + OM {EUR}\nn = 4 [pax]\n");
        assert!(a.solution.as_ref().unwrap().converged);
        let m = &a.model;
        let d = m.var_dim(m.var("Total").unwrap()).unwrap();
        let c = choices_for(m, d);
        for u in ["EUR", "MEUR", "kEUR", "GEUR"] {
            assert!(c.iter().any(|x| x == u), "{u} not in {c:?}");
        }
        let d2 = m.var_dim(m.var("c_om").unwrap()).unwrap();
        let c2 = choices_for(m, d2);
        assert!(c2.iter().any(|x| x == "kEUR/yr") && c2.iter().any(|x| x == "MEUR/yr"), "{c2:?}");
        // presets leave custom quantities alone, a quantity choice applies
        let mut prefs = UnitPrefs::default();
        prefs.set_preset(DisplayPreset::SI);
        assert_eq!(prefs.unit_for(d, Kind::Plain, &m.unit_system), None);
        prefs.quantities.insert(custom_key(d), "MEUR".into());
        let du = effective_units(m, &HashMap::new(), &prefs);
        let (x, u) = shown(&a, &du, "Total");
        assert_eq!(u, "MEUR");
        assert!((x - 18.0).abs() < 1e-9, "{x}");
        assert_eq!(shown(&a, &du, "n").1, "pax");
    }

    const DELTA: &str = "T_1 = 80 [C]\nT_2 = 60 [C]\nDT = T_1 - T_2 {dC}\ndT_sh = 5 [dK]\neta = 0.85 [-]\nn = 3\nx = 40 [%]\nang = 30 [deg]\nP = 2 [bar]\nr = P/(1 [bar])\n";

    fn close(a: (f64, String), x: f64, u: &str) {
        assert_eq!(a.1, u);
        assert!((a.0 - x).abs() < 1e-9, "{} {u} != {x}", a.0);
    }

    /// A temperature difference is its own quantity: the dropdown offers
    /// dC, dK, dF and dR (never C or K, which would add the scale offset),
    /// and an absolute temperature keeps the absolute units.
    #[test]
    fn temperature_difference_choices() {
        let a = analyse(DELTA);
        assert!(a.solution.as_ref().unwrap().converged);
        let m = &a.model;
        let var = |n: &str| m.var(n).unwrap() as usize;
        assert_eq!(var_kind(m, var("DT"), Dim::TEMP), Kind::TempDiff);
        assert_eq!(var_kind(m, var("dT_sh"), Dim::TEMP), Kind::TempDiff);
        assert_eq!(var_kind(m, var("T_1"), Dim::TEMP), Kind::Plain);
        assert_eq!(choices_for_var(m, var("DT"), Dim::TEMP), ["dC", "dK", "dF", "dR"]);
        assert_eq!(choices_for_var(m, var("T_1"), Dim::TEMP), ["C", "K", "F", "R"]);
        // as in the script, and per variable: scale only
        close(shown(&a, &effective_units(m, &HashMap::new(), &UnitPrefs::default()), "DT"), 20.0, "dC");
        for (u, x) in [("dK", 20.0), ("dF", 36.0), ("dR", 36.0), ("dC", 20.0)] {
            let per_var = HashMap::from([("dt".to_string(), u.to_string())]);
            close(shown(&a, &effective_units(m, &per_var, &UnitPrefs::default()), "DT"), x, u);
        }
        // the absolute unit an older version stored for the difference is ignored
        let per_var = HashMap::from([("dt".to_string(), "K".to_string())]);
        close(shown(&a, &effective_units(m, &per_var, &UnitPrefs::default()), "DT"), 20.0, "dC");
    }

    /// Presets give a difference the difference unit of their temperature
    /// unit, and *Units per quantity* has one entry for differences.
    #[test]
    fn temperature_difference_presets_and_quantity() {
        let a = analyse(DELTA);
        let m = &a.model;
        let mut prefs = UnitPrefs::default();
        prefs.set_preset(DisplayPreset::SI);
        let du = effective_units(m, &HashMap::new(), &prefs);
        close(shown(&a, &du, "DT"), 20.0, "dK");
        close(shown(&a, &du, "T_1"), 353.15, "K");
        prefs.set_preset(DisplayPreset::Imperial);
        let du = effective_units(m, &HashMap::new(), &prefs);
        close(shown(&a, &du, "DT"), 36.0, "dF");
        close(shown(&a, &du, "dT_sh"), 9.0, "dF");
        assert!((shown(&a, &du, "T_1").0 - 176.0).abs() < 1e-9);
        // a choice for differences leaves absolute temperatures alone, and
        // the reverse
        prefs.set_preset(DisplayPreset::Engineering);
        prefs.quantities.insert("temperature_difference".into(), "dR".into());
        prefs.quantities.insert("temperature".into(), "K".into());
        let du = effective_units(m, &HashMap::new(), &prefs);
        close(shown(&a, &du, "DT"), 36.0, "dR");
        close(shown(&a, &du, "dT_sh"), 9.0, "dR");
        close(shown(&a, &du, "T_1"), 353.15, "K");
        // a mismatched stored unit is not taken
        let q = quantity_of(Dim::TEMP, Kind::TempDiff).unwrap();
        assert!(unit_fits(q, "dF") && !unit_fits(q, "F") && !unit_fits(quantity_of(Dim::TEMP, Kind::Plain).unwrap(), "dC"));
        prefs.quantities.insert("temperature_difference".into(), "C".into());
        assert_eq!(prefs.unit_for(Dim::TEMP, Kind::TempDiff, &m.unit_system).as_deref(), Some("dC"));
    }

    /// An angle of a model in degrees, shown in radians and in degrees.
    #[test]
    fn angle_of_a_degrees_model() {
        let a = analyse("$UnitSystem SI C kPa kJ mass deg\nang = 30 [deg]\n");
        for (u, x) in [("rad", std::f64::consts::FRAC_PI_6), ("deg", 30.0)] {
            let du = HashMap::from([("ang".to_string(), u.to_string())]);
            close(shown(&a, &du, "ang"), x, u);
        }
    }

    /// *Units per quantity > Dimensionless* shows every unitless, - or %
    /// value per unit or in percent; angles are not touched, nor do presets
    /// change the choice.
    #[test]
    fn dimensionless_quantity() {
        let a = analyse(DELTA);
        let m = &a.model;
        let var = |n: &str| m.var(n).unwrap() as usize;
        assert_eq!(var_kind(m, var("eta"), Dim::NONE), Kind::Ratio);
        assert_eq!(var_kind(m, var("x"), Dim::NONE), Kind::Ratio);
        assert_eq!(var_kind(m, var("ang"), Dim::NONE), Kind::Plain);
        let mut prefs = UnitPrefs::default();
        prefs.quantities.insert("dimensionless".into(), "%".into());
        let du = effective_units(m, &HashMap::new(), &prefs);
        close(shown(&a, &du, "eta"), 85.0, "%");
        close(shown(&a, &du, "x"), 40.0, "%");
        close(shown(&a, &du, "ang"), 30.0, "deg");
        // a ratio computed from dimensional values is dimensionless too
        close(shown(&a, &du, "r"), 200.0, "%");
        // a bare number has no known dimension (it may stand for a value in
        // any unit), so it is not shown in percent
        assert_eq!(m.var_dim(var("n") as u32), None);
        close(shown(&a, &du, "n"), 3.0, "");
        close(shown(&a, &du, "P"), 2.0, "bar");
        prefs.quantities.insert("dimensionless".into(), "-".into());
        let du = effective_units(m, &HashMap::new(), &prefs);
        close(shown(&a, &du, "x"), 0.4, "-");
        // a preset alone leaves dimensionless values as in the script
        prefs.set_preset(DisplayPreset::SI);
        let du = effective_units(m, &HashMap::new(), &prefs);
        close(shown(&a, &du, "x"), 40.0, "%");
        // a per-variable choice still wins
        prefs.quantities.insert("dimensionless".into(), "%".into());
        let per_var = HashMap::from([("eta".to_string(), "-".to_string())]);
        close(shown(&a, &effective_units(m, &per_var, &prefs), "eta"), 0.85, "-");
    }

    #[test]
    fn catalogue_units_parse_to_their_quantity() {
        for q in QUANTITIES {
            let c = choices_of(q.dim, q.kind);
            assert!(c.len() >= 2, "{}: {c:?}", q.key);
            assert!(c.iter().all(|u| unit_fits(q, u)), "{}: {c:?}", q.key);
            if q.kind == Kind::Ratio {
                continue; // presets leave dimensionless values alone
            }
            for p in DisplayPreset::ALL {
                let u = UnitPrefs { preset: Some(p), quantities: Default::default(), ..Default::default() }.unit_for(q.dim, q.kind, &UnitSystem::engineering());
                assert!(u.is_some(), "{} has no unit in preset {p:?}", q.key);
            }
        }
    }

    /// A report "in model units": every variable in the model's system,
    /// over the script's units and hints; quantities that are no variable
    /// follow the display preferences, or the model units without them.
    #[test]
    fn model_units_and_dim_units() {
        let si = "$UnitSystem SI\nT = 730 [C]\nP = 276 [bar]\nh = 1259 [kJ/kg]\nW = 1000 [kW]*2 {kW}\ndT = 7.4 [dK]\n";
        let a =
            run(Request { gen: 1, text: si.into(), opts: Default::default(), solve: true, solve_opts: Default::default(), warm: None, fallback: None, init: Default::default() });
        assert!(a.solution.as_ref().unwrap().converged);
        let mu = model_units_map(&a.model);
        let (t, tu) = shown(&a, &mu, "T");
        assert_eq!(tu, "K");
        assert!((t - 1003.15).abs() < 1e-9, "{t}");
        assert_eq!(shown(&a, &mu, "P").1, "Pa");
        assert_eq!(shown(&a, &mu, "h").1, "J/kg");
        let (w, wu) = shown(&a, &mu, "W");
        assert_eq!(wu, "W");
        assert!((w - 2.0e6).abs() < 1e-6, "{w}");
        let (dt, du) = shown(&a, &mu, "dT");
        assert!(du == "K" || du == "dK", "{du}");
        assert!((dt - 7.4).abs() < 1e-12, "{dt}");
        // quantities that are no variable
        let us = &a.model.unit_system;
        assert_eq!(dim_unit(None, Dim::PRESSURE, Kind::Plain, us).symbol, "Pa");
        assert_eq!(dim_unit(None, Dim::TEMP, Kind::TempDiff, us).symbol, "dK");
        let prefs = UnitPrefs { display_system: Some(DisplayPreset::Engineering), ..Default::default() };
        assert_eq!(dim_unit(Some(&prefs), Dim::PRESSURE, Kind::Plain, us).symbol, "bar");
        assert_eq!(dim_unit(Some(&prefs), Dim::SPEC_ENERGY, Kind::Plain, us).symbol, "kJ/kg");
        assert_eq!(dim_unit(Some(&prefs), Dim::TEMP, Kind::Plain, us).symbol, "C");
        let d = dim_unit(Some(&prefs), Dim::TEMP, Kind::TempDiff, us);
        assert_eq!(d.symbol, "dC");
        assert!((d.from_si(5.0) - 5.0).abs() < 1e-12);
        let imp = UnitPrefs { display_system: Some(DisplayPreset::Imperial), ..Default::default() };
        let d = dim_unit(Some(&imp), Dim::TEMP, Kind::TempDiff, us);
        assert_eq!(d.symbol, "dF");
        assert!((d.from_si(5.0) - 9.0).abs() < 1e-9);
        // the display system set to the model units: the model units
        let own = UnitPrefs { display_system: Some(DisplayPreset::Engineering), open_in_model: true, ..Default::default() };
        assert_eq!(dim_unit(Some(&own), Dim::PRESSURE, Kind::Plain, us).symbol, "Pa");
    }

    #[test]
    fn preset_then_quantity_override() {
        let a = analyse(SCRIPT);
        assert!(a.solution.as_ref().unwrap().converged);
        let mut prefs = UnitPrefs::default();
        prefs.set_preset(DisplayPreset::Engineering);
        prefs.quantities.insert("mass_flow".into(), "t/h".into());
        let du = effective_units(&a.model, &HashMap::new(), &prefs);
        let (x, u) = shown(&a, &du, "m_dot");
        assert_eq!(u, "t/h");
        assert!((x - 36.0).abs() < 1e-9, "{x}");
        // the preset still applies to the other quantities, also over the script's {kPa}
        assert_eq!(shown(&a, &du, "P").1, "bar");
        assert_eq!(shown(&a, &du, "h").1, "kJ/kg");
        // a per-variable choice wins over the quantity
        let per_var = HashMap::from([("m_dot".to_string(), "kg/h".to_string())]);
        let du = effective_units(&a.model, &per_var, &prefs);
        assert_eq!(shown(&a, &du, "m_dot").1, "kg/h");
        // a new preset resets the quantity choices
        prefs.set_preset(DisplayPreset::SI);
        let du = effective_units(&a.model, &HashMap::new(), &prefs);
        assert_eq!(shown(&a, &du, "m_dot").1, "kg/s");
        assert_eq!(shown(&a, &du, "T").1, "K");
    }

    #[test]
    fn quantity_without_preset_keeps_script_units_elsewhere() {
        let a = analyse(SCRIPT);
        let prefs = UnitPrefs { preset: None, quantities: BTreeMap::from([("specific_energy".to_string(), "J/kg".to_string())]), ..Default::default() };
        let du = effective_units(&a.model, &HashMap::new(), &prefs);
        let (x, u) = shown(&a, &du, "h");
        assert_eq!(u, "J/kg");
        assert!((x - 2.5e6).abs() < 1e-6);
        assert_eq!(shown(&a, &du, "P").1, "kPa");
        // an unparsable or mismatched stored unit is ignored
        let bad = UnitPrefs { preset: None, quantities: BTreeMap::from([("specific_energy".to_string(), "bar".to_string())]), ..Default::default() };
        assert_eq!(shown(&a, &effective_units(&a.model, &HashMap::new(), &bad), "h").1, "kJ/kg");
    }

    /// In an SI model, the Engineering display unit system shows the
    /// variables the script gives no unit in °C, bar and kJ/kg; a unit from
    /// the script, and a temperature difference, keep theirs. The toggle
    /// shows them in the model units instead.
    #[test]
    fn display_system_in_si_model() {
        let src = "$Units W = MW\nT_1 = 300 [K]\nT_2 = T_1 + dT\ndT = 20 [dK]\nP = 2e5 [Pa]\nh = enthalpy(Water, T=T_1, P=P)\nW = 3e6 [W]\nP_2 = 2*P\n";
        let a =
            run(Request { gen: 1, text: src.into(), opts: Default::default(), solve: true, solve_opts: Default::default(), warm: None, fallback: None, init: Default::default() });
        assert!(a.solution.as_ref().unwrap().converged);
        let mut prefs = UnitPrefs { display_system: Some(DisplayPreset::Engineering), ..Default::default() };
        let du = effective_units(&a.model, &HashMap::new(), &prefs);
        assert_eq!(shown(&a, &du, "T_2").1, "C");
        assert!((shown(&a, &du, "T_2").0 - 46.85).abs() < 1e-9);
        assert_eq!(shown(&a, &du, "P_2").1, "bar");
        assert!((shown(&a, &du, "P_2").0 - 4.0).abs() < 1e-12);
        assert_eq!(shown(&a, &du, "h").1, "kJ/kg");
        // units from the script are kept
        assert_eq!(shown(&a, &du, "T_1").1, "K");
        assert_eq!(shown(&a, &du, "W").1, "MW");
        assert_eq!(shown(&a, &du, "dT").1, "dK");
        // without a display unit system, or toggled to the model units
        assert_eq!(shown(&a, &HashMap::new(), "P_2").1, "Pa");
        prefs.open_in_model = true;
        let du = effective_units(&a.model, &HashMap::new(), &prefs);
        assert_eq!(shown(&a, &du, "P_2").1, "Pa");
        assert_eq!(shown(&a, &du, "W").1, "MW");
        // another display unit system
        prefs.open_in_model = false;
        prefs.display_system = Some(DisplayPreset::Imperial);
        let du = effective_units(&a.model, &HashMap::new(), &prefs);
        assert_eq!(shown(&a, &du, "P_2").1, "psia");
        // files of 1.7.1 previews stored it as `fallback`
        let old: UnitPrefs = serde_json::from_str(r#"{"fallback":"Engineering"}"#).unwrap();
        assert_eq!(old.display_system, Some(DisplayPreset::Engineering));
    }

    /// kJ/kmol applies to molar variables, with the molar mass in kg/kmol.
    #[test]
    fn molar_quantities() {
        let a = analyse(SCRIPT);
        let sol = a.solution.as_ref().unwrap();
        assert!(sol.converged);
        let i = a.model.var("h_m").unwrap();
        assert_eq!(a.model.var_dim(i), Some(Dim::MOLAR_ENERGY));
        let m = sol.x[a.model.var("M").unwrap() as usize];
        assert!((m - 18.015268).abs() < 1e-3, "{m}");
        // in the model (Engineering) h_m is in kJ/kmol
        let (x, u) = shown(&a, &HashMap::new(), "h_m");
        assert_eq!(u, "kJ/kmol");
        assert!((x - 2500.0 * m).abs() < 1e-6, "{x}");
        let prefs = UnitPrefs { preset: Some(DisplayPreset::Engineering), quantities: BTreeMap::from([("molar_energy".to_string(), "J/mol".to_string())]), ..Default::default() };
        let (x, u) = shown(&a, &effective_units(&a.model, &HashMap::new(), &prefs), "h_m");
        assert_eq!(u, "J/mol");
        assert!((x - 2500.0 * m).abs() < 1e-6, "{x}");
        // R# = 8.314 kJ/kmol-K, so R#/M is the specific gas constant in kJ/kg-K
        let b = analyse("R = R#/molarmass(Nitrogen)");
        let r = b.solution.as_ref().unwrap().x[b.model.var("R").unwrap() as usize];
        assert!((r - 0.29680).abs() < 1e-4, "{r}");
        assert_eq!(shown(&b, &HashMap::new(), "R").1, "kJ/kg-K");
    }
}
