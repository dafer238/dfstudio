//! Bugs found in the 1.9.1 code review: one test per bug.

use dfcore::compile::{read_text, Files};
use dfcore::studies::{goal_seek, parametric};
use dfcore::units::parse_unit;
use dfcore::{compile, solve, CompileOptions, Model, Severity, SolveOptions, UnitSystem};

fn model(src: &str) -> Model {
    compile(src, &CompileOptions::default())
}

fn value(m: &Model, name: &str) -> f64 {
    assert!(!m.has_errors(), "{:?}", m.diagnostics);
    let (_, s) = solve(m, &SolveOptions::default());
    assert!(s.converged, "{}", s.message);
    s.x[m.var(name).unwrap() as usize]
}

fn check(src: &str, name: &str, want: f64) {
    let got = value(&model(src), name);
    assert!((got - want).abs() <= 1e-9 * want.abs().max(1.0), "{src}: {name} = {got}, expected {want}");
}

fn has(m: &Model, sev: Severity, text: &str) -> bool {
    m.diagnostics.iter().any(|d| d.severity == sev && d.msg.contains(text))
}

/// `-10 [C]` was -(10 °C) = -283.15 K.
#[test]
fn negative_temperature_literal() {
    check("T = -10 [C]", "T", 263.15);
    check("$UnitSystem Eng\nT = -40 [F]", "T", -40.0);
    check("$UnitSystem Eng\nT = -10 [C]", "T", -10.0);
    check("T = 300 - 10 [dC]", "T", 290.0);
    check("a = -2 [m]^2", "a", -4.0);
    check("p = -5 [bar]", "p", -5e5);
    check("$Constant T0# = -10 [C]\nT = T0#", "T", 263.15);
    let m = model("T = x\nx = 1*T0\nT0 = 270\n$Bounds T = -50 [C] .. 100 [C]\n$Guess T = -20 [C]");
    let t = m.var("T").unwrap();
    let (lo, hi) = m.bounds[&t];
    assert!((lo - 223.15).abs() < 1e-9 && (hi - 373.15).abs() < 1e-9 && (m.guesses[&t] - 253.15).abs() < 1e-9);
}

/// `ifelse(x = 1, ...)`: `x = 1` was read as an argument called x.
#[test]
fn equals_in_ifelse_compares() {
    check("x = 2\ny = ifelse(x = 1, 10, 20)", "y", 20.0);
    check("x = 1\ny = ifelse(x = 1, 10, 20)", "y", 10.0);
    check("x = 1\nz = 5\ny = ifelse(x = 1 and z = 5, 10, 20)", "y", 10.0);
    check("x = 3\ny = ifelse(x > 1, ifelse(x = 3, 7, 8), 20)", "y", 7.0);
}

#[test]
fn saturation_functions_check_the_argument_name() {
    let m = model("$UnitSystem Eng\nT = t_sat(Water, T=100)");
    assert!(has(&m, Severity::Error, "p_sat"), "{:?}", m.diagnostics);
    assert!(model("$UnitSystem Eng\np = p_sat(Water, P=1)").has_errors());
    let t = value(&model("$UnitSystem Eng\nT = t_sat(Water, P=1.01325)"), "T");
    assert!((t - 99.97).abs() < 0.05, "{t}");
    assert_eq!(t, value(&model("$UnitSystem Eng\nT = t_sat(Water, 1.01325)"), "T"));
}

#[test]
fn named_arguments_of_a_user_function() {
    let f = "Function f(a, b)\nf := a - b\nEnd\n";
    check(&format!("{f}y = f(b=1, a=5)"), "y", 4.0);
    check(&format!("{f}y = f(b=1, 5)"), "y", 4.0);
    check(&format!("{f}y = f(5, 1)"), "y", 4.0);
    let m = model(&format!("{f}y = f(c=5, d=1)"));
    assert!(has(&m, Severity::Warning, "by position"));
    assert_eq!(value(&m, "y"), 4.0);
    assert!(model(&format!("{f}y = f(a=5, a=1)")).has_errors());
}

/// Endless recursion overflowed the stack and aborted the program.
#[test]
fn endless_recursion_is_an_error() {
    let m = model("Function f(x)\nf := f(x + 1) + 1\nEnd\ny = f(1)\nz + y = 3\nz*w = 2");
    let (_, s) = solve(&m, &SolveOptions::default());
    assert!(!s.converged);
    // inside a Newton block (gradient, cost estimate), and a finite one
    let fact = "Function fact(n)\nIf n <= 1 Then\nfact := 1\nElse\nfact := n*fact(n - 1)\nEndIf\nEnd\n";
    check(&format!("{fact}y = fact(20)"), "y", 2432902008176640000.0);
    let v = value(&model(&format!("{fact}x + fact(5) = 121 + k\nk = x^2 - 1\n$Guess x = 0.9\n$Bounds x = 0.6 .. 3")), "x");
    assert!((v * v - v).abs() < 1e-6, "{v}");
}

/// The last result of a function was found by the address of its cell, which
/// the next compilation reuses: an edited function gave its old value.
#[test]
fn an_edited_function_is_evaluated_again() {
    for k in 0..50 {
        check(&format!("Function f(x)\nf := {k}*x\nEnd\ny = f(1)"), "y", k as f64);
    }
}

#[test]
fn reversed_bounds_are_reported() {
    let m = model("x = 5\n$Bounds x = 10 .. 0");
    assert!(has(&m, Severity::Error, "lower bound"));
    let (_, s) = solve(&m, &SolveOptions::default());
    assert_eq!(s.x[0], 5.0);
}

#[test]
fn malformed_control_is_reported() {
    for c in ["$Control foo to make y = 3 vary x", "$Control to make y = 3 vary x", "$Control vary to make", "$Control İ vary x to make y = 3"] {
        let _ = model(&format!("x = 1\ny = 2*x\n{c}"));
    }
    assert!(model("x = 1\ny = 2*x\n$Control foo to make y = 3 vary x").has_errors());
}

/// In the `deg` angle mode `30 [deg]` was turned into radians and then taken
/// as degrees, and `atan2` answered in radians.
#[test]
fn degree_mode() {
    check("$UnitSystem SI deg\ny = sin(30 [deg])", "y", 0.5);
    check("$UnitSystem SI deg\na = 30 [deg]\ny = sin(a)", "y", 0.5);
    check("$UnitSystem SI deg\ny = atan2(1, 1)", "y", 45.0);
    check("$UnitSystem SI deg\ny = sin(1.5707963267948966 [rad])", "y", 1.0);
    check("y = sin(30 [deg])", "y", 0.5);
    check("y = atan2(1, 1)", "y", std::f64::consts::FRAC_PI_4);
    let m = model("$UnitSystem SI deg\na = 30 [deg]");
    let (mu, du) = m.display_unit(0).unwrap();
    assert!((mu.convert(value(&m, "a"), &du) - 30.0).abs() < 1e-12);
}

#[test]
fn a_name_a_function_never_sets_is_reported() {
    let m = model("limit = 3\nFunction f(x)\nIf x > limt Then\nf := 1\nElse\nf := 2\nEndIf\nEnd\ny = f(5)");
    assert!(has(&m, Severity::Warning, "limt"), "{:?}", m.diagnostics);
    let ok = "Procedure p(a : b, c)\nb := a\nc := 2*a\nEnd\nFunction g(x)\ns := 0\nFor i = 1 To 3\nv[i] := i*x\ns := s + v[i]\nEndFor\nCall p(s : u, w)\ng := u + w + enthalpy(Water, T=300, P=1e5)*0\nEnd\ny = g(1)";
    let m = model(ok);
    assert!(!has(&m, Severity::Warning, "never sets"), "{:?}", m.diagnostics);
}

#[test]
fn powers_without_a_caret() {
    for (a, b) in [("s-1", "1/s"), ("h-1", "1/h"), ("kJ kg-1 K-1", "kJ/kg-K"), ("W m-2 K-1", "W/m^2-K"), ("m3 h-1", "m^3/h")] {
        let (x, y) = (parse_unit(a).unwrap(), parse_unit(b).unwrap());
        assert!(x.dim == y.dim && (x.factor / y.factor - 1.0).abs() < 1e-12, "{a}: {x:?}");
    }
    // `-` between units still separates factors
    assert_eq!(parse_unit("W/m2-K").unwrap().dim, parse_unit("W/m^2-K").unwrap().dim);
}

/// `mPa-s` was read as MPa·s, 1e9 times too large.
#[test]
fn millipascal_second() {
    for u in ["mPa-s", "mPa*s", "mPa·s"] {
        assert!((parse_unit(u).unwrap().factor - 1e-3).abs() < 1e-15, "{u}");
    }
    assert!((parse_unit("MPa-s").unwrap().factor - 1e6).abs() < 1e-6);
    assert_eq!(parse_unit("mPa").unwrap().factor, 1e6);
    assert!(has(&model("p = 1 [mPa]"), Severity::Warning, "MPa"));
    assert!(model("p = 1 [MPa]; mu = 1 [mPa-s]").diagnostics.is_empty());
}

#[test]
fn a_trailing_unit_belongs_to_the_last_equation() {
    let m = model("T1 = 300; P1 = 5 {bar}\nP2 = 4 {bar}");
    let hint = |n: &str| m.vars[m.var(n).unwrap() as usize].unit_hint.clone();
    assert_eq!((hint("T1"), hint("P1"), hint("P2")), (None, Some("bar".into()), Some("bar".into())));
}

/// CoolProp does not normalise the fractions of a mixture.
#[test]
fn mixture_fractions_are_normalised() {
    let h = |f: &str| value(&model(&format!("$UnitSystem Eng\nh = enthalpy('{f}', T=20, P=10)")), "h");
    let (a, b) = (h("Methane[90]&Ethane[10]"), h("Methane[0.9]&Ethane[0.1]"));
    assert!((a / b - 1.0).abs() < 1e-9, "{a} {b}");
}

/// A study cannot vary a variable that lays out the equations.
#[test]
fn a_study_cannot_vary_a_range() {
    let m = model("N = 3\nM = N + 1\nDuplicate i = 1, M\nT[i] = i*k\nEnd\nk = 2\nS = Sum(T[i], i=1, M)");
    let (n, k, s) = (m.var("N").unwrap(), m.var("k").unwrap(), m.var("S").unwrap());
    let o = SolveOptions::default();
    let e = parametric(&m, &[n], &[vec![3.0], vec![5.0]], &o, None).unwrap_err();
    assert!(e.contains("N sets"), "{e}");
    assert!(goal_seek(&m, n, s, 30.0, &o, None).is_err());
    // unchanged, or another variable
    assert!(parametric(&m, &[n], &[vec![3.0]], &o, None).is_ok());
    assert_eq!(parametric(&m, &[k], &[vec![1.0]], &o, None).unwrap()[0].x[s as usize], 10.0);
}

/// A huge range typed by mistake took all the memory.
#[test]
fn huge_ranges_are_errors() {
    for src in ["Q = Sum(i, i=1, 1e300)", "Q = Sum(i, i=1, 5000000)", "Duplicate i = 1, 100000\nDuplicate j = 1, 100000\nEnd\nEnd", "Duplicate i = -1e30, 1e30\nEnd"] {
        assert!(model(src).has_errors(), "{src}");
    }
    check("Q = Sum(i, i=1, 1000)", "Q", 500500.0);
    check("Q = Sum(i, i=1, 0)", "Q", 0.0);
}

#[test]
fn text_files_in_other_encodings() {
    assert_eq!(read_text(b"\xef\xbb\xbfT;h"), "T;h");
    assert_eq!(read_text(b"// presi\xf3n"), "// presión");
    let mut o = CompileOptions { unit_system: Some(UnitSystem::si()), ..Default::default() };
    o.files = Files::new(|n| (n == "t.csv").then(|| read_text(b"\xef\xbb\xbfx,y\n1,10\n2,20\n")));
    let m = compile("y = interpolate1('t.csv', 'x', 'y', x=1.5)", &o);
    assert_eq!(value(&m, "y"), 15.0);
}
