//! Values typed in a chart (a bar, a slice, a Sankey flow, a stream of a
//! composite curve): a number, a variable of the solution (`W_net`,
//! `h[3]`) or an arithmetic expression of them (`W_PT - W_MC`,
//! `T_0*(s[2] - s[1])*m[1]`), evaluated on the solution in the display
//! units. Variables of one quantity are all taken in the unit of the first
//! (`W_1` in kW and `W_2` in MW are added in kW).
//!
//! Grammar (precedence climbing): `+ -` < `* /` < unary `-` < `^` (right
//! associative); functions `abs, sqrt, exp, ln, log10, min, max`;
//! constants `pi`. A lone variable keeps its unit, which charts show next
//! to the value.

use crate::analysis::Analysis;
use dfcore::units::Unit;
use std::collections::HashMap;

/// Where the variables of an expression come from.
pub struct Scope<'a> {
    pub analysis: &'a Analysis,
    pub display_units: &'a HashMap<String, String>,
    /// Unit each quantity is evaluated in: the axis' when it has one
    /// ([`Scope::axis`]), else that of the first variable of the quantity.
    /// The values of a chart share a scale and the terms of a sum an unit,
    /// whatever unit each variable is shown in on its own.
    units: std::cell::RefCell<Vec<Unit>>,
}

impl<'a> Scope<'a> {
    pub fn new(analysis: &'a Analysis, display_units: &'a HashMap<String, String>) -> Self {
        Scope { analysis, display_units, units: Default::default() }
    }
    /// Evaluate variables of `unit`'s quantity in `unit`.
    pub fn axis(self, unit: &Unit) -> Self {
        self.units.borrow_mut().push(unit.clone());
        self
    }
}

impl Scope<'_> {
    /// Value of a variable and its unit: its display unit, or the one this
    /// scope already uses for the quantity.
    pub fn var(&self, name: &str) -> Result<(f64, String), String> {
        let m = &self.analysis.model;
        let Some(v) = m.var(name) else { return Err(format!("unknown variable '{name}'")) };
        let Some(sol) = &self.analysis.solution else { return Err("no solution: solve the model".into()) };
        if !sol.known[v as usize] {
            return Err(format!("'{name}' is not solved"));
        }
        let (mu, mut du) = crate::studies_ui::conv(m, self.display_units, v);
        if !du.dim.is_none() {
            let mut units = self.units.borrow_mut();
            match units.iter().find(|u| crate::studies_ui::same_quantity(m, u, &du)) {
                Some(u) => du = u.clone(),
                None => units.push(du.clone()),
            }
        }
        Ok((mu.convert(sol.x[v as usize], &du), du.symbol))
    }

    /// Value of an expression and the unit when it is a single variable.
    pub fn eval(&self, src: &str) -> Result<(f64, String), String> {
        let toks = lex(src)?;
        if toks.is_empty() {
            return Err("empty".into());
        }
        let mut p = P { t: &toks, i: 0, s: self, unit: None, vars: 0 };
        let v = p.sum()?;
        if p.i != toks.len() {
            return Err(format!("unexpected '{}'", toks[p.i].text()));
        }
        let unit = if p.vars == 1 && toks.len() <= 4 { p.unit.unwrap_or_default() } else { String::new() };
        Ok((v, unit))
    }

    /// Value only (NaN when it cannot be evaluated).
    pub fn num(&self, src: &str) -> f64 {
        self.eval(src).map(|r| r.0).unwrap_or(f64::NAN)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Id(String),
    Op(char),
}

impl Tok {
    fn text(&self) -> String {
        match self {
            Tok::Num(v) => v.to_string(),
            Tok::Id(s) => s.clone(),
            Tok::Op(c) => c.to_string(),
        }
    }
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            if i < b.len() && (b[i] == 'e' || b[i] == 'E') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '-' || *d == '+') {
                i += 2;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let t: String = b[st..i].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| format!("bad number '{t}'"))?));
        } else if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '#' || b[i] == '$') {
                i += 1;
            }
            let mut id: String = b[st..i].iter().collect();
            // an array element: name[3] or name[1,2]
            if i < b.len() && b[i] == '[' {
                let st2 = i;
                while i < b.len() && b[i] != ']' {
                    i += 1;
                }
                if i == b.len() {
                    return Err("missing ']'".into());
                }
                i += 1;
                id.extend(b[st2..i].iter().filter(|c| !c.is_whitespace()));
            }
            out.push(Tok::Id(id));
        } else if "+-*/^(),".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else if c == '\u{2212}' {
            out.push(Tok::Op('-'));
            i += 1;
        } else {
            return Err(format!("unexpected '{c}'"));
        }
    }
    Ok(out)
}

struct P<'a, 'b> {
    t: &'a [Tok],
    i: usize,
    s: &'a Scope<'b>,
    unit: Option<String>,
    vars: usize,
}

impl P<'_, '_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn op(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Op(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.prod()?;
        loop {
            if self.op('+') {
                v += self.prod()?;
            } else if self.op('-') {
                v -= self.prod()?;
            } else {
                return Ok(v);
            }
        }
    }
    fn prod(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            if self.op('*') {
                v *= self.unary()?;
            } else if self.op('/') {
                v /= self.unary()?;
            } else {
                return Ok(v);
            }
        }
    }
    fn unary(&mut self) -> Result<f64, String> {
        if self.op('-') {
            return Ok(-self.unary()?);
        }
        if self.op('+') {
            return self.unary();
        }
        self.pow()
    }
    fn pow(&mut self) -> Result<f64, String> {
        let b = self.atom()?;
        if self.op('^') {
            let e = self.unary()?;
            return Ok(b.powf(e));
        }
        Ok(b)
    }
    fn atom(&mut self) -> Result<f64, String> {
        let Some(t) = self.peek().cloned() else { return Err("unexpected end".into()) };
        self.i += 1;
        match t {
            Tok::Num(v) => Ok(v),
            Tok::Op('(') => {
                let v = self.sum()?;
                if !self.op(')') {
                    return Err("missing ')'".into());
                }
                Ok(v)
            }
            Tok::Id(name) => {
                if self.op('(') {
                    let mut args = vec![self.sum()?];
                    while self.op(',') {
                        args.push(self.sum()?);
                    }
                    if !self.op(')') {
                        return Err("missing ')'".into());
                    }
                    let one = |f: fn(f64) -> f64| if args.len() == 1 { Ok(f(args[0])) } else { Err(format!("{name} takes one argument")) };
                    return match name.to_lowercase().as_str() {
                        "abs" => one(f64::abs),
                        "sqrt" => one(f64::sqrt),
                        "exp" => one(f64::exp),
                        "ln" => one(f64::ln),
                        "log10" => one(f64::log10),
                        "min" => Ok(args.iter().copied().fold(f64::INFINITY, f64::min)),
                        "max" => Ok(args.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
                        _ => Err(format!("unknown function '{name}'")),
                    };
                }
                if name.eq_ignore_ascii_case("pi") && self.s.analysis.model.var(&name).is_none() {
                    return Ok(std::f64::consts::PI);
                }
                let (v, u) = self.s.var(&name)?;
                self.vars += 1;
                self.unit = Some(u);
                Ok(v)
            }
            Tok::Op(c) => Err(format!("unexpected '{c}'")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solved(text: &str) -> Analysis {
        crate::analysis::run(crate::analysis::Request {
            gen: 1,
            text: text.into(),
            opts: Default::default(),
            solve: true,
            solve_opts: Default::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        })
    }

    #[test]
    fn arithmetic_and_variables() {
        let a = solved("a = 2\nb = 3\nx[1] = 5\n");
        let du = HashMap::new();
        let s = Scope::new(&a, &du);
        assert_eq!(s.eval("1 + 2*3").unwrap().0, 7.0);
        assert_eq!(s.eval("-2^2").unwrap().0, -4.0);
        assert_eq!(s.eval("2^3^2").unwrap().0, 512.0);
        assert_eq!(s.eval("a*b - x[1]").unwrap().0, 1.0);
        assert_eq!(s.eval("max(a, b, 1) + abs(-1)").unwrap().0, 4.0);
        assert_eq!(s.eval("(a+b)/2").unwrap().0, 2.5);
        assert!(s.eval("nope + 1").is_err());
        assert!(s.eval("(1").is_err());
        assert!(s.num("1 +").is_nan());
    }
}
