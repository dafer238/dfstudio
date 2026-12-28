use dfcore::{compile, solve, CompileOptions, SolveOptions, VarStatus};

fn run(src: &str) -> (dfcore::Model, dfcore::Solution) {
    let m = compile(src, &eng());
    assert!(!m.has_errors(), "{:?}", m.diagnostics);
    let (_, s) = solve(&m, &SolveOptions::default());
    (m, s)
}

fn val(m: &dfcore::Model, s: &dfcore::Solution, n: &str) -> f64 {
    s.x[m.var(n).unwrap() as usize]
}

#[test]
fn nonlinear_block() {
    let (m, s) = run("x^2 + y^2 = 25\nx - y = 1\n$Guess x = 3, y = 2");
    assert!(s.converged, "{}", s.message);
    assert!((val(&m, &s, "x") - 4.0).abs() < 1e-9);
    assert!((val(&m, &s, "y") - 3.0).abs() < 1e-9);
}

#[test]
fn duplicate_sum_and_functions() {
    let src = r#"
N = 5
Duplicate i = 1, N
  x[i] = i^2
End
S = Sum(x[i], i=1, N)
Function clip(a, lo, hi)
  If a < lo Then
    clip := lo
  ElseIf a > hi Then
    clip := hi
  Else
    clip := a
  EndIf
End
c = clip(S, 0, 50)
Procedure split(m, f : m1, m2)
  m1 := f*m
  m2 := m - m1
End
Call split(10, 0.3 : a, b)
"#;
    let (m, s) = run(src);
    assert!(s.converged, "{}", s.message);
    assert_eq!(val(&m, &s, "S"), 55.0);
    assert_eq!(val(&m, &s, "c"), 50.0);
    assert!((val(&m, &s, "a") - 3.0).abs() < 1e-12);
    assert!((val(&m, &s, "b") - 7.0).abs() < 1e-12);
}

#[test]
fn structural_feedback() {
    let m = compile("a = 1\nb + c = a\nd = 2\nd = 3", &eng());
    let plan = dfcore::Plan::new(&m, &[]);
    let st = &plan.structure;
    assert_eq!(st.var_status[m.var("a").unwrap() as usize], VarStatus::Determined);
    assert_eq!(st.var_status[m.var("b").unwrap() as usize], VarStatus::UnderDetermined);
    assert_eq!(st.var_status[m.var("d").unwrap() as usize], VarStatus::OverDetermined);
    assert_eq!(st.dof, 1);
}

#[test]
fn units_literals() {
    let (m, s) = run("$UnitSystem SI\nT = 25 [C]\nP = 2 [bar]\nh = 1 [kJ/kg]");
    assert!((val(&m, &s, "T") - 298.15).abs() < 1e-12);
    assert!((val(&m, &s, "P") - 2e5).abs() < 1e-9);
    assert!((val(&m, &s, "h") - 1e3).abs() < 1e-12);
}

#[cfg(feature = "coolprop")]
#[test]
fn rankine_cycle_coolprop() {
    let src = include_str!("../../../examples/rankine.dfs");
    let (m, s) = run(src);
    assert!(s.converged, "{}", s.message);
    // Saturated liquid at 0.1 bar: h = 191.81 kJ/kg (IAPWS-95 via CoolProp)
    assert!((val(&m, &s, "h[1]") - 191.806).abs() < 1e-2);
    let eta = val(&m, &s, "eta_th");
    assert!(eta > 0.36 && eta < 0.38, "eta = {eta}");
}

#[cfg(feature = "coolprop")]
#[test]
fn implicit_property_inversion() {
    // T from h at fixed P solved implicitly through enthalpy(): Newton on a property call
    let (m, s) = run("P = 100 [bar]\nh = 3000\nh = enthalpy(Water, P=P, T=T)\n$Guess T = 300");
    assert!(s.converged, "{}", s.message);
    let t = val(&m, &s, "T");
    let (m2, s2) = run("P = 100 [bar]\nh = 3000\nT = temperature(Water, P=P, h=h)");
    assert!((t - val(&m2, &s2, "T")).abs() < 1e-6);
}

#[test]
fn convert_and_converttemp() {
    let (m, s) = run("$UnitSystem SI C kPa kJ\nP = 10*convert(bar, kPa)\nf = convert(kJ/kg-K, J/kg-K)\nT_K = converttemp(C, K, 25)\nT_F = converttemp(C, F, 100)");
    assert!(s.converged, "{}", s.message);
    assert!((val(&m, &s, "P") - 1000.0).abs() < 1e-9);
    assert!((val(&m, &s, "f") - 1000.0).abs() < 1e-9);
    assert!((val(&m, &s, "T_K") - 298.15).abs() < 1e-9);
    assert!((val(&m, &s, "T_F") - 212.0).abs() < 1e-9);
    let bad = compile("x = convert(kJ, kg)", &eng());
    assert!(bad.has_errors());
}

#[cfg(feature = "coolprop")]
#[test]
fn humid_air_liquids_and_latent_heat() {
    // ASHRAE psychrometric chart, 30 C, 1 atm, 50 % RH: w = 0.0134, Twb = 22.0 C
    let (m, s) = run("T = 30; P = 1.01325\nw = humrat(AirH2O, T=T, P=P, R=0.5)\nTwb = wetbulb(HumidAir, T=T, P=P, w=w)\nphi = relhum(moist_air, T=T, P=P, B=Twb)\n\
         hfg = enthalpy_vaporization(Water, T=100)\n\
         h1 = enthalpy(Sodium, T=400, P=2); h2 = h1 + 100; T2 = temperature(Sodium, P=2, h=h2)\n\
         rho_pb = density(Lead, T=426.85, P=1)\nT_salt = temperature(SolarSalt, P=1, h=enthalpy(SolarSalt, T=400, P=1))");
    assert!(s.converged, "{}", s.message);
    assert!((val(&m, &s, "w") - 0.01337).abs() < 1e-4);
    assert!((val(&m, &s, "Twb") - 22.0).abs() < 0.05);
    assert!((val(&m, &s, "phi") - 0.5).abs() < 1e-6);
    assert!((val(&m, &s, "hfg") - 2256.4).abs() < 0.5);
    // sodium cp ~ 1.28 kJ/kg-K at 400 C: +100 kJ/kg is about +78 K
    assert!((val(&m, &s, "T2") - 478.5).abs() < 0.5);
    assert!((val(&m, &s, "rho_pb") - 10545.35).abs() < 0.01);
    assert!((val(&m, &s, "T_salt") - 400.0).abs() < 1e-6);
}

#[cfg(feature = "coolprop")]
#[test]
fn ideal_gas_from_one_input() {
    // NIST-JANAF (Chase 1998), CO2: H(500 K) - H(298.15 K) = 8.305 kJ/mol,
    // S(500 K, 1 bar) = 234.901 J/mol-K; M = 44.0095 g/mol
    let src = "$UnitSystem SI K kPa kJ mass\n\
        h0 = enthalpy(CO2, T=298.15)\n\
        h1 = enthalpy(CO2, T=500)\n\
        s1 = entropy(CO2, T=500)\n\
        u1 = intenergy(CO2, T=500)\n\
        cp1 = cp(CO2, T=500)\n\
        cv1 = cv(CO2, T=500)\n\
        T2 = temperature(CO2, h=h1)\n\
        hn = enthalpy(N2, T=298.15)\n";
    let m = dfcore::compile(src, &Default::default());
    assert!(!m.diagnostics.iter().any(|d| d.severity == dfcore::Severity::Error), "{:?}", m.diagnostics);
    let (_, sol) = dfcore::solve(&m, &Default::default());
    assert!(sol.converged, "{}", sol.message);
    let v = |n: &str| sol.x[m.vars.iter().position(|v| v.name.eq_ignore_ascii_case(n)).unwrap()];
    let mm = 44.0095;
    // CoolProp molar mass of CO2 differs from 44.0095 in the 5th digit
    assert!((v("h0") - (-393.522e3 / mm)).abs() < 0.1, "formation reference {}", v("h0"));
    assert!(((v("h1") - v("h0")) - 8.305e3 / mm).abs() < 0.5, "dh {}", v("h1") - v("h0"));
    let s_1atm = (234.901 - 8.314462618 * (1.01325f64).ln()) / mm;
    assert!((v("s1") - s_1atm).abs() < 0.005, "s {} vs {}", v("s1"), s_1atm);
    let r = 8.314462618 / mm;
    assert!((v("u1") - (v("h1") - r * 500.0)).abs() < 0.01);
    assert!((v("cp1") - v("cv1") - r).abs() < 1e-4);
    assert!((v("T2") - 500.0).abs() < 1e-6);
    assert!(v("hn").abs() < 0.01, "elements: h = 0 at 298.15 K");
}

#[test]
fn unit_after_an_equation_sets_the_computed_variable() {
    // d is computed by the second equation; its unit is bar (model: kPa)
    let src = "$UnitSystem SI C kPa kJ\nb = 500; c = 200; e = 100\na = b - c/d + e [bar]\na = 500\nT[1] = 2\nT = 3\nx = T [m]\ny = T[1]\n";
    let m = dfcore::compile(src, &Default::default());
    assert!(!m.diagnostics.iter().any(|d| d.severity == dfcore::Severity::Error), "{:?}", m.diagnostics);
    let d = m.vars.iter().position(|v| v.name == "d").unwrap();
    assert_eq!(m.vars[d].unit_hint.as_deref(), Some("bar"));
    let a = m.vars.iter().position(|v| v.name == "a").unwrap();
    assert_eq!(m.vars[a].unit_hint, None, "the unit goes to the computed variable, not the left side");
    // with a space and a unit, `T [m]` is a unit; `T[1]` stays an index
    let x = m.vars.iter().position(|v| v.name == "x").unwrap();
    assert_eq!(m.vars[x].unit_hint.as_deref(), Some("m"));
    let (_, sol) = dfcore::solve(&m, &Default::default());
    assert!(sol.converged);
    assert!((sol.x[d] - 2.0).abs() < 1e-6, "value in model units: 500 = 500 - 200/d + 100, got {}", sol.x[d]);
    // EES names with `|`
    let m = dfcore::compile("h|o_f = 3\n", &Default::default());
    assert!(m.diagnostics.is_empty(), "{:?}", m.diagnostics);
}

#[cfg(feature = "coolprop")]
#[test]
fn temperature_and_enthalpy_fix_a_state() {
    // CoolProp has no T-h flash; the pressure is searched. A compressed
    // liquid (EES PhD_ST state 6: P = 2.863 bar, T = 35.74 C) is recovered.
    let val = |src: &str, name: &str| {
        let m = dfcore::compile(src, &Default::default());
        let (_, sol) = dfcore::solve(&m, &Default::default());
        assert!(sol.converged, "{src}");
        sol.x[m.vars.iter().position(|v| v.name == name).unwrap()]
    };
    let liq = "$UnitSystem SI C bar kJ\nT = 35.74\nh = enthalpy(Water, P=2.863, T=T)\np = pressure(Water, T=T, h=h)\ns = entropy(Water, T=T, h=h)\n";
    assert!((val(liq, "p") - 2.863).abs() < 1e-6);
    assert!((val(liq, "s") - 0.5150557).abs() < 1e-6);
    // wet and superheated states
    let wet = "$UnitSystem SI C bar kJ\nx = quality(Water, T=35.74, h=1000)\n";
    assert!((val(wet, "x") - 0.351912).abs() < 1e-5);
    let vap = "$UnitSystem SI C bar kJ\nh = enthalpy(Water, T=200, P=2)\np = pressure(Water, T=200, h=h)\n";
    assert!((val(vap, "p") - 2.0).abs() < 1e-6);
    // supercritical, and T-u
    let sc = "$UnitSystem SI C bar kJ\nu = intenergy(CO2, T=50, P=200)\np = pressure(CO2, T=50, u=u)\n";
    assert!((val(sc, "p") - 200.0).abs() < 1e-5);
    // no state: a clear message
    let m = dfcore::compile("$UnitSystem SI C bar kJ\ns = entropy(Water, T=35.74, h=149.5)\n", &Default::default());
    let (_, sol) = dfcore::solve(&m, &Default::default());
    assert!(!sol.converged);
}

/// Without guesses, temperatures start at 25 °C and pressures at 1 bar
/// (not 1 K / 1 Pa), so an inverse property calculation converges in SI.
#[test]
fn automatic_start_values_si() {
    let src = "$UnitSystem SI\nh = 400000 [J/kg]\nP = 2 [bar]\nh = enthalpy(Water, T=T, P=P)";
    let (m, s) = run(src);
    assert!(s.converged, "{}", s.message);
    let t = val(&m, &s, "T");
    let h = dfcore::props::backend::props("Water", dfcore::props::Key::H, &[dfcore::props::Key::T, dfcore::props::Key::P], &[t, 2e5], None).unwrap();
    assert!((h - 4e5).abs() < 1e-3, "T = {t} K, h = {h}");
    // automatic bounds: T is a temperature input of a property call
    let v = m.var("T").unwrap();
    assert!(m.auto_bounds.contains(&v));
    assert!(m.bounds[&v].0 > 0.0);
}

/// A variable used as a quality input is bounded to 0..1 and starts at 0.5.
#[test]
fn quality_bounds_and_start() {
    let src = "$UnitSystem Eng\nP = 1 [bar]\nh = 1500\nh = enthalpy(Water, P=P, x=q)";
    let (m, s) = run(src);
    assert!(s.converged, "{}", s.message);
    let v = m.var("q").unwrap();
    assert_eq!(m.bounds[&v], (0.0, 1.0));
    let q = val(&m, &s, "q");
    assert!(q > 0.0 && q < 1.0, "q = {q}");
}

/// Guesses win over the previous solution, which wins over automatic values.
#[test]
fn start_value_precedence() {
    use dfcore::solver::{start_values, StartSource};
    let m = compile("x^2 = 4\ny^2 = 9\nz^2 = 16\n$Guess x = -1", &eng());
    let n = m.vars.len();
    let mut warm = vec![f64::NAN; n];
    warm[m.var("x").unwrap() as usize] = 5.0;
    warm[m.var("y").unwrap() as usize] = -2.0;
    let (x, src) = start_values(&m, &SolveOptions::default(), Some(&warm));
    let i = |n: &str| m.var(n).unwrap() as usize;
    assert_eq!((x[i("x")], src[i("x")]), (-1.0, StartSource::Guess));
    assert_eq!((x[i("y")], src[i("y")]), (-2.0, StartSource::Previous));
    assert_eq!((x[i("z")], src[i("z")]), (1.0, StartSource::Automatic));
}

#[test]
fn special_functions() {
    // reference values: Abramowitz & Stegun (1972), tables 7.1, 6.1, 9.1, 9.8
    let (m, s) = run("a = erf(0.5); b = erfc(0.5); g = gamma_(4.5); f = factorial(5); f0 = factorial(-2)\n\
         j0 = bessel_j0(1); j1 = bessel_j1(1); y0 = bessel_y0(1); y1 = bessel_y1(1)\n\
         i0 = bessel_i0(1); i1 = bessel_i1(1); k0 = bessel_k0(1); k1 = bessel_k1(1); i5 = bessel_i0(5); k5 = bessel_k1(5)\n\
         av = average(1, 2, 6)\nerf(x) = 0.5\nbessel_i1(w) = 1");
    assert!(s.converged, "{}", s.message);
    let near = |n: &str, v: f64, tol: f64| assert!((val(&m, &s, n) - v).abs() <= tol * v.abs(), "{n} = {} (expected {v})", val(&m, &s, n));
    near("a", 0.5204998778, 1e-9);
    near("b", 0.4795001222, 1e-9);
    near("g", 11.6317283966, 1e-9);
    near("f", 120.0, 0.0);
    near("f0", 1.0, 0.0);
    near("j0", 0.7651976866, 1e-9);
    near("j1", 0.4400505857, 1e-9);
    near("y0", 0.0882569642, 1e-8);
    near("y1", -0.7812128213, 1e-9);
    // modified Bessel functions: polynomial approximations, ~2e-7
    near("i0", 1.2660658778, 3e-7);
    near("i1", 0.5651591040, 3e-7);
    near("k0", 0.4210244382, 3e-7);
    near("k1", 0.6019072302, 3e-7);
    near("i5", 27.239871823, 3e-7);
    near("k5", 0.0040446134, 3e-7);
    near("av", 3.0, 0.0);
    // inverse through the derivatives: erf^-1(0.5), I1^-1(1)
    near("x", 0.4769362762, 1e-8);
    near("w", 1.5183471012, 1e-6);
}

#[test]
fn call_error_stops_with_the_message() {
    let (_, s) = run("Function f(x)\n  If x < 0 Then Call Error('x must be positive, got XXXF2', x)\n  f := sqrt(x)\nEnd\na = f(-3)");
    assert!(!s.converged);
    assert!(s.message.contains("x must be positive, got -3.00"), "{}", s.message);
    assert_eq!(dfcore::funcs::error_message("T = XXXE2 K, too low", Some(1234.5)), "T = 1.23e3 K, too low");
    assert_eq!(dfcore::funcs::error_message("n = XXX", Some(3.0)), "n = 3");
}

#[cfg(feature = "coolprop")]
#[test]
fn more_thermophysical_functions() {
    // EES manual examples: steam at 870 K, 35 MPa: k = 1.331 (cp/cv = 1.615),
    // kappa = 3.466e-5 1/kPa; water: T_triple = 273.16 K, p_triple = 611.655 Pa,
    // omega = 0.3443, T_nbp = 373.124 K (IAPWS-95)
    let (m, s) = run("$UnitSystem SI K kPa kJ mass\n\
         k = isentropicexponent(Steam, T=870, P=35000); kappa = isothermalcompress(Steam, T=870, P=35000)\n\
         r = cp(Steam, T=870, P=35000)/cv(Steam, T=870, P=35000)\n\
         nu = kinematicviscosity(Water, T=300, P=101.325); mu = viscosity(Water, T=300, P=101.325); rho = density(Water, T=300, P=101.325)\n\
         al = thermaldiffusivity(Water, T=300, P=101.325); kw = conductivity(Water, T=300, P=101.325); c = cp(Water, T=300, P=101.325)\n\
         beta = volexpcoef(Water, T=300, P=101.325)\n\
         Tt = t_triple(Water); pt = p_triple(Water); om = acentricfactor(Water); Tb = normalboilingpt(Water); vc = v_crit(Water)\n\
         kig = isentropicexponent(Air, T=300); big = volexpcoef(Air::Ideal, T=300, P=100); kapig = isothermalcompress(Air::Ideal, T=300, P=100)\n\
         nu_oil = kinematicviscosity(Therminol66, T=400, P=200); b_oil = volexpcoef(Therminol66, T=400, P=200)");
    assert!(s.converged, "{}", s.message);
    let v = |n: &str| val(&m, &s, n);
    assert!((v("k") - 1.331).abs() < 1e-3 && (v("r") - 1.615).abs() < 1e-3);
    assert!((v("kappa") - 3.466e-5).abs() < 1e-8);
    assert!((v("nu") - v("mu") / v("rho")).abs() < 1e-15);
    assert!((v("al") - v("kw") / (v("rho") * v("c") * 1e3)).abs() < 1e-15);
    // liquid water at 300 K: beta = 2.76e-4 1/K (IAPWS-95)
    assert!((v("beta") - 2.76e-4).abs() < 2e-6);
    assert!((v("Tt") - 273.16).abs() < 1e-9 && (v("pt") - 0.611655).abs() < 1e-5);
    assert!((v("om") - 0.3443).abs() < 1e-4 && (v("Tb") - 373.124).abs() < 1e-3);
    assert!((1.0 / v("vc") - 322.0).abs() < 1e-6);
    assert!((v("kig") - 1.4).abs() < 2e-3);
    assert!((v("big") - 1.0 / 300.0).abs() < 1e-12 && (v("kapig") - 0.01).abs() < 1e-12);
    assert!(v("nu_oil") > 0.0 && v("b_oil") > 1e-4 && v("b_oil") < 2e-3);
}

/// Newton's method from the automatic start (x = 1) ends at the local
/// minimum of |f| near x = 0.82 (f' = 0) without converging; the robust
/// fallback (pseudo-arclength continuation) reaches the real root.
#[test]
fn cold_start_past_a_newton_trap() {
    let (m, s) = run("x^3 - 2*x + 2 = 0");
    assert!(s.converged, "{}", s.message);
    assert!((val(&m, &s, "x") + 1.769292354238631).abs() < 1e-9);
}

/// With the robust start-up turned off the same block fails, and a
/// cancelled solve stops before solving anything.
#[test]
fn robust_start_up_off_and_cancel() {
    let m = compile("x^3 - 2*x + 2 = 0", &eng());
    let off = SolveOptions { robust_seconds: 0.0, ..SolveOptions::default() };
    let (_, s) = solve(&m, &off);
    assert!(!s.converged);
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let stop = SolveOptions { cancel: Some(flag), ..SolveOptions::default() };
    let (_, s) = solve(&m, &stop);
    assert!(!s.converged);
    assert!(s.message.contains("stopped by the user"), "{}", s.message);
}

/// Reheat-regenerative Rankine cycle solved without start values: the
/// turbine inlet temperature follows from the exhaust quality and the mass
/// flow from the net power. The enthalpies of the property-call blocks get
/// fluid-aware starts (h at the known pressure and a nearby temperature)
/// instead of 1 kJ/kg, where the water properties cannot be evaluated.
#[test]
fn cold_start_reheat_regenerative_rankine() {
    let (m, s) = run(RANKINE_RH_FWH);
    assert!(s.converged, "{}", s.message);
    assert!((val(&m, &s, "T[3]") - 521.1122).abs() < 1e-3, "{}", val(&m, &s, "T[3]"));
    assert!((val(&m, &s, "m_dot") - 204.7807).abs() < 1e-3);
    assert!((val(&m, &s, "y1") - 0.124943).abs() < 1e-5);
}

const RANKINE_RH_FWH: &str = r#""Reheat-regenerative Rankine: closed FWH (HP bleed, drains cascaded) and open FWH (deaerator).
 Turbine inlet temperature is not given: it follows from the LP exhaust quality. Mass flow from net power."
$UnitSystem Eng
P_b = 150 [bar]; P_rh = 30 [bar]; P_d = 7 [bar]; P_c = 0.08 [bar]
x[7] = 0.93; eta_t = 0.88; eta_p = 0.85; TTD = 3 [dK]; DCA = 5 [dK]; W_net = 250000 [kW]
P[1] = P_c; x[1] = 0
P[2] = P_d; P[3] = P_b; P[4] = P_rh; P[5] = P_rh; P[6] = P_d; P[7] = P_c
P[8] = P_d; x[8] = 0; P[9] = P_b; P[10] = P_b; P[11] = P_rh; P[12] = P_d
T[5] = T[3]
"pumps"
h[1] = enthalpy(Water, P=P[1], x=x[1]); s[1] = entropy(Water, P=P[1], x=x[1])
eta_p = (enthalpy(Water, P=P[2], s=s[1]) - h[1])/(h[2] - h[1])
h[8] = enthalpy(Water, P=P[8], x=x[8]); s[8] = entropy(Water, P=P[8], x=x[8])
eta_p = (enthalpy(Water, P=P[9], s=s[8]) - h[8])/(h[9] - h[8])
T[9] = temperature(Water, P=P[9], h=h[9])
"turbines"
h[3] = enthalpy(Water, P=P[3], T=T[3]); s[3] = entropy(Water, P=P[3], T=T[3])
eta_t = (h[3] - h[4])/(h[3] - enthalpy(Water, P=P[4], s=s[3]))
h[5] = enthalpy(Water, P=P[5], T=T[5]); s[5] = entropy(Water, P=P[5], T=T[5])
eta_t = (h[5] - h[6])/(h[5] - enthalpy(Water, P=P[6], s=s[5]))
s[6] = entropy(Water, P=P[6], h=h[6])
eta_t = (h[6] - h[7])/(h[6] - enthalpy(Water, P=P[7], s=s[6]))
x[7] = quality(Water, P=P[7], h=h[7])
"closed FWH: terminal and drain-cooler approaches"
T[10] = t_sat(Water, P=P[4]) - TTD
h[10] = enthalpy(Water, P=P[10], T=T[10])
T[11] = T[9] + DCA
h[11] = enthalpy(Water, P=P[11], T=T[11])
y1*(h[4] - h[11]) = h[10] - h[9]
h[12] = h[11]
"open FWH"
(1 - y1 - y2)*h[2] + y2*h[6] + y1*h[12] = h[8]
"plant"
w_sp = (h[3] - h[4]) + (1 - y1)*(h[5] - h[6]) + (1 - y1 - y2)*(h[6] - h[7]) - (1 - y1 - y2)*(h[2] - h[1]) - (h[9] - h[8])
q_sp = (h[3] - h[10]) + (1 - y1)*(h[5] - h[4])
eta_th = w_sp/q_sp
W_net = m_dot*w_sp
"#;

/// Closed system heated at constant pressure from a wet state to
/// superheated vapour, with T as the unknown: u(T, P) jumps at the
/// saturation temperature, so Newton's method from 25 C stalls in the
/// liquid; the scan of the torn temperature over its range brackets the
/// root across the jump.
#[test]
fn cold_start_closed_system_across_the_phase_change() {
    let (m, s) = run(CLOSED_PISTON);
    assert!(s.converged, "{}", s.message);
    assert!((val(&m, &s, "T[2]") - 262.91796).abs() < 1e-4, "{}", val(&m, &s, "T[2]"));
    assert!((val(&m, &s, "W_12") - 416.93871).abs() < 1e-4);
}

const CLOSED_PISTON: &str = r#""Closed system: water in a piston-cylinder. 1-2 heating at constant pressure with a given heat input;
 2-3 polytropic expansion (n = 1.3) to 1 bar. First law on each process."
$UnitSystem Eng
m = 2 [kg]; P[1] = 3 [bar]; x[1] = 0.2; Q_12 = 4000 [kJ]; n = 1.3; P[3] = 1 [bar]
P[2] = P[1]
u[1] = intenergy(Water, P=P[1], x=x[1]); v[1] = volume(Water, P=P[1], x=x[1])
u[2] = intenergy(Water, P=P[2], T=T[2]); v[2] = volume(Water, P=P[2], T=T[2])
W_12 = m*P[1]*(v[2] - v[1])*convert(bar*m^3, kJ)
Q_12 = m*(u[2] - u[1]) + W_12
P[3]*v[3]^n = P[2]*v[2]^n
u[3] = intenergy(Water, P=P[3], v=v[3]); T[3] = temperature(Water, P=P[3], v=v[3])
W_23 = m*(P[3]*v[3] - P[2]*v[2])/(1 - n)*convert(bar*m^3, kJ)
Q_23 = m*(u[3] - u[2]) + W_23
"#;

/// The solver reports its state while it works (for the app's status
/// line): after a solve the last block that needed an iteration is shown.
#[test]
fn progress_is_reported() {
    let m = compile("x^3 - 2*x + 2 = 0", &eng());
    let p: dfcore::solver::Progress = Default::default();
    let o = SolveOptions { progress: Some(p.clone()), ..SolveOptions::default() };
    let (_, s) = solve(&m, &o);
    assert!(s.converged);
    let g = p.lock().unwrap();
    assert_eq!((g.block, g.blocks, g.size), (1, 1, 1));
    assert!(g.started.is_some() && !g.stage.is_empty());
}

/// abstemp gives the absolute temperature in the model's degree size and
/// sigma# is in model units: a radiation loss written once is right in any
/// unit system (5583.08 kW for 0.87·σ·251 m²·(823⁴ − 298⁴) K⁴).
#[test]
fn radiation_with_abstemp_in_any_unit_system() {
    let body = "A = 251 [m^2]\nT_s = 823 [K]\nT_amb = 298 [K]\nQ = 0.87*sigma#*A*(abstemp(T_s)^4 - abstemp(T_amb)^4)\n";
    let q_w = 5_583_079.294_613;
    for (us, to_w) in [("Engineering", 1e3), ("SI", 1.0), ("SI C Pa J", 1.0), ("Imperial", 1055.05585262)] {
        let (m, s) = run(&format!("$UnitSystem {us}\n{body}"));
        assert!(s.converged, "{us}: {}", s.message);
        let q = val(&m, &s, "Q") * to_w;
        assert!((q - q_w).abs() < 1e-6 * q_w, "{us}: {q}");
    }
}

/// in_unit gives a variable in a named unit whatever the model units, and
/// from_unit brings a number in a named unit back: a correlation fitted
/// with T in K and P in MPa, giving kJ/kg, is right in every unit system.
#[test]
fn in_unit_and_from_unit_in_any_unit_system() {
    let body = "P = 50 [bar]\nT = 400 [C]\ndT = 10 [dK]\np_MPa = in_unit(P, MPa)\nT_K = in_unit(T, K)\nT_F = in_unit(T, F)\ndT_R = in_unit(dT, dR)\n\
                h = from_unit(2000 + 1.5*in_unit(T, K) - 3*in_unit(P, MPa), kJ/kg)\nh_kJ = in_unit(h, kJ/kg)\n\
                Module m1(Pin : y)\n  y = in_unit(Pin, MPa)\nEnd\nCall m1(P : y1)\n";
    for us in ["Engineering", "SI", "SI C Pa J", "Imperial"] {
        let (m, s) = run(&format!("$UnitSystem {us}\n{body}"));
        assert!(s.converged, "{us}: {}", s.message);
        assert!(m.diagnostics.is_empty(), "{us}: {:?}", m.diagnostics);
        for (n, want) in [("p_MPa", 5.0), ("T_K", 673.15), ("T_F", 752.0), ("dT_R", 18.0), ("h_kJ", 2994.725), ("y1", 5.0)] {
            let x = val(&m, &s, n);
            assert!((x - want).abs() < 1e-9 * want.max(1.0), "{us}: {n} = {x}");
        }
        // h carries the dimension of kJ/kg: shown as a specific energy
        assert_eq!(m.var_dim(m.var("h").unwrap()), Some(dfcore::units::Dim::SPEC_ENERGY), "{us}");
    }
}

/// The two silent unit traps are reported: T^4 of a °C temperature, and
/// in_unit with a unit of another quantity.
#[test]
fn unit_traps_are_warned() {
    let (m, _) = run("T_s = 823 [K]\nQ = 5.67e-8*T_s^4\nP = 2 [bar]\nx = in_unit(P, K)\n");
    let msgs: Vec<&str> = m.diagnostics.iter().map(|d| d.msg.as_str()).collect();
    assert!(msgs.iter().any(|d| d.contains("abstemp(T_s)^4")), "{msgs:?}");
    assert!(msgs.iter().any(|d| d.contains("in_unit(P, K)")), "{msgs:?}");
    // no warning with abstemp, or in a kelvin model
    let (m, _) = run("T_s = 823 [K]\nQ = 5.67e-8*abstemp(T_s)^4\n");
    assert!(m.diagnostics.is_empty(), "{:?}", m.diagnostics);
    let (m, _) = run("$UnitSystem SI\nT_s = 823 [K]\nQ = 5.67e-8*T_s^4\n");
    assert!(m.diagnostics.is_empty(), "{:?}", m.diagnostics);
}

/// Products of model units that are not the model unit of their quantity
/// are reported (Engineering: bar·m³/kg is 100 kJ/kg, m²/s² is 1 J/kg), and
/// the corrected forms are not.
#[test]
fn incoherent_products_are_warned() {
    let warned = |src: &str| {
        let (m, _) = run(src);
        m.diagnostics.iter().any(|d| d.msg.starts_with("unit factor"))
    };
    let pre = "v = 0.001 [m^3/kg]\ndP = 10 [bar]\nc = 30 [m/s]\nz = 100 [m]\n";
    assert!(warned(&format!("{pre}w = v*dP\n")));
    assert!(warned(&format!("{pre}ke = c^2/2\n")));
    assert!(warned(&format!("{pre}ep = g#*z\n")));
    assert!(!warned(&format!("{pre}w = v*dP*convert(bar*m^3, kJ)\n")));
    assert!(!warned(&format!("{pre}w = from_unit(in_unit(v, m^3/kg)*in_unit(dP, Pa), J/kg)\n")));
    assert!(!warned(&format!("{pre}ke = c^2/2*convert(J, kJ)\n")));
    // coherent in SI and in a kPa-kJ system
    assert!(!warned(&format!("$UnitSystem SI\n{pre}w = v*dP\nke = c^2/2\nep = g#*z\n")));
    assert!(!warned(&format!("$UnitSystem SI C kPa kJ\n{pre}w = v*dP\n")));
    let (m, s) = run(&format!("{pre}w = from_unit(in_unit(v, m^3/kg)*in_unit(dP, Pa), J/kg)\n"));
    assert!((val(&m, &s, "w") - 1.0).abs() < 1e-12); // 1 kJ/kg
}

/// These tests are written in the Engineering system (°C, bar, kJ), which
/// was the default model unit system before 1.7.1.
fn eng() -> CompileOptions {
    CompileOptions { unit_system: Some(dfcore::UnitSystem::engineering()), ..Default::default() }
}

/// Without `$UnitSystem` or an explicit choice, a model is in SI: bare
/// numbers are K, Pa and J, and literals with a unit are converted to them.
#[test]
fn default_model_units_are_si() {
    let m = compile("T = 25 [C]\nP = 2 [bar]\nx = 300\n", &CompileOptions::default());
    let (_, s) = solve(&m, &SolveOptions::default());
    assert!(s.converged, "{}", s.message);
    assert_eq!(m.unit_system, dfcore::UnitSystem::si());
    assert!((val(&m, &s, "T") - 298.15).abs() < 1e-9);
    assert!((val(&m, &s, "P") - 2e5).abs() < 1e-6);
}

/// Variables computed from a block that failed are not solved either, in
/// explicit blocks and in blocks that need iteration; the rest of the model
/// is, and the message is that of the block that failed.
#[test]
fn results_of_a_failed_block_are_not_marked_solved() {
    let m = compile("a = 1\nb = 2\ny = sqrt(a-b)\nx = 0*b\nz = x*y\nw = z + 1\nu + exp(u) = z + 3\nc = a + b\n", &CompileOptions::default());
    assert!(!m.has_errors(), "{:?}", m.diagnostics);
    let (_, s) = solve(&m, &SolveOptions::default());
    assert!(!s.converged);
    assert!(s.message.contains(" for y:"), "{}", s.message);
    let known = |n: &str| s.known[m.var(n).unwrap() as usize];
    assert_eq!(["a", "b", "x", "c", "y", "z", "w", "u"].map(known), [true, true, true, true, false, false, false, false]);
}
