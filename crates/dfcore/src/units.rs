//! Physical units, dimensions and unit systems.
//!
//! Design: the equations of a model are
//! evaluated in the model's *unit system* (e.g. °C, bar, kJ/kg). Numeric
//! literals that carry a unit (`25 [C]`) are converted to the unit system,
//! property functions convert their inputs/outputs at the call boundary, and
//! every variable can additionally have its own *display unit*. Conversions
//! are affine (`SI = factor * value + offset`), so they cost one FMA.

use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

/// Exponents of the SI base dimensions (M, L, T, Θ, N, I, J) and of the
/// user's custom base units (`EUR`, `pax`, ...; see [`Custom`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Dim(pub [i8; 7], #[serde(default, skip_serializing_if = "Custom::is_none")] pub Custom);

/// Most distinct custom base units in one dimension (`EUR/pax-trip` has 3).
pub const MAX_CUSTOM: usize = 6;

/// Exponents of custom base units: pairs (interned id, exponent), sorted by
/// id, unused slots `(0, 0)`. A custom base unit is any token that is not a
/// built-in unit (`EUR`, `USD`, `pax`, `CO2`); it is a dimension of its own,
/// so `EUR/yr` is EUR·time⁻¹ and converts to `kEUR/day` but not to `USD/yr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Custom(pub [(u16, i8); MAX_CUSTOM]);

impl Custom {
    pub const NONE: Custom = Custom([(0, 0); MAX_CUSTOM]);
    pub fn is_none(&self) -> bool {
        self.0[0].1 == 0
    }
    /// The non-zero (id, exponent) pairs.
    pub fn iter(&self) -> impl Iterator<Item = (u16, i8)> + '_ {
        self.0.iter().copied().filter(|p| p.1 != 0)
    }
    /// A single custom base unit.
    pub fn base(id: u16) -> Custom {
        let mut c = Custom::NONE;
        c.0[0] = (id, 1);
        c
    }
    fn from_map(m: BTreeMap<u16, i32>) -> Custom {
        let mut c = Custom::NONE;
        for (k, (id, e)) in m.into_iter().filter(|p| p.1 != 0).take(MAX_CUSTOM).enumerate() {
            c.0[k] = (id, e as i8);
        }
        c
    }
    fn combine(self, o: Custom, sign: i32) -> Custom {
        let mut m: BTreeMap<u16, i32> = BTreeMap::new();
        for (id, e) in self.iter() {
            *m.entry(id).or_default() += e as i32;
        }
        for (id, e) in o.iter() {
            *m.entry(id).or_default() += sign * e as i32;
        }
        Custom::from_map(m)
    }
    fn powi(self, n: i32) -> Custom {
        Custom::from_map(self.iter().map(|(id, e)| (id, e as i32 * n)).collect())
    }
}

/// Serialized by name, since ids are only valid within one process.
impl Serialize for Custom {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v: Vec<(String, i8)> = self.iter().map(|(id, e)| (custom_name(id), e)).collect();
        v.serialize(s)
    }
}
impl<'de> Deserialize<'de> for Custom {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v: Vec<(String, i8)> = Vec::deserialize(d)?;
        Ok(Custom::from_map(v.into_iter().map(|(n, e)| (custom_id(&n), e as i32)).collect()))
    }
}

/// Names by id, and ids by name.
type Interner = (Vec<String>, HashMap<String, u16>);

fn interner() -> &'static Mutex<Interner> {
    static I: OnceLock<Mutex<Interner>> = OnceLock::new();
    I.get_or_init(|| Mutex::new((vec![String::new()], HashMap::new())))
}

/// Process-wide id of a custom base unit (ids start at 1).
pub fn custom_id(name: &str) -> u16 {
    let mut g = interner().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&id) = g.1.get(name) {
        return id;
    }
    let id = g.0.len() as u16;
    g.0.push(name.to_string());
    g.1.insert(name.to_string(), id);
    id
}

/// Name of a custom base unit.
pub fn custom_name(id: u16) -> String {
    let g = interner().lock().unwrap_or_else(|e| e.into_inner());
    g.0.get(id as usize).cloned().unwrap_or_else(|| "?".into())
}

impl Dim {
    pub const NONE: Dim = Dim([0; 7], Custom::NONE);
    pub const MASS: Dim = Dim::new([1, 0, 0, 0, 0, 0, 0]);
    pub const LENGTH: Dim = Dim::new([0, 1, 0, 0, 0, 0, 0]);
    pub const TIME: Dim = Dim::new([0, 0, 1, 0, 0, 0, 0]);
    pub const TEMP: Dim = Dim::new([0, 0, 0, 1, 0, 0, 0]);
    pub const AMOUNT: Dim = Dim::new([0, 0, 0, 0, 1, 0, 0]);
    pub const PRESSURE: Dim = Dim::new([1, -1, -2, 0, 0, 0, 0]);
    pub const ENERGY: Dim = Dim::new([1, 2, -2, 0, 0, 0, 0]);
    pub const POWER: Dim = Dim::new([1, 2, -3, 0, 0, 0, 0]);
    pub const SPEC_ENERGY: Dim = Dim::new([0, 2, -2, 0, 0, 0, 0]);
    pub const SPEC_ENTROPY: Dim = Dim::new([0, 2, -2, -1, 0, 0, 0]);
    pub const DENSITY: Dim = Dim::new([1, -3, 0, 0, 0, 0, 0]);
    pub const SPEC_VOLUME: Dim = Dim::new([-1, 3, 0, 0, 0, 0, 0]);
    pub const VELOCITY: Dim = Dim::new([0, 1, -1, 0, 0, 0, 0]);
    pub const VISCOSITY: Dim = Dim::new([1, -1, -1, 0, 0, 0, 0]);
    pub const CONDUCTIVITY: Dim = Dim::new([1, 1, -3, -1, 0, 0, 0]);
    pub const MOLAR_MASS: Dim = Dim::new([1, 0, 0, 0, -1, 0, 0]);
    pub const SURFACE_TENSION: Dim = Dim::new([1, 0, -2, 0, 0, 0, 0]);
    pub const MASS_FLOW: Dim = Dim::new([1, 0, -1, 0, 0, 0, 0]);
    /// Energy per amount of substance (kJ/kmol).
    pub const MOLAR_ENERGY: Dim = Dim::new([1, 2, -2, 0, -1, 0, 0]);
    /// Entropy or heat capacity per amount of substance (kJ/kmol-K).
    pub const MOLAR_ENTROPY: Dim = Dim::new([1, 2, -2, -1, -1, 0, 0]);
    pub const MOLAR_FLOW: Dim = Dim::new([0, 0, -1, 0, 1, 0, 0]);
    /// Kinematic viscosity, thermal diffusivity (m^2/s).
    pub const DIFFUSIVITY: Dim = Dim::new([0, 2, -1, 0, 0, 0, 0]);
    /// Isothermal compressibility (1/Pa).
    pub const INV_PRESSURE: Dim = Dim::new([-1, 1, 2, 0, 0, 0, 0]);
    /// Volumetric expansion coefficient (1/K).
    pub const INV_TEMP: Dim = Dim::new([0, 0, 0, -1, 0, 0, 0]);

    /// A dimension of SI base exponents only.
    pub const fn new(si: [i8; 7]) -> Dim {
        Dim(si, Custom::NONE)
    }
    /// The dimension of one custom base unit.
    pub fn custom(name: &str) -> Dim {
        Dim([0; 7], Custom::base(custom_id(name)))
    }
    pub fn mul(self, o: Dim) -> Dim {
        let mut r = [0i8; 7];
        for i in 0..7 {
            r[i] = self.0[i] + o.0[i];
        }
        Dim(r, if self.1.is_none() && o.1.is_none() { Custom::NONE } else { self.1.combine(o.1, 1) })
    }
    pub fn div(self, o: Dim) -> Dim {
        let mut r = [0i8; 7];
        for i in 0..7 {
            r[i] = self.0[i] - o.0[i];
        }
        Dim(r, if self.1.is_none() && o.1.is_none() { Custom::NONE } else { self.1.combine(o.1, -1) })
    }
    pub fn powi(self, n: i32) -> Dim {
        let mut r = [0i8; 7];
        for i in 0..7 {
            r[i] = (self.0[i] as i32 * n) as i8;
        }
        Dim(r, if self.1.is_none() { Custom::NONE } else { self.1.powi(n) })
    }
    /// Square root of the dimension, if every exponent is even.
    pub fn half(self) -> Option<Dim> {
        let mut r = [0i8; 7];
        for i in 0..7 {
            if self.0[i] % 2 != 0 {
                return None;
            }
            r[i] = self.0[i] / 2;
        }
        let mut m = BTreeMap::new();
        for (id, e) in self.1.iter() {
            if e % 2 != 0 {
                return None;
            }
            m.insert(id, e as i32 / 2);
        }
        Some(Dim(r, Custom::from_map(m)))
    }
    pub fn is_none(self) -> bool {
        self == Dim::NONE
    }
    /// Has custom base units (`EUR`, `pax`, ...).
    pub fn has_custom(self) -> bool {
        !self.1.is_none()
    }
    /// The SI part of the dimension (custom base units dropped).
    pub fn si_part(self) -> Dim {
        Dim(self.0, Custom::NONE)
    }
    /// Human readable name of well-known dimensions.
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Dim::NONE => "dimensionless",
            Dim::MASS => "mass",
            Dim::LENGTH => "length",
            Dim::TIME => "time",
            Dim::TEMP => "temperature",
            Dim::PRESSURE => "pressure",
            Dim::ENERGY => "energy",
            Dim::POWER => "power",
            Dim::SPEC_ENERGY => "specific energy",
            Dim::SPEC_ENTROPY => "specific entropy / heat capacity",
            Dim::DENSITY => "density",
            Dim::SPEC_VOLUME => "specific volume",
            Dim::VELOCITY => "velocity",
            Dim::VISCOSITY => "dynamic viscosity",
            Dim::CONDUCTIVITY => "thermal conductivity",
            Dim::MOLAR_MASS => "molar mass",
            Dim::MASS_FLOW => "mass flow rate",
            Dim::AMOUNT => "amount of substance",
            Dim::MOLAR_ENERGY => "molar energy",
            Dim::MOLAR_ENTROPY => "molar entropy / heat capacity",
            Dim::MOLAR_FLOW => "molar flow rate",
            _ => return None,
        })
    }
}

impl fmt::Display for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_dim(f, self, "mol")
    }
}

/// Write a dimension as a product of base units, with `amount` as the unit
/// of amount of substance (`mol` or `kmol`).
fn write_dim(f: &mut impl fmt::Write, d: &Dim, amount: &str) -> fmt::Result {
    let sym: [&str; 7] = ["kg", "m", "s", "K", amount, "A", "cd"];
    let mut num = Vec::new();
    let mut den = Vec::new();
    for (id, e) in d.1.iter() {
        let n = custom_name(id);
        if e > 0 {
            num.push(if e == 1 { n } else { format!("{n}^{e}") });
        } else {
            den.push(if e == -1 { n } else { format!("{n}^{}", -e) });
        }
    }
    for i in 0..7 {
        let e = d.0[i];
        if e > 0 {
            num.push(if e == 1 { sym[i].to_string() } else { format!("{}^{}", sym[i], e) });
        } else if e < 0 {
            den.push(if e == -1 { sym[i].to_string() } else { format!("{}^{}", sym[i], -e) });
        }
    }
    let n = if num.is_empty() { "1".to_string() } else { num.join("*") };
    if den.is_empty() {
        write!(f, "{n}")
    } else {
        write!(f, "{n}/{}", den.join("*"))
    }
}

/// An affine unit: `si = value * factor + offset`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub symbol: String,
    pub factor: f64,
    pub offset: f64,
    pub dim: Dim,
}

impl Unit {
    pub fn si(dim: Dim) -> Unit {
        Unit { symbol: si_symbol(dim), factor: 1.0, offset: 0.0, dim }
    }
    pub fn none() -> Unit {
        Unit { symbol: "-".into(), factor: 1.0, offset: 0.0, dim: Dim::NONE }
    }
    #[inline]
    pub fn to_si(&self, v: f64) -> f64 {
        v * self.factor + self.offset
    }
    #[inline]
    pub fn from_si(&self, v: f64) -> f64 {
        (v - self.offset) / self.factor
    }
    /// Temperature-difference unit (`dK`, `deltaC`, ...): converts without
    /// the affine offset of absolute temperature scales.
    pub fn is_delta(&self) -> bool {
        self.dim == Dim::TEMP && is_delta_symbol(&self.symbol)
    }
    /// Convert a value expressed in `self` into `other` (same dimension).
    /// When either side is a temperature difference only the scale factors
    /// apply (5 dK is 5 K of difference in any absolute scale).
    pub fn convert(&self, v: f64, other: &Unit) -> f64 {
        if self.is_delta() || other.is_delta() {
            return v * self.factor / other.factor;
        }
        other.from_si(self.to_si(v))
    }
}

pub fn si_symbol(dim: Dim) -> String {
    match dim {
        Dim::NONE => "-".into(),
        Dim::TEMP => "K".into(),
        Dim::PRESSURE => "Pa".into(),
        Dim::ENERGY => "J".into(),
        Dim::POWER => "W".into(),
        Dim::SPEC_ENERGY => "J/kg".into(),
        Dim::SPEC_ENTROPY => "J/kg-K".into(),
        Dim::DENSITY => "kg/m^3".into(),
        Dim::SPEC_VOLUME => "m^3/kg".into(),
        Dim::VELOCITY => "m/s".into(),
        Dim::VISCOSITY => "Pa-s".into(),
        Dim::CONDUCTIVITY => "W/m-K".into(),
        Dim::MOLAR_MASS => "kg/mol".into(),
        Dim::MASS_FLOW => "kg/s".into(),
        Dim::AMOUNT => "mol".into(),
        Dim::MOLAR_ENERGY => "J/mol".into(),
        Dim::MOLAR_ENTROPY => "J/mol-K".into(),
        Dim::MOLAR_FLOW => "mol/s".into(),
        d => d.to_string(),
    }
}

/// Names of the temperature-difference units (no offset): a kelvin or
/// degree Celsius of difference, and a rankine or degree Fahrenheit of
/// difference (5/9 K).
const DELTA_TEMP_K: &[&str] = &["dk", "deltak", "deltac", "dc"];
const DELTA_TEMP_R: &[&str] = &["dr", "deltar", "deltaf", "df"];

/// Whether a unit symbol names a temperature difference (`dK`, `dC`, `dF`,
/// `dR`, `deltaC`, ...).
pub fn is_delta_symbol(s: &str) -> bool {
    let k = s.trim().to_lowercase();
    DELTA_TEMP_K.contains(&k.as_str()) || DELTA_TEMP_R.contains(&k.as_str())
}

/// The temperature-difference unit with the degree size of an absolute
/// temperature unit: `C` gives `dC`, `F` gives `dF`; a difference unit is
/// returned as it is, and anything else gives `None`.
pub fn delta_of(symbol: &str) -> Option<&'static str> {
    match symbol.trim().to_lowercase().as_str() {
        "k" | "kelvin" | "dk" | "deltak" => Some("dK"),
        "c" | "degc" | "°c" | "ºc" | "celsius" | "dc" | "deltac" => Some("dC"),
        "f" | "degf" | "°f" | "ºf" | "fahrenheit" | "df" | "deltaf" => Some("dF"),
        "r" | "degr" | "rankine" | "dr" | "deltar" => Some("dR"),
        _ => None,
    }
}

struct Atom {
    factor: f64,
    offset: f64,
    dim: Dim,
}

fn atoms() -> &'static HashMap<&'static str, (f64, f64, Dim)> {
    static T: OnceLock<HashMap<&'static str, (f64, f64, Dim)>> = OnceLock::new();
    T.get_or_init(|| {
        use Dim as D;
        let force = Dim::new([1, 1, -2, 0, 0, 0, 0]);
        let vol = Dim::new([0, 3, 0, 0, 0, 0, 0]);
        let area = Dim::new([0, 2, 0, 0, 0, 0, 0]);
        let freq = Dim::new([0, 0, -1, 0, 0, 0, 0]);
        let current = Dim::new([0, 0, 0, 0, 0, 1, 0]);
        let mut m: HashMap<&'static str, (f64, f64, Dim)> = HashMap::new();
        let mut add = |names: &[&'static str], f: f64, o: f64, d: Dim| {
            for n in names {
                m.insert(*n, (f, o, d));
            }
        };
        add(&["-", "", "1"], 1.0, 0.0, D::NONE);
        add(&["%"], 0.01, 0.0, D::NONE);
        add(&["rad"], 1.0, 0.0, D::NONE);
        add(&["deg", "degree", "degrees"], std::f64::consts::PI / 180.0, 0.0, D::NONE);
        // mass
        add(&["kg"], 1.0, 0.0, D::MASS);
        add(&["g"], 1e-3, 0.0, D::MASS);
        add(&["mg"], 1e-6, 0.0, D::MASS);
        add(&["t", "tonne", "ton"], 1e3, 0.0, D::MASS);
        add(&["lbm", "lb"], 0.45359237, 0.0, D::MASS);
        // length
        add(&["m"], 1.0, 0.0, D::LENGTH);
        add(&["km"], 1e3, 0.0, D::LENGTH);
        add(&["cm"], 1e-2, 0.0, D::LENGTH);
        add(&["mm"], 1e-3, 0.0, D::LENGTH);
        add(&["um", "µm", "micron"], 1e-6, 0.0, D::LENGTH);
        add(&["in", "inch"], 0.0254, 0.0, D::LENGTH);
        add(&["ft"], 0.3048, 0.0, D::LENGTH);
        add(&["mi", "mile"], 1609.344, 0.0, D::LENGTH);
        // time
        add(&["s", "sec"], 1.0, 0.0, D::TIME);
        add(&["ms"], 1e-3, 0.0, D::TIME);
        add(&["min"], 60.0, 0.0, D::TIME);
        add(&["h", "hr", "hour"], 3600.0, 0.0, D::TIME);
        add(&["day", "d"], 86400.0, 0.0, D::TIME);
        add(&["yr", "year"], 365.0 * 86400.0, 0.0, D::TIME);
        // temperature (absolute)
        add(&["k", "kelvin"], 1.0, 0.0, D::TEMP);
        add(&["c", "degc", "°c", "ºc", "celsius"], 1.0, 273.15, D::TEMP);
        add(&["f", "degf", "°f", "ºf", "fahrenheit"], 5.0 / 9.0, 459.67 * 5.0 / 9.0, D::TEMP);
        add(&["r", "degr", "rankine"], 5.0 / 9.0, 0.0, D::TEMP);
        add(DELTA_TEMP_K, 1.0, 0.0, D::TEMP);
        add(DELTA_TEMP_R, 5.0 / 9.0, 0.0, D::TEMP);
        // amount
        add(&["mol"], 1.0, 0.0, D::AMOUNT);
        add(&["kmol"], 1e3, 0.0, D::AMOUNT);
        add(&["lbmol"], 453.59237, 0.0, D::AMOUNT);
        add(&["a", "amp"], 1.0, 0.0, current);
        // pressure
        add(&["pa"], 1.0, 0.0, D::PRESSURE);
        add(&["kpa"], 1e3, 0.0, D::PRESSURE);
        add(&["mpa"], 1e6, 0.0, D::PRESSURE);
        add(&["gpa"], 1e9, 0.0, D::PRESSURE);
        add(&["bar", "bara"], 1e5, 0.0, D::PRESSURE);
        add(&["mbar"], 1e2, 0.0, D::PRESSURE);
        add(&["atm"], 101325.0, 0.0, D::PRESSURE);
        add(&["psi", "psia"], 6894.757293168361, 0.0, D::PRESSURE);
        add(&["mmhg", "torr"], 133.322387415, 0.0, D::PRESSURE);
        // energy
        add(&["j"], 1.0, 0.0, D::ENERGY);
        add(&["kj"], 1e3, 0.0, D::ENERGY);
        add(&["mj"], 1e6, 0.0, D::ENERGY);
        add(&["gj"], 1e9, 0.0, D::ENERGY);
        add(&["wh"], 3600.0, 0.0, D::ENERGY);
        add(&["kwh"], 3.6e6, 0.0, D::ENERGY);
        add(&["mwh"], 3.6e9, 0.0, D::ENERGY);
        add(&["gwh"], 3.6e12, 0.0, D::ENERGY);
        add(&["cal"], 4.184, 0.0, D::ENERGY);
        add(&["kcal"], 4184.0, 0.0, D::ENERGY);
        add(&["btu"], 1055.05585262, 0.0, D::ENERGY);
        add(&["therm"], 1.05505585262e8, 0.0, D::ENERGY);
        // power
        add(&["w"], 1.0, 0.0, D::POWER);
        add(&["kw"], 1e3, 0.0, D::POWER);
        add(&["mw"], 1e6, 0.0, D::POWER);
        add(&["gw"], 1e9, 0.0, D::POWER);
        add(&["hp"], 745.69987158227022, 0.0, D::POWER);
        // force
        add(&["n"], 1.0, 0.0, force);
        add(&["kn"], 1e3, 0.0, force);
        add(&["lbf"], 4.4482216152605, 0.0, force);
        // volume / area
        add(&["l", "liter", "litre"], 1e-3, 0.0, vol);
        add(&["ml"], 1e-6, 0.0, vol);
        add(&["gal"], 3.785411784e-3, 0.0, vol);
        add(&["ha"], 1e4, 0.0, area);
        add(&["hz"], 1.0, 0.0, freq);
        add(&["rpm"], 1.0 / 60.0, 0.0, freq);
        m
    })
}

fn lookup_atom(name: &str) -> Option<Atom> {
    let key = name.to_lowercase();
    // A few case-sensitive collisions: "mW" vs "MW", "mPa" etc. We follow
    // engineering habit: MW/MPa/MJ are mega (lower-case milli is rare).
    if let Some(&(f, o, d)) = atoms().get(key.as_str()) {
        return Some(Atom { factor: f, offset: o, dim: d });
    }
    if let Some(a) = prefixed_builtin(name) {
        return Some(a);
    }
    // trailing digit exponent: m3, m2, s2
    let ndig = name.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if ndig > 0 && ndig < name.len() {
        let base = &name[..name.len() - ndig];
        let e: i32 = name[name.len() - ndig..].parse().ok()?;
        let a = lookup_atom(base)?;
        return Some(Atom { factor: a.factor.powi(e), offset: 0.0, dim: a.dim.powi(e) });
    }
    None
}

/// SI prefixes (case-sensitive), longest first so that `da` wins over `d`.
const PREFIXES: &[(&str, f64)] = &[
    ("da", 1e1),
    ("Q", 1e30),
    ("R", 1e27),
    ("Y", 1e24),
    ("Z", 1e21),
    ("E", 1e18),
    ("P", 1e15),
    ("T", 1e12),
    ("G", 1e9),
    ("M", 1e6),
    ("k", 1e3),
    ("h", 1e2),
    ("d", 1e-1),
    ("c", 1e-2),
    ("m", 1e-3),
    ("µ", 1e-6),
    ("μ", 1e-6),
    ("u", 1e-6),
    ("n", 1e-9),
    ("p", 1e-12),
    ("f", 1e-15),
    ("a", 1e-18),
    ("z", 1e-21),
    ("y", 1e-24),
    ("r", 1e-27),
    ("q", 1e-30),
];

/// A prefixed built-in unit that is not in the table: `Mt`, `kt`, `hPa`,
/// `kbar`, `nm`, `mA`. Restricted to avoid surprising readings of short
/// tokens (`ct` is not centi-tonne, `PS` not peta-second): temperatures and
/// dimensionless units take no prefix, and a one-letter base only takes the
/// common prefixes.
fn prefixed_builtin(name: &str) -> Option<Atom> {
    const MULT: &[&str] = &["k", "M", "G", "T"];
    const SUB: &[&str] = &["m", "µ", "μ", "u", "n", "p", "c", "d"];
    for &(p, f) in PREFIXES {
        let Some(rest) = name.strip_prefix(p) else { continue };
        if rest.is_empty() || rest.ends_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let r = rest.to_lowercase();
        let ok = if p == "h" {
            r == "pa" || r == "l"
        } else if MULT.contains(&p) {
            r.chars().count() >= 2 || ["t", "g", "m", "s", "l", "j", "w", "n", "a"].contains(&r.as_str())
        } else if SUB.contains(&p) {
            r.chars().count() >= 2 || ["m", "s", "g", "l"].contains(&r.as_str()) || (r == "a" && ["m", "µ", "μ", "u", "n"].contains(&p))
        } else {
            matches!(p, "P" | "E") && r.chars().count() >= 2
        };
        if !ok {
            continue;
        }
        if let Some(&(af, ao, ad)) = atoms().get(r.as_str()) {
            if ao == 0.0 && !ad.is_none() && ad != Dim::TEMP {
                return Some(Atom { factor: af * f, offset: 0.0, dim: ad });
            }
        }
    }
    None
}

// ------------------------------------------------------------------ custom units

/// The custom units of a model: every unit token of the script that is not
/// a built-in unit, and the tokens declared with `$CustomUnits` (which take
/// precedence over built-in units of the same name).
///
/// It decides how a custom token is read: `MEUR` is 1e6 `EUR` when `EUR` (or
/// another prefixed form such as `kEUR`) is also a token of the model, and a
/// base unit of its own otherwise (so `pax` is never pico-`ax` unless `ax` is
/// used too). Tokens are case-sensitive.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnitCtx {
    /// Custom tokens written in the script (with their prefixes).
    pub tokens: BTreeSet<String>,
    /// Tokens declared with `$CustomUnits`.
    pub declared: BTreeSet<String>,
}

thread_local! {
    static CTX: RefCell<Option<Arc<UnitCtx>>> = const { RefCell::new(None) };
}

/// Run `f` with the custom units of a model in effect for [`parse_unit`] on
/// this thread.
pub fn with_ctx<R>(ctx: &Arc<UnitCtx>, f: impl FnOnce() -> R) -> R {
    let _g = enter_ctx(ctx);
    f()
}

/// Put the custom units of a model in effect on this thread until the
/// returned guard is dropped.
pub fn enter_ctx(ctx: &Arc<UnitCtx>) -> CtxGuard {
    CtxGuard(CTX.with(|c| c.borrow_mut().replace(ctx.clone())))
}

/// Restores the previous custom units when dropped (see [`enter_ctx`]).
pub struct CtxGuard(Option<Arc<UnitCtx>>);

impl Drop for CtxGuard {
    fn drop(&mut self) {
        let prev = self.0.take();
        CTX.with(|c| *c.borrow_mut() = prev);
    }
}

/// Set the custom units in effect on this thread (the app's UI thread
/// follows the model on screen).
pub fn set_ctx(ctx: Option<Arc<UnitCtx>>) {
    CTX.with(|c| *c.borrow_mut() = ctx);
}

/// The custom units in effect on this thread.
pub fn current_ctx() -> Option<Arc<UnitCtx>> {
    CTX.with(|c| c.borrow().clone())
}

/// Could `t` name a custom unit? It must start with a letter, `_` or a
/// currency sign (not a digit: `1000` is no unit).
pub fn is_custom_token(t: &str) -> bool {
    t.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || "$€£¥₹".contains(c)) && !t.contains(['=', ',', ';', '[', ']', '{', '}', '"', '\'', '(', ')'])
}

/// (factor, root) of a custom token: `MEUR` → (1e6, `EUR`) when `EUR` is a
/// token of the model. `strict`: unknown tokens are an error instead of a
/// new base unit.
fn resolve_custom(t: &str, ctx: Option<&UnitCtx>, strict: bool) -> Result<(f64, String), String> {
    let Some(c) = ctx else {
        return if strict { Err(format!("unknown unit '{t}'")) } else { Ok((1.0, t.to_string())) };
    };
    // `rest` is a base unit when it is written itself, or when another
    // token is a prefixed form of it too (`kEUR` and `MEUR` share `EUR`)
    let known = |s: &str| c.tokens.contains(s) || c.declared.contains(s) || c.tokens.iter().any(|q| q != t && PREFIXES.iter().any(|(p, _)| q.strip_prefix(p) == Some(s)));
    for &(p, f) in PREFIXES {
        if let Some(rest) = t.strip_prefix(p) {
            if !rest.is_empty() && known(rest) {
                let (g, root) = resolve_custom(rest, ctx, strict)?;
                return Ok((f * g, root));
            }
        }
    }
    if known(t) || !strict {
        Ok((1.0, t.to_string()))
    } else {
        Err(format!("unknown unit '{t}'"))
    }
}

/// How one factor of a unit expression is read.
enum Token {
    Builtin(Atom),
    Custom { factor: f64, root: String },
}

fn classify(base: &str, ctx: Option<&UnitCtx>, strict: bool) -> Result<Token, String> {
    let declared = ctx.is_some_and(|c| c.declared.contains(base));
    if !declared {
        if let Some(a) = lookup_atom(base) {
            return Ok(Token::Builtin(a));
        }
    }
    if !is_custom_token(base) {
        return Err(format!("unknown unit '{base}'"));
    }
    let (factor, root) = resolve_custom(base, ctx, strict)?;
    Ok(Token::Custom { factor, root })
}

/// Unit symbols that may be written together with others (`kgK`, `m2K`,
/// `Nm`), spelled exactly so. Other tokens that are not built-in units are
/// custom units (`ct`, `pax`, `tCO2`), so the list is kept to common symbols.
const JOINABLE: &[&str] = &[
    "kg", "g", "t", "mol", "kmol", "m", "cm", "mm", "km", "s", "min", "h", "K", "C", "R", "F", "J", "kJ", "MJ", "W", "kW", "MW", "N", "kN", "Pa", "kPa", "MPa", "bar", "L", "lbm",
    "lbf", "ft", "in", "Btu",
];

/// A piece of a joined token: a [`JOINABLE`] symbol, maybe with a power
/// (`m2`).
fn joinable(piece: &str) -> Option<Atom> {
    let base = piece.trim_end_matches(|c: char| c.is_ascii_digit());
    if JOINABLE.contains(&base) {
        lookup_atom(piece)
    } else {
        None
    }
}

/// Pieces of a token made of unit names written together (`kgK` → `kg`,
/// `K`; `m2K` → `m2`, `K`), when the token is not a unit itself: the split
/// with the fewest pieces, and of those the one with the longest first
/// piece. Each piece is a common symbol ([`JOINABLE`], case-sensitive) and
/// no two pieces have the same dimension, so `kgg` stays a typo of `kg`.
/// `None` for a unit name or a token that does not split.
pub fn split_joined(tok: &str) -> Option<Vec<&str>> {
    if tok.is_empty() || lookup_atom(tok).is_some() {
        return None;
    }
    let cuts: Vec<usize> = tok.char_indices().map(|(i, _)| i).chain(std::iter::once(tok.len())).collect();
    let n = cuts.len() - 1;
    // best[i]: fewest pieces for tok[cuts[i]..], with the next cut index
    let mut best: Vec<Option<(usize, usize)>> = vec![None; n + 1];
    best[n] = Some((0, n));
    for i in (0..n).rev() {
        // longest piece first, so that ties keep the longest first piece
        for j in (i + 1..=n).rev() {
            let piece = &tok[cuts[i]..cuts[j]];
            if let (Some((k, _)), true) = (best[j], joinable(piece).is_some()) {
                if best[i].is_none_or(|(b, _)| k + 1 < b) {
                    best[i] = Some((k + 1, j));
                }
            }
        }
    }
    let (count, _) = best[0]?;
    if count < 2 {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let j = best[i]?.1;
        out.push(&tok[cuts[i]..cuts[j]]);
        i = j;
    }
    let dims: Vec<Dim> = out.iter().map(|p| joinable(p).map(|a| a.dim.si_part())).collect::<Option<_>>()?;
    if dims.iter().enumerate().any(|(i, d)| dims[..i].contains(d)) {
        return None;
    }
    Some(out)
}

/// A factor of a unit expression written with a small `m` that is read as
/// mega: (as written, unit read, unit without prefix). `mPa` in `mPa-s` is
/// milli (see [`parse_unit`]) and is not reported.
pub fn read_as_mega(text: &str) -> Option<(&'static str, &'static str, &'static str)> {
    const T: &[(&str, &str, &str)] = &[("mPa", "MPa", "Pa"), ("mW", "MW", "W"), ("mJ", "MJ", "J"), ("mWh", "MWh", "Wh")];
    let ctx = current_ctx();
    let fs = factors(text, ctx.as_deref().map(|c| &c.declared)).ok()?;
    if is_viscosity_mpa(&fs) {
        return None;
    }
    let hit = T.iter().find(|(w, ..)| fs.iter().any(|(b, _)| b == w) && !ctx.as_deref().is_some_and(|c| c.declared.contains(*w)))?;
    Some(*hit)
}

/// `mPa-s`, the millipascal second: both factors to the first power.
fn is_viscosity_mpa(fs: &[(String, i32)]) -> bool {
    fs.iter().any(|(b, e)| b == "mPa" && *e == 1) && fs.iter().any(|(b, e)| b == "s" && *e == 1)
}

/// Powers written after the unit without `^`, as in ISO 80000-1 text without
/// superscripts: `kJ kg-1 K-1` → `kJ kg^-1 K^-1`. A `-` after a letter and
/// before a whole number is the sign of a power, as no unit is a number.
fn signed_powers(t: &str) -> String {
    let c: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len() + 4);
    for i in 0..c.len() {
        if c[i] == '-' && i > 0 && c[i - 1].is_alphabetic() {
            let n = c[i + 1..].iter().take_while(|d| d.is_ascii_digit()).count();
            if n > 0 && c.get(i + 1 + n).is_none_or(|d| !d.is_alphanumeric() && !matches!(d, '.' | '^' | '_')) {
                out.push('^');
            }
        }
        out.push(c[i]);
    }
    out
}

/// Split a unit expression into (factor text, exponent) pairs, the exponent
/// negative in the denominator. `**` is a power, as `^`; unit names written
/// together that are not a `declared` custom unit are split ([`split_joined`]).
fn factors(text: &str, declared: Option<&BTreeSet<String>>) -> Result<Vec<(String, i32)>, String> {
    let t = text.trim();
    // protect negative exponents (m^-1) from the '-' factor separator
    let cleaned: String = signed_powers(t).replace("**", "^").replace("^-", "^~").chars().filter(|c| *c != '(' && *c != ')').collect();
    let mut parts = cleaned.splitn(2, '/');
    let num = parts.next().unwrap_or("");
    let den = parts.next().unwrap_or("");
    let mut out = Vec::new();
    for (s, sign) in [(num, 1), (den, -1)] {
        for f in s.split(|c: char| c == '-' || c == '*' || c == '·' || c == ' ' || c == '/' || c == '.') {
            let f = f.trim();
            if f.is_empty() || f == "1" {
                continue;
            }
            let (base, exp) = match f.split_once('^') {
                Some((b, e)) => (b, e.replace('~', "-").parse::<i32>().map_err(|_| format!("bad exponent in '{f}'"))?),
                None => (f, 1),
            };
            // unit names written together (kJ/kgK): each is a factor, the
            // exponent goes with the last one; a declared custom unit is
            // never split
            let pieces = match split_joined(base) {
                Some(ps) if !declared.is_some_and(|d| d.contains(base)) => ps,
                _ => vec![base],
            };
            let last = pieces.len() - 1;
            for (k, p) in pieces.into_iter().enumerate() {
                let e = if k == last { exp } else { 1 };
                out.push((p.to_string(), e * sign));
            }
        }
    }
    Ok(out)
}

/// The custom tokens of a unit expression as written (`MEUR/yr` → `MEUR`),
/// given the `$CustomUnits` declarations.
pub fn custom_tokens(text: &str, declared: &BTreeSet<String>) -> Vec<String> {
    let Ok(fs) = factors(text, Some(declared)) else { return Vec::new() };
    fs.into_iter().map(|(b, _)| b).filter(|b| declared.contains(b) || (lookup_atom(b).is_none() && is_custom_token(b))).collect()
}

/// Parse a unit expression such as `kJ/kg-K`, `kJ/(kg*K)`, `m^3/kg`, `W/m^2-K`
/// (`**` is a power too, as in Python: `m**3/kg`; `kJ/kgK` is `kJ/(kg K)`).
/// EES convention: everything after the first `/` is in the denominator and
/// `-`, `*`, `·` or blanks separate factors.
///
/// Tokens that are not built-in units are custom units (`EUR/yr`,
/// `MEUR/yr`, `kg-CO2/MWh`), read with the custom units in effect on this
/// thread (see [`UnitCtx`]).
pub fn parse_unit(text: &str) -> Result<Unit, String> {
    parse_with(text, false)
}

/// [`parse_unit`], but a custom token must be one of the model's (directly
/// or with a prefix): used where any text could be a unit, such as comments.
pub fn parse_unit_known(text: &str) -> Result<Unit, String> {
    parse_with(text, true)
}

fn parse_with(text: &str, strict: bool) -> Result<Unit, String> {
    let t = text.trim();
    if t.is_empty() || t == "-" {
        return Ok(Unit::none());
    }
    let ctx = current_ctx();
    let mut factor = 1.0;
    let mut dim = Dim::NONE;
    let mut nfactors = 0;
    let mut single: Option<f64> = None;
    let fs = factors(t, ctx.as_deref().map(|c| &c.declared))?;
    // `mPa-s` is the usual unit of viscosity, the millipascal second: the
    // capital P after a small m can only be milli there (no fluid is
    // measured in MPa·s). `mPa` alone is read as MPa, as units ignore case.
    if is_viscosity_mpa(&fs) {
        factor = 1e-9;
    }
    for (base, exp) in fs {
        let (f, o, d) = match classify(&base, ctx.as_deref(), strict)? {
            Token::Builtin(a) => (a.factor, a.offset, a.dim),
            Token::Custom { factor, root } => (factor, 0.0, Dim::custom(&root)),
        };
        nfactors += 1;
        factor *= f.powi(exp);
        dim = dim.mul(d.powi(exp));
        single = if nfactors == 1 && exp == 1 { Some(o) } else { None };
    }
    // Affine offset only applies to a lone absolute temperature unit.
    let offset = match (single, nfactors) {
        (Some(o), 1) => o,
        _ => 0.0,
    };
    Ok(Unit { symbol: t.to_string(), factor, offset, dim })
}

/// A built-in unit close to an unknown token (one edit away, ignoring case),
/// to suggest when a typo may have made a custom unit: `kgg` → `kg`.
pub fn suggest_builtin(token: &str) -> Option<String> {
    let t = token.to_lowercase();
    let tc: Vec<char> = t.chars().collect();
    if tc.len() < 2 {
        return None;
    }
    let mut best: Option<&str> = None;
    for k in atoms().keys() {
        let kc: Vec<char> = k.chars().collect();
        if kc.len() < 2 || !kc.iter().all(|c| c.is_alphabetic()) {
            continue;
        }
        if edit_distance(&tc, &kc) <= 1 && best.is_none_or(|b| k.len() > b.len() || (k.len() == b.len() && *k < b)) {
            best = Some(k);
        }
    }
    best.map(pretty_builtin)
}

/// Usual spelling of a built-in unit key (`kpa` → `kPa`).
fn pretty_builtin(k: &str) -> String {
    const P: &[&str] =
        &["kPa", "MPa", "GPa", "Pa", "kJ", "MJ", "GJ", "J", "kW", "MW", "GW", "W", "Wh", "kWh", "MWh", "GWh", "kN", "N", "K", "C", "F", "R", "Btu", "L", "mL", "Hz", "lbmol"];
    P.iter().find(|p| p.to_lowercase() == k).map(|p| p.to_string()).unwrap_or_else(|| k.to_string())
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + (ca != cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

// ------------------------------------------------------------------ unit systems

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TempUnit {
    K,
    C,
    F,
    R,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PressUnit {
    Pa,
    KPa,
    Bar,
    MPa,
    Atm,
    Psia,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnergyUnit {
    J,
    KJ,
    Btu,
}

/// The unit system in which a model's equations are written and evaluated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitSystem {
    pub name: String,
    pub temperature: TempUnit,
    pub pressure: PressUnit,
    pub energy: EnergyUnit,
    /// Trigonometric functions take degrees instead of radians.
    pub degrees: bool,
    /// EES `$UnitSystem MOLAR`: the property functions give h, u, s, cp, cv,
    /// v and rho per kmol (per lbmol) instead of per kg (per lbm).
    pub molar: bool,
}

impl Default for UnitSystem {
    fn default() -> Self {
        UnitSystem::si()
    }
}

impl UnitSystem {
    /// Pure SI: K, Pa, J.
    pub fn si() -> Self {
        UnitSystem { name: "SI".into(), temperature: TempUnit::K, pressure: PressUnit::Pa, energy: EnergyUnit::J, degrees: false, molar: false }
    }
    /// Engineering: °C, bar, kJ (kJ/kg, kW, kJ/kg-K).
    pub fn engineering() -> Self {
        UnitSystem { name: "Engineering (C, bar, kJ)".into(), temperature: TempUnit::C, pressure: PressUnit::Bar, energy: EnergyUnit::KJ, degrees: false, molar: false }
    }
    /// SI with kPa and kJ: K, kPa, kJ.
    pub fn si_kpa() -> Self {
        UnitSystem { name: "SI kPa (K, kPa, kJ)".into(), temperature: TempUnit::K, pressure: PressUnit::KPa, energy: EnergyUnit::KJ, degrees: false, molar: false }
    }
    /// Imperial / English engineering: °F, psia, Btu (Btu/lbm, Btu/lbm-R).
    pub fn imperial() -> Self {
        UnitSystem { name: "Imperial (F, psia, Btu)".into(), temperature: TempUnit::F, pressure: PressUnit::Psia, energy: EnergyUnit::Btu, degrees: false, molar: false }
    }
    pub fn presets() -> Vec<UnitSystem> {
        vec![Self::engineering(), Self::si(), Self::si_kpa(), Self::imperial()]
    }

    /// Parse a `$UnitSystem` directive argument, e.g. `SI C bar kJ`.
    pub fn from_directive(args: &str) -> Result<UnitSystem, String> {
        let mut us = UnitSystem::si();
        us.name = format!("Custom ({})", args.trim());
        for w in args.split(|c: char| c.is_whitespace() || c == ',') {
            match w.to_lowercase().as_str() {
                "" | "si" => {}
                "mass" => us.molar = false,
                "molar" => us.molar = true,
                "eng" | "engineering" => us = UnitSystem { molar: us.molar, ..UnitSystem::engineering() },
                "imperial" | "english" | "eng_us" => us = UnitSystem { molar: us.molar, ..UnitSystem::imperial() },
                "c" => us.temperature = TempUnit::C,
                "k" => us.temperature = TempUnit::K,
                "f" => us.temperature = TempUnit::F,
                "r" => us.temperature = TempUnit::R,
                "pa" => us.pressure = PressUnit::Pa,
                "kpa" => us.pressure = PressUnit::KPa,
                "bar" => us.pressure = PressUnit::Bar,
                "mpa" => us.pressure = PressUnit::MPa,
                "atm" => us.pressure = PressUnit::Atm,
                "psia" | "psi" => us.pressure = PressUnit::Psia,
                "j" => us.energy = EnergyUnit::J,
                "kj" => us.energy = EnergyUnit::KJ,
                "btu" => us.energy = EnergyUnit::Btu,
                "deg" => us.degrees = true,
                "rad" => us.degrees = false,
                other => return Err(format!("unknown $UnitSystem option '{other}'")),
            }
        }
        Ok(us)
    }

    /// Model unit of a dimension with custom base units: each custom base
    /// unit without prefix (`EUR`) times the model unit of the SI part. A
    /// purely inverse SI part takes the inverse of its model unit, so that
    /// `EUR/kWh` is held in EUR/kJ in a kJ system and `c*E` is in EUR.
    fn custom_unit_for(&self, dim: Dim) -> Unit {
        let p = dim.si_part();
        let split = |s: &str| match s.split_once('/') {
            Some((n, d)) => (n.trim().to_string(), d.trim().to_string()),
            None => (s.trim().to_string(), String::new()),
        };
        let inverse = !p.is_none() && p.name().is_none() && (p.powi(-1).name().is_some() || p.0.iter().all(|e| *e <= 0));
        let (pn, pd, pf) = if p.is_none() {
            (String::new(), String::new(), 1.0)
        } else if inverse {
            let u = self.unit_for(p.powi(-1));
            let (n, d) = split(&u.symbol);
            (d, n, 1.0 / u.factor)
        } else {
            let u = self.unit_for(p);
            let (n, d) = split(&u.symbol);
            (n, d, u.factor)
        };
        let mut num = Vec::new();
        let mut den = Vec::new();
        for (id, e) in dim.1.iter() {
            let n = custom_name(id);
            match e {
                1 => num.push(n),
                -1 => den.push(n),
                e if e > 0 => num.push(format!("{n}^{e}")),
                e => den.push(format!("{n}^{}", -e)),
            }
        }
        if !pn.is_empty() && pn != "1" && pn != "-" {
            num.push(pn);
        }
        if !pd.is_empty() {
            den.insert(0, pd);
        }
        let n = if num.is_empty() { "1".to_string() } else { num.join("-") };
        let symbol = if den.is_empty() { n } else { format!("{n}/{}", den.join("-")) };
        Unit { symbol, factor: pf, offset: 0.0, dim }
    }

    fn temp_unit(&self) -> Unit {
        let s = match self.temperature {
            TempUnit::K => "K",
            TempUnit::C => "C",
            TempUnit::F => "F",
            TempUnit::R => "R",
        };
        parse_unit(s).unwrap()
    }
    fn press_unit(&self) -> Unit {
        let s = match self.pressure {
            PressUnit::Pa => "Pa",
            PressUnit::KPa => "kPa",
            PressUnit::Bar => "bar",
            PressUnit::MPa => "MPa",
            PressUnit::Atm => "atm",
            PressUnit::Psia => "psia",
        };
        parse_unit(s).unwrap()
    }

    /// Unit of an angle: radians, or degrees in the `deg` angle mode; `None`
    /// for a unit that is not an angle.
    pub fn angle_unit(&self, u: &Unit) -> Option<Unit> {
        let is_angle = u.dim.is_none() && matches!(u.symbol.trim().to_lowercase().as_str(), "deg" | "degree" | "degrees" | "rad");
        is_angle.then(|| Unit { symbol: if self.degrees { "deg" } else { "rad" }.into(), factor: if self.degrees { std::f64::consts::PI / 180.0 } else { 1.0 }, ..Unit::none() })
    }

    /// The unit in which quantities of dimension `dim` are expressed in this
    /// system (used for literals, property calls and default display).
    pub fn unit_for(&self, dim: Dim) -> Unit {
        if dim.has_custom() {
            return self.custom_unit_for(dim);
        }
        if dim == Dim::TEMP {
            return self.temp_unit();
        }
        if dim == Dim::PRESSURE {
            return self.press_unit();
        }
        if dim == Dim::INV_PRESSURE {
            // per model pressure unit: 1/bar, 1/kPa, 1/psia
            let p = self.press_unit();
            return Unit { symbol: format!("1/{}", p.symbol.trim()), factor: 1.0 / p.factor, offset: 0.0, dim };
        }
        if dim == Dim::INV_TEMP {
            // a degree C is a kelvin, a degree F a rankine
            return match self.temperature {
                TempUnit::F | TempUnit::R => Unit { symbol: "1/R".into(), factor: 1.8, offset: 0.0, dim },
                _ => Unit { symbol: "1/K".into(), factor: 1.0, offset: 0.0, dim },
            };
        }
        let imperial = self.energy == EnergyUnit::Btu;
        if imperial {
            // English engineering: lbm, ft, s, R, Btu
            return match dim {
                Dim::SPEC_ENERGY => parse_unit("Btu/lbm").unwrap(),
                Dim::SPEC_ENTROPY => parse_unit("Btu/lbm-R").unwrap(),
                Dim::ENERGY => parse_unit("Btu").unwrap(),
                Dim::POWER => parse_unit("Btu/s").unwrap(),
                Dim::DENSITY => parse_unit("lbm/ft^3").unwrap(),
                Dim::SPEC_VOLUME => parse_unit("ft^3/lbm").unwrap(),
                Dim::MASS => parse_unit("lbm").unwrap(),
                Dim::MASS_FLOW => parse_unit("lbm/s").unwrap(),
                Dim::VELOCITY => parse_unit("ft/s").unwrap(),
                Dim::LENGTH => parse_unit("ft").unwrap(),
                Dim::CONDUCTIVITY => parse_unit("Btu/hr-ft-R").unwrap(),
                Dim::MOLAR_MASS => parse_unit("lbm/lbmol").unwrap(),
                Dim::VISCOSITY => parse_unit("lbm/ft-s").unwrap(),
                Dim::DIFFUSIVITY => parse_unit("ft^2/s").unwrap(),
                Dim::AMOUNT => parse_unit("lbmol").unwrap(),
                Dim::MOLAR_ENERGY => parse_unit("Btu/lbmol").unwrap(),
                Dim::MOLAR_ENTROPY => parse_unit("Btu/lbmol-R").unwrap(),
                Dim::MOLAR_FLOW => parse_unit("lbmol/s").unwrap(),
                d => Unit::si(d),
            };
        }
        let mut u = Unit::si(dim);
        let kj = self.energy == EnergyUnit::KJ;
        // energy-like dimensions (contain L^2 T^-2) scale with kJ
        if kj && dim.0[1] == 2 && dim.0[2] <= -2 {
            u.factor = 1e3;
            u.symbol = match dim {
                Dim::SPEC_ENERGY => "kJ/kg".into(),
                Dim::SPEC_ENTROPY => "kJ/kg-K".into(),
                Dim::ENERGY => "kJ".into(),
                Dim::POWER => "kW".into(),
                d => format!("1000*{}", si_symbol(d)),
            };
        }
        // The amount of substance is counted in kmol, so that molar
        // quantities stay consistent with the molar mass in kg/kmol: h*M of
        // an enthalpy in kJ/kg is in kJ/kmol, and R#/M is in kJ/kg-K.
        let n = dim.0[4];
        if n != 0 {
            u.factor *= 1e3f64.powi(n as i32);
            let e = if kj { "kJ" } else { "J" };
            u.symbol = match dim {
                Dim::AMOUNT => "kmol".into(),
                Dim::MOLAR_MASS => "kg/kmol".into(),
                Dim::MOLAR_ENERGY => format!("{e}/kmol"),
                Dim::MOLAR_ENTROPY => format!("{e}/kmol-K"),
                Dim::MOLAR_FLOW => "kmol/s".into(),
                d => {
                    let mut t = String::new();
                    let _ = write_dim(&mut t, &d, "kmol");
                    if u.factor == 1e3f64.powi(n as i32) {
                        t
                    } else {
                        format!("{}*{t}", u.factor / 1e3f64.powi(n as i32))
                    }
                }
            };
        }
        // temperature differences inside compound units: C and K are equal
        u
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_compound() {
        let u = parse_unit("kJ/kg-K").unwrap();
        assert_eq!(u.dim, Dim::SPEC_ENTROPY);
        assert!((u.factor - 1000.0).abs() < 1e-12);
        let c = parse_unit("C").unwrap();
        assert!((c.to_si(25.0) - 298.15).abs() < 1e-12);
        let w = parse_unit("W/m^2-K").unwrap();
        assert_eq!(w.dim, Dim::new([1, 0, -3, -1, 0, 0, 0]));
        let v = parse_unit("m3/kg").unwrap();
        assert_eq!(v.dim, Dim::SPEC_VOLUME);
        let f = parse_unit("F").unwrap();
        assert!((f.to_si(32.0) - 273.15).abs() < 1e-9);
        // delta-C inside compound unit has no offset
        assert_eq!(parse_unit("kJ/kg-C").unwrap().offset, 0.0);
        // everything after the first `/` is in the denominator: kJ/kg/K
        // is kJ/(kg K); unit names written together are a product: kgK
        for u in ["kJ/kg/K", "kJ/kgK", "kJ/kg*K", "kJ/(kg K)"] {
            let x = parse_unit(u).unwrap();
            assert_eq!(x.dim, Dim::SPEC_ENTROPY, "{u}");
            assert!((x.factor - 1000.0).abs() < 1e-9, "{u}");
        }
        assert_eq!(split_joined("kgK"), Some(vec!["kg", "K"]));
        assert_eq!(split_joined("kJkg"), Some(vec!["kJ", "kg"]));
        assert_eq!(split_joined("kg"), None);
        assert_eq!(split_joined("qqq"), None);
        assert_eq!(split_joined("Nm"), Some(vec!["N", "m"]));
        assert_eq!(split_joined("m2K"), Some(vec!["m2", "K"]));
        // custom-unit tokens and typos are not split
        for t in ["ct", "PS", "pt", "pax", "tCO2", "kgCO2", "EUR", "kgg"] {
            assert_eq!(split_joined(t), None, "{t}");
        }
        let w = parse_unit("W/m2K").unwrap();
        assert_eq!(w.dim, Dim::new([1, 0, -3, -1, 0, 0, 0]));
        assert!(parse_unit_known("kJ/zzz").is_err());
        // `**` is a power, as `^`
        for (a, b) in [("m**3/kg", "m^3/kg"), ("W/m**2-K", "W/m^2-K"), ("kg*m**-1", "kg*m^-1"), ("1/s**2", "1/s^2")] {
            let (ua, ub) = (parse_unit(a).unwrap(), parse_unit(b).unwrap());
            assert_eq!(ua.dim, ub.dim, "{a}");
            assert!((ua.factor - ub.factor).abs() < 1e-12 * ub.factor.abs(), "{a}");
            assert_eq!(ua.symbol, a, "the symbol stays as written");
        }
    }
    #[test]
    fn delta_temperature() {
        let c = parse_unit("C").unwrap();
        let dk = parse_unit("dK").unwrap();
        assert!(dk.is_delta() && !c.is_delta() && !parse_unit("K").unwrap().is_delta());
        assert_eq!(dk.convert(5.0, &c), 5.0);
        assert_eq!(c.convert(5.0, &dk), 5.0);
        let f = parse_unit("F").unwrap();
        assert!((dk.convert(5.0, &f) - 9.0).abs() < 1e-12);
    }
    /// dF and dR are a degree Fahrenheit (a rankine) of difference: 5/9 K,
    /// with no offset in any direction.
    #[test]
    fn delta_temperature_imperial() {
        let (dk, dc, df, dr) = (parse_unit("dK").unwrap(), parse_unit("dC").unwrap(), parse_unit("dF").unwrap(), parse_unit("dR").unwrap());
        for u in [&dk, &dc, &df, &dr, &parse_unit("deltaF").unwrap(), &parse_unit("deltaR").unwrap()] {
            assert!(u.is_delta() && u.dim == Dim::TEMP && u.offset == 0.0, "{u:?}");
        }
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-12, "{a} != {b}");
        close(dc.convert(10.0, &df), 18.0);
        close(df.convert(18.0, &dk), 10.0);
        close(dr.convert(9.0, &dc), 5.0);
        close(df.convert(7.0, &dr), 7.0);
        close(dk.convert(1.0, &dc), 1.0);
        // a difference in a Fahrenheit model unit system is a rankine difference
        let us = UnitSystem::imperial();
        close(dk.convert(10.0, &us.unit_for(Dim::TEMP)), 18.0);
        close(us.unit_for(Dim::TEMP).convert(18.0, &dc), 10.0);
        // the absolute units are not differences
        for s in ["K", "C", "F", "R", "d", "dPa"] {
            assert!(!is_delta_symbol(s), "{s}");
        }
        assert_eq!(delta_of("C"), Some("dC"));
        assert_eq!(delta_of("R"), Some("dR"));
        assert_eq!(delta_of("deltaF"), Some("dF"));
        assert_eq!(delta_of("bar"), None);
    }
    #[test]
    fn systems() {
        let e = UnitSystem::engineering();
        assert_eq!(e.unit_for(Dim::SPEC_ENERGY).factor, 1000.0);
        assert_eq!(e.unit_for(Dim::PRESSURE).factor, 1e5);
        assert_eq!(e.unit_for(Dim::VELOCITY).factor, 1.0);
        assert_eq!(e.unit_for(Dim::CONDUCTIVITY).factor, 1.0);
    }
    /// Molar quantities count the amount in kmol, consistent with the molar
    /// mass in kg/kmol (EES convention): h [kJ/kg] * M [kg/kmol] is kJ/kmol.
    #[test]
    fn molar_units_follow_kmol() {
        for (us, h, m, hm) in [(UnitSystem::engineering(), "kJ/kg", "kg/kmol", "kJ/kmol"), (UnitSystem::si(), "J/kg", "kg/kmol", "J/kmol")] {
            assert_eq!(us.unit_for(Dim::SPEC_ENERGY).symbol, h);
            assert_eq!(us.unit_for(Dim::MOLAR_MASS).symbol, m);
            let um = us.unit_for(Dim::MOLAR_ENERGY);
            assert_eq!(um.symbol, hm);
            // the factors multiply like the units: (h*M) in model units
            let prod = us.unit_for(Dim::SPEC_ENERGY).factor * us.unit_for(Dim::MOLAR_MASS).factor;
            assert!((um.factor - prod).abs() < 1e-12 * prod, "{}", us.name);
            assert_eq!(parse_unit(&um.symbol).unwrap().factor, um.factor);
            let s = us.unit_for(Dim::MOLAR_ENTROPY);
            assert_eq!(parse_unit(&s.symbol).unwrap().factor, s.factor);
            assert_eq!(us.unit_for(Dim::AMOUNT).symbol, "kmol");
        }
        let i = UnitSystem::imperial();
        let prod = i.unit_for(Dim::SPEC_ENERGY).factor * i.unit_for(Dim::MOLAR_MASS).factor;
        assert!((i.unit_for(Dim::MOLAR_ENERGY).factor - prod).abs() < 1e-9 * prod);
    }
}
