//! Lowering of the AST into a flat [`Model`]: `Duplicate` blocks and `Sum`
//! are unrolled, array elements become scalar variables (`T[3]`), numeric
//! literals with units are converted to the model unit system, and each
//! equation becomes a differentiable tape of its residual `lhs - rhs`.

use crate::ast::*;
use crate::funcs::{CompiledFunc, Expr1, FuncCell, IStmt, UserFn};
use crate::lexer::Span;
use crate::parser::{canon, parse, Diagnostic, Severity};
use crate::props::{self, Key, PropCall, RawCall, RawKind};
use crate::tape::{Op, Tape, VarId, F1, F2};
use crate::units::{parse_unit, parse_unit_known, Dim, Unit, UnitCtx, UnitSystem};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, serde::Serialize)]
pub struct VarInfo {
    /// Canonical key, e.g. `t[3]`.
    pub name: String,
    /// As first written by the user, e.g. `T[3]`.
    pub display: String,
    /// Canonical array base (`t`) — equals `name` for scalars.
    pub base: String,
    pub index: Vec<i64>,
    /// Unit hint from a literal (`= 10 [bar]`), a trailing `{kJ/kg}` comment
    /// or a `$Units` directive.
    pub unit_hint: Option<String>,
    /// First line where the variable appears.
    pub line: u32,
}

#[derive(Debug, Clone)]
pub struct Equation {
    pub tape: Tape,
    pub root: u32,
    pub lhs: u32,
    pub rhs: u32,
    pub vars: Vec<VarId>,
    /// Newton form of the residual with top-level denominators cleared
    /// (`a = b/c` -> `a*c - b`), which removes poles and makes many
    /// implicit equations linear in their unknown. Same as `root` when no
    /// division is present.
    pub nroot: u32,
    pub nlhs: u32,
    pub nrhs: u32,
    /// Top-level additive terms of both sides (original / Newton form);
    /// the residual is scaled by the largest term magnitude so that
    /// balances such as `0 = m1*h1 - m2*h2` get a meaningful relative error.
    pub terms: Vec<u32>,
    pub nterms: Vec<u32>,
    /// Dimensions of literals written with a unit (`10 [bar]`).
    pub const_dims: Vec<(u32, Dim)>,
    pub span: Span,
    /// Source text (after unrolling, loop indices are shown in `label`).
    pub text: String,
    pub label: String,
}

#[derive(Debug, Clone, Default)]
pub struct Model {
    /// String variables and constants by canonical name (`f$` → `R134a`).
    pub strings: HashMap<String, String>,
    pub vars: Vec<VarInfo>,
    pub var_index: HashMap<String, VarId>,
    pub eqs: Vec<Equation>,
    pub unit_system: UnitSystem,
    pub guesses: HashMap<VarId, f64>,
    pub bounds: HashMap<VarId, (f64, f64)>,
    pub display_units: HashMap<VarId, String>,
    pub diagnostics: Vec<Diagnostic>,
    pub funcs: Vec<Arc<FuncCell>>,
    /// `$Control` loops (vary, target equation)
    pub controls: Vec<ControlSpec>,
    /// Inferred physical dimension of every variable (see `dims.rs`).
    pub var_dims: Vec<Option<Dim>>,
    /// Equations whose additive terms have inconsistent dimensions.
    pub unit_conflicts: Vec<u32>,
    /// Physical range implied by the use of each variable as a property
    /// argument (`P=P[1]`: absolute pressure; `x=x[2]`: quality, ...).
    pub var_kinds: Vec<Option<crate::funcs::ArgKind>>,
    /// Variables whose entry in `bounds` was set automatically from
    /// `var_kinds` (not by `$Bounds`).
    pub auto_bounds: std::collections::HashSet<VarId>,
    /// Custom units of the script (see [`UnitCtx`]); unit text about this
    /// model is parsed with them in effect ([`Model::with_units`]).
    pub units: Arc<UnitCtx>,
    /// Custom base units used without a `$CustomUnits` declaration, in order
    /// of first use (the editor offers to declare them).
    pub undeclared_units: Vec<String>,
    /// Variables set to a constant that the script also uses to lay out its
    /// equations (`Duplicate` and `Sum` ranges, array indices), directly or
    /// through other constants. Their value is fixed when the script is
    /// compiled, so a study cannot vary them.
    pub structural: std::collections::HashSet<VarId>,
}

#[derive(Debug, Clone)]
pub struct ControlSpec {
    pub vary: Vec<String>,
    pub target: String,
    pub span: Span,
}

impl Model {
    pub fn var(&self, name: &str) -> Option<VarId> {
        self.var_index.get(&canon(name)).copied()
    }
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.severity == Severity::Error)
    }
    /// Unit in which a variable is displayed and the conversion from its
    /// model value.
    pub fn display_unit(&self, v: VarId) -> Option<(Unit, Unit)> {
        self.with_units(|| self.display_unit_in(v))
    }
    /// Run `f` with this model's custom units in effect for `parse_unit`.
    pub fn with_units<R>(&self, f: impl FnOnce() -> R) -> R {
        crate::units::with_ctx(&self.units, f)
    }
    /// Parse a unit with this model's custom units.
    pub fn parse_unit(&self, text: &str) -> Result<Unit, String> {
        self.with_units(|| parse_unit(text))
    }
    fn display_unit_in(&self, v: VarId) -> Option<(Unit, Unit)> {
        if let Some(s) = self.display_units.get(&v).or(self.vars[v as usize].unit_hint.as_ref()) {
            if let Ok(du) = parse_unit(s) {
                let mu = self.unit_system.angle_unit(&du).unwrap_or_else(|| self.unit_system.unit_for(du.dim));
                return Some((mu, du));
            }
        }
        let d = (*self.var_dims.get(v as usize)?)?;
        let mu = self.unit_system.unit_for(d);
        Some((mu.clone(), mu))
    }
    /// Dimension of a variable (declared or inferred).
    pub fn var_dim(&self, v: VarId) -> Option<Dim> {
        if let Some(s) = self.display_units.get(&v).or(self.vars[v as usize].unit_hint.as_ref()) {
            if let Ok(du) = self.parse_unit(s) {
                return Some(du.dim);
            }
        }
        *self.var_dims.get(v as usize)?
    }
}

#[derive(Debug, Clone)]
pub struct CompileOptions {
    pub unit_system: Option<UnitSystem>,
    /// Validate fluid names against CoolProp at compile time.
    pub check_fluids: bool,
    /// Files the script names (`$Include`, lookup tables).
    pub files: Files,
}

impl Default for CompileOptions {
    fn default() -> Self {
        CompileOptions { unit_system: None, check_fluids: true, files: Files::default() }
    }
}

/// Text of the files a script names (`$Include lib.dfs`, `interpolate('data.csv', ...)`),
/// by name: the files attached to a project, or the files next to the script.
#[derive(Clone, Default)]
pub struct Files(pub Option<Arc<dyn Fn(&str) -> Option<String> + Send + Sync>>);

impl Files {
    pub fn new(f: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Files {
        Files(Some(Arc::new(f)))
    }
    /// Files in a directory (and its parent's names relative to it).
    pub fn dir(dir: std::path::PathBuf) -> Files {
        Files::new(move |name| std::fs::read(dir.join(name)).ok().map(|b| read_text(&b)))
    }
    /// Text of a file, trying `name` as written, then with `.csv`, `.txt`, `.dfs`.
    pub fn read(&self, name: &str) -> Option<String> {
        let f = self.0.as_ref()?;
        let name = name.trim().trim_matches(['\'', '"']);
        f(name).or_else(|| [".csv", ".txt", ".dfs", ".lib"].iter().find_map(|e| f(&format!("{name}{e}"))))
    }
}

/// Text of a file: UTF-8, or Windows-1252 (what Windows editors call ANSI)
/// when it is not valid UTF-8, without the byte order mark.
pub fn read_text(bytes: &[u8]) -> String {
    let t = crate::ees::cp1252(bytes);
    match t.strip_prefix('\u{feff}') {
        Some(r) => r.to_string(),
        None => t,
    }
}

impl std::fmt::Debug for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Files({})", if self.0.is_some() { "set" } else { "none" })
    }
}

const MAX_UNROLL: i64 = 1_000_000;
/// Iterations of all `Sum` / `Product` calls of a script together.
const MAX_UNROLL_SUM: i64 = 10_000_000;

struct Builder<'s> {
    src: &'s str,
    m: Model,
    consts: HashMap<String, f64>,
    func_map: HashMap<String, Arc<FuncCell>>,
    opts: CompileOptions,
    /// String variables and constants (`F$ = 'R134a'`, `$Constant F#$ = 'Air'`), by canonical name
    strings: HashMap<String, String>,
    /// `Module` / `Subprogram` definitions, and how many times each was instantiated
    modules: HashMap<String, Arc<ModuleDef>>,
    module_uses: HashMap<String, usize>,
    module_depth: usize,
    /// Lookup tables read so far, by name
    tables: HashMap<String, Arc<crate::lookup::Table>>,
    /// `$Constant N# = 12 [kg]`: value in model units and its dimension
    user_consts: HashMap<String, (f64, Option<Dim>)>,
    /// `a = b - c/d [bar]`: (equation index, unit, span)
    eq_units: Vec<(usize, String, Span)>,
    /// `in_unit(P, MPa)` on a bare variable: (variable, unit, call), checked
    /// against the variable's inferred dimension after unit inference
    unit_args: Vec<(VarId, crate::units::Unit, String, Span)>,
    /// Constants of the script used in a range or an index, and the
    /// constants each constant is computed from (see [`Model::structural`])
    layout_consts: std::cell::RefCell<HashSet<String>>,
    const_deps: HashMap<String, Vec<String>>,
    /// Iterations of `Sum` / `Product` and `Duplicate` written out so far
    unrolled: i64,
    unrolled_dup: i64,
}

fn err(msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic { msg: msg.into(), span, severity: Severity::Error }
}

/// Parse and compile a script.
pub fn compile(src: &str, opts: &CompileOptions) -> Model {
    let (full, included, mut extra) = with_includes(src, &opts.files);
    if included.is_empty() {
        let pr = parse(src);
        let mut m = compile_program(src, &pr.program, pr.diagnostics, opts);
        m.diagnostics.extend(extra);
        return m;
    }
    let pr = parse(&full);
    let mut m = compile_program(&full, &pr.program, pr.diagnostics, opts);
    // messages about an included file point at its `$Include` line
    for d in m.diagnostics.iter_mut() {
        if d.span.start >= src.len() {
            if let Some((name, at, r)) = included.iter().find(|(_, _, r)| r.contains(&d.span.start)) {
                let line = full[r.start..d.span.start].bytes().filter(|b| *b == b'\n').count() + 1;
                d.msg = format!("{name}, line {line}: {}", d.msg);
                d.span = *at;
            }
        }
    }
    m.diagnostics.append(&mut extra);
    m
}

/// The script with the files of its `$Include` lines appended (one level,
/// as in EES), the included ranges, and messages about missing files.
#[allow(clippy::type_complexity)]
fn with_includes(src: &str, files: &Files) -> (String, Vec<(String, Span, std::ops::Range<usize>)>, Vec<Diagnostic>) {
    let mut full = src.to_string();
    let mut inc = Vec::new();
    let mut diags = Vec::new();
    let mut at = 0;
    for (k, line) in src.split_inclusive('\n').enumerate() {
        let start = at;
        at += line.len();
        let t = line.trim();
        if !t.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("$include")) {
            continue;
        }
        let name = t[8..].split(['{', '"']).next().unwrap_or("").split("//").next().unwrap_or("").trim().to_string();
        let off = line.len() - line.trim_start().len();
        let span = Span { start: start + off, end: start + off + t.len(), line: k as u32 + 1 };
        match files.read(&name) {
            Some(text) if text.lines().any(|l| l.trim_start().to_ascii_lowercase().starts_with("$include")) => {
                diags.push(err(format!("{name}: an included file cannot include other files"), span));
            }
            Some(text) => {
                full.push('\n');
                let s = full.len();
                full.push_str(&text);
                full.push('\n');
                inc.push((name, span, s..full.len()));
            }
            None => diags.push(err(format!("cannot find the file '{name}' (attach it to the project, or put it next to the script)"), span)),
        }
    }
    (full, inc, diags)
}

pub fn compile_program(src: &str, prog: &Program, diags: Vec<Diagnostic>, opts: &CompileOptions) -> Model {
    let (ctx, found) = custom_units(src, prog);
    let ctx = Arc::new(ctx);
    let mut m = crate::units::with_ctx(&ctx, || compile_program_in(src, prog, diags, opts));
    let mut seen = std::collections::HashSet::new();
    for (tok, span) in found {
        if ctx.declared.contains(&tok) || !seen.insert(tok.clone()) {
            continue;
        }
        let root = crate::units::with_ctx(&ctx, || parse_unit(&tok).ok()).and_then(|u| u.dim.1.iter().next().map(|(id, _)| crate::units::custom_name(id))).unwrap_or(tok.clone());
        match crate::units::suggest_builtin(&tok) {
            Some(s) => m.diagnostics.push(Diagnostic {
                msg: format!("'{tok}' is not a built-in unit and is taken as a custom unit; did you mean '{s}'?"),
                span,
                severity: Severity::Warning,
            }),
            None if !m.undeclared_units.contains(&root) => m.diagnostics.push(Diagnostic {
                msg: if root == tok {
                    format!("custom unit '{tok}' (not a built-in unit; declare it with $CustomUnits)")
                } else {
                    format!("custom unit '{root}' in '{tok}' (not a built-in unit; declare it with $CustomUnits)")
                },
                span,
                severity: Severity::Info,
            }),
            None => {}
        }
        if !m.undeclared_units.contains(&root) && !ctx.declared.contains(&root) {
            m.undeclared_units.push(root);
        }
    }
    m.units = ctx;
    m
}

/// The custom units of a script: tokens declared with `$CustomUnits` and the
/// non-built-in tokens of every unit written in it (`[...]` after numbers
/// and equations, `$Units`), with where each is first used.
fn custom_units(src: &str, prog: &Program) -> (UnitCtx, Vec<(String, Span)>) {
    let mut ctx = UnitCtx::default();
    for s in &prog.stmts {
        if let Stmt::Directive { name, args, .. } = s {
            if name == "customunits" {
                ctx.declared.extend(args.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).map(str::to_string));
            }
        }
    }
    let mut found = Vec::new();
    let mut add = |text: &str, span: Span, ctx: &mut UnitCtx| {
        for t in crate::units::custom_tokens(text, &ctx.declared) {
            ctx.tokens.insert(t.clone());
            found.push((t, span));
        }
    };
    for t in crate::lexer::lex(src).tokens {
        if let crate::lexer::Tok::Unit(u) = &t.tok {
            add(u, t.span, &mut ctx);
        }
    }
    // the unit argument of in_unit(x, unit) and from_unit(y, unit)
    for (start, text) in unit_call_args(src) {
        add(&text, Span { start, end: start + text.len(), line: src[..start].matches('\n').count() as u32 + 1 }, &mut ctx);
    }
    for s in &prog.stmts {
        if let Stmt::Directive { name, args, span } = s {
            if name == "units" {
                for item in split_top(args) {
                    if let Some((_, u)) = item.split_once('=') {
                        add(u.trim(), *span, &mut ctx);
                    }
                }
            }
        }
    }
    (ctx, found)
}

/// Unit text of the last argument of every `in_unit(...)` / `from_unit(...)`
/// call of a script, with its byte offset.
fn unit_call_args(src: &str) -> Vec<(usize, String)> {
    let lower = src.to_ascii_lowercase();
    let mut out = Vec::new();
    for f in ["in_unit", "from_unit"] {
        let mut from = 0;
        while let Some(k) = lower[from..].find(f) {
            let at = from + k;
            from = at + f.len();
            if at > 0 && matches!(lower.as_bytes()[at - 1], b'a'..=b'z' | b'0'..=b'9' | b'_') {
                continue; // part of a longer name
            }
            let rest = &src[from..];
            let Some(open) = rest.find(|c: char| !c.is_whitespace()) else { continue };
            if !rest[open..].starts_with('(') {
                continue;
            }
            let (mut depth, mut comma, mut end) = (0i32, None, None);
            for (i, c) in rest[open..].char_indices() {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(open + i);
                            break;
                        }
                    }
                    ',' if depth == 1 => comma = Some(open + i),
                    '\n' => break,
                    _ => {}
                }
            }
            if let (Some(c), Some(e)) = (comma, end) {
                let raw = &rest[c + 1..e];
                let t = raw.trim().trim_matches(['\'', '"']);
                if !t.is_empty() {
                    let off = from + c + 1 + raw.find(t).unwrap_or(0);
                    out.push((off, t.to_string()));
                }
            }
        }
    }
    out
}

fn compile_program_in(src: &str, prog: &Program, diags: Vec<Diagnostic>, opts: &CompileOptions) -> Model {
    let mut b = Builder {
        src,
        m: Model::default(),
        consts: HashMap::new(),
        func_map: HashMap::new(),
        opts: opts.clone(),
        strings: HashMap::new(),
        user_consts: HashMap::new(),
        tables: HashMap::new(),
        modules: HashMap::new(),
        module_uses: HashMap::new(),
        module_depth: 0,
        eq_units: Vec::new(),
        unit_args: Vec::new(),
        layout_consts: Default::default(),
        const_deps: HashMap::new(),
        unrolled: 0,
        unrolled_dup: 0,
    };
    b.m.diagnostics = diags;
    b.m.unit_system = opts.unit_system.clone().unwrap_or_default();
    // 1. unit system directive (affects literal conversion)
    for s in &prog.stmts {
        if let Stmt::Directive { name, args, span } = s {
            if name == "unitsystem" {
                match UnitSystem::from_directive(args) {
                    Ok(us) => b.m.unit_system = us,
                    Err(e) => b.m.diagnostics.push(err(e, *span)),
                }
            }
        }
    }
    // 1b. string variables and $Constant: known before functions and equations
    for s in &prog.stmts {
        match s {
            Stmt::Equation { lhs: Expr::Var { name, idx, .. }, rhs: Expr::Str { value, .. }, span, .. } if idx.is_empty() => {
                if name.ends_with('$') {
                    b.strings.insert(name.clone(), value.clone());
                } else {
                    b.m.diagnostics.push(err(format!("'{name}' holds text: a string variable name ends with $ (e.g. {name}$)"), *span));
                }
            }
            Stmt::Directive { name, args, span } if name == "constant" => b.constant(args, *span),
            _ => {}
        }
    }
    // `A$ = B$`: copies, in any order
    let copies: Vec<(&String, &String, Span)> = prog
        .stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Equation { lhs: Expr::Var { name, idx, .. }, rhs: Expr::Var { name: from, idx: i2, .. }, span, .. }
                if idx.is_empty() && i2.is_empty() && name.ends_with('$') && from.ends_with('$') =>
            {
                Some((name, from, *span))
            }
            _ => None,
        })
        .collect();
    for _ in 0..=copies.len() {
        for (to, from, _) in &copies {
            if let Some(v) = b.strings.get(&canon(from)).cloned() {
                b.strings.insert((*to).clone(), v);
            }
        }
    }
    for (to, from, span) in &copies {
        if !b.strings.contains_key(*to) {
            b.m.diagnostics.push(err(format!("string variable {from} is not set (write {from} = 'text')"), *span));
        }
    }
    // 2. register functions (late-bound so they may call each other)
    for f in &prog.funcs {
        if b.func_map.contains_key(&f.name) {
            b.m.diagnostics.push(err(format!("function '{}' defined twice", f.display), f.span));
            continue;
        }
        let cell = Arc::new(FuncCell::new(f.display.clone(), Some(f.clone())));
        b.func_map.insert(f.name.clone(), cell.clone());
        b.m.funcs.push(cell);
    }
    for f in &prog.funcs {
        if let Err(d) = b.compile_func(f) {
            b.m.diagnostics.push(d);
        }
    }
    for m in &prog.modules {
        if b.func_map.contains_key(&m.name) || b.modules.contains_key(&m.name) {
            b.m.diagnostics.push(err(format!("'{}' is defined twice", m.display), m.span));
            continue;
        }
        b.modules.insert(m.name.clone(), Arc::new(m.clone()));
    }
    // 3. constants usable in indices / Duplicate bounds
    b.discover_consts(&prog.stmts);
    // 4. equations
    let env = HashMap::new();
    for s in &prog.stmts {
        b.stmt(s, &env);
    }
    b.mark_structural();
    // 5. remaining directives
    for s in &prog.stmts {
        if let Stmt::Directive { name, args, span } = s {
            b.directive(name, args, *span);
        }
    }
    // 5b. equation units: the unit belongs to the variable the equation
    // computes, from the same matching the solver uses (no fixed variables)
    if !b.eq_units.is_empty() {
        let ev: Vec<&[VarId]> = b.m.eqs.iter().map(|e| e.vars.as_slice()).collect();
        let st = crate::structure::analyze(b.m.vars.len(), &ev, &vec![false; b.m.vars.len()]);
        for (e, u, span) in std::mem::take(&mut b.eq_units) {
            match st.eq_match.get(e).copied().flatten() {
                Some(v) => b.m.vars[v as usize].unit_hint = Some(u),
                None => b.m.diagnostics.push(Diagnostic {
                    msg: format!("[{u}]: this equation does not compute a variable (it checks or over-specifies the model); the unit is ignored"),
                    span,
                    severity: Severity::Warning,
                }),
            }
        }
    }
    // 5c. `[mPa]`, `[mW]`, `[mJ]`: units ignore case, so these are mega
    for t in crate::lexer::lex(src).tokens {
        let crate::lexer::Tok::Unit(u) = &t.tok else { continue };
        if let Some((w, mega, milli)) = crate::units::read_as_mega(u) {
            b.m.diagnostics.push(Diagnostic {
                msg: format!("[{u}]: {w} is read as {mega} (units ignore case); write {mega}, or 0.001 {milli} for the small unit"),
                span: t.span,
                severity: Severity::Warning,
            });
        }
    }
    b.m.strings = std::mem::take(&mut b.strings);
    // 6. unit inference
    let (dims, conflicts) = crate::dims::infer(&b.m);
    b.m.var_dims = dims;
    b.m.unit_conflicts = conflicts;
    // products of model units that are not the model unit of their result
    // (bar·m³/kg is 100 kJ/kg): the number is silently off by a factor
    for (e, r) in crate::dims::incoherent(&b.m) {
        let eq = &b.m.eqs[e as usize];
        let (how, k) = if r > 1.0 { ("small", r) } else { ("large", 1.0 / r) };
        b.m.diagnostics.push(Diagnostic {
            msg: format!(
                "unit factor: a term of this equation is built from model units whose product is not the model unit of its quantity \
                 (e.g. m^3/kg × bar is 100 kJ/kg, m²/s² is 0.001 kJ/kg), so its number is {k:.6} times too {how}. \
                 Multiply it by {r:.6} (convert(from, to) gives such factors) or compute it with in_unit/from_unit"
            ),
            span: eq.span,
            severity: Severity::Warning,
        });
    }
    // T^3, T^4 of a temperature in a °C or °F model: radiation needs the
    // absolute temperature, abstemp(T)
    if b.m.unit_system.unit_for(Dim::TEMP).offset != 0.0 {
        let tu = b.m.unit_system.unit_for(Dim::TEMP).symbol;
        let mut warned = std::collections::HashSet::new();
        for eq in &b.m.eqs {
            for op in &eq.tape.ops {
                let Op::F2(F2::Pow, a, e) = op else { continue };
                let (Op::Var(v), Op::Const(k)) = (&eq.tape.ops[*a as usize], &eq.tape.ops[*e as usize]) else { continue };
                let delta = b.m.display_units.get(v).or(b.m.vars[*v as usize].unit_hint.as_ref()).is_some_and(|u| crate::units::is_delta_symbol(u));
                if *k >= 3.0 && !delta && b.m.var_dims.get(*v as usize).copied().flatten() == Some(Dim::TEMP) && warned.insert((*v, eq.span.start)) {
                    let name = &b.m.vars[*v as usize].display;
                    b.m.diagnostics.push(Diagnostic {
                        msg: format!("{name}^{k}: {name} is in {tu} (model units), not an absolute temperature; for radiation and other laws in absolute temperature write abstemp({name})^{k}"),
                        span: eq.span,
                        severity: Severity::Warning,
                    });
                }
            }
        }
    }
    // a variable passed to in_unit/from_unit with a unit of another quantity
    for (v, u, f, span) in std::mem::take(&mut b.unit_args) {
        if let Some(d) = b.m.var_dims.get(v as usize).copied().flatten() {
            if d != u.dim {
                let mu = b.m.unit_system.unit_for(d);
                b.m.diagnostics.push(Diagnostic {
                    msg: format!(
                        "{f}({}, {}): {} is in {} (model units), which cannot be converted to {}; the result is not meaningful",
                        b.m.vars[v as usize].display, u.symbol, b.m.vars[v as usize].display, mu.symbol, u.symbol
                    ),
                    span,
                    severity: Severity::Warning,
                });
            }
        }
    }
    // 7. physical ranges from property arguments, and safe bounds from them
    b.m.var_kinds = var_kinds(&b.m);
    for (v, k) in b.m.var_kinds.iter().enumerate() {
        let v = v as VarId;
        if let Some(k) = k {
            if !b.m.bounds.contains_key(&v) {
                b.m.bounds.insert(v, crate::solver::kind_bounds(*k, &b.m.unit_system));
                b.m.auto_bounds.insert(v);
            }
        }
    }
    b.m
}

/// Range implied for each variable that is passed directly (not inside an
/// expression) as an argument of a property function. At any solution the
/// call must evaluate, so the variable lies in that range: bounds derived
/// from it never exclude a valid solution. Conflicting uses give no kind.
fn var_kinds(m: &Model) -> Vec<Option<crate::funcs::ArgKind>> {
    let mut kinds: Vec<Option<Option<crate::funcs::ArgKind>>> = vec![None; m.vars.len()];
    for eq in &m.eqs {
        let t = &eq.tape;
        for op in &t.ops {
            let Op::Ext(f, s, l) = op else { continue };
            let ak = f.arg_kinds();
            for (i, k) in ak.iter().enumerate().take(*l as usize) {
                let Some(k) = k else { continue };
                let node = t.args[(*s as usize) + i] as usize;
                if let Op::Var(v) = t.ops[node] {
                    let slot = &mut kinds[v as usize];
                    *slot = match *slot {
                        None => Some(Some(*k)),
                        Some(Some(prev)) if prev == *k => Some(Some(prev)),
                        _ => Some(None),
                    };
                }
            }
        }
    }
    kinds.into_iter().map(|k| k.flatten()).collect()
}

impl<'s> Builder<'s> {
    // ------------------------------------------------------------ constants
    fn discover_consts(&mut self, stmts: &[Stmt]) {
        loop {
            let mut changed = false;
            for s in stmts {
                if let Stmt::Equation { lhs, rhs, .. } = s {
                    for (a, b) in [(lhs, rhs), (rhs, lhs)] {
                        if let Expr::Var { .. } = a {
                            if let Ok(key) = self.var_key(a, &HashMap::new()) {
                                if !self.consts.contains_key(&key.0) {
                                    if let Some(v) = self.const_eval(b, &HashMap::new()) {
                                        let mut used = Vec::new();
                                        self.consts_in(b, &HashMap::new(), &mut used);
                                        self.const_deps.insert(key.0.clone(), used);
                                        self.consts.insert(key.0, v);
                                        changed = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// `$Constant Name# = value [unit]` or `$Constant Name#$ = 'text'`.
    fn constant(&mut self, args: &str, span: Span) {
        let Some((lhs, text)) = args.split_once('=') else {
            self.m.diagnostics.push(err("expected `$Constant Name# = value`", span));
            return;
        };
        let name = canon(lhs.trim());
        if !name.ends_with('#') && !name.ends_with("#$") {
            self.m.diagnostics.push(err(format!("a constant name ends with # (e.g. {}#)", lhs.trim()), span));
            return;
        }
        if builtin_const(&name, &self.m.unit_system).is_some() {
            self.m.diagnostics.push(err(format!("{} is a built-in constant; give the constant another name", lhs.trim()), span));
            return;
        }
        let pr = parse(&format!("__x = {}", text.trim()));
        match pr.program.stmts.first() {
            Some(Stmt::Equation { rhs: Expr::Str { value, .. }, .. }) if name.ends_with('$') => {
                self.strings.insert(name, value.clone());
            }
            Some(Stmt::Equation { rhs, .. }) if !name.ends_with('$') && pr.diagnostics.is_empty() => match self.const_eval(rhs, &HashMap::new()) {
                Some(v) => {
                    let dim = match rhs {
                        Expr::Num { unit: Some(u), .. } => parse_unit(u).ok().map(|u| u.dim),
                        _ => None,
                    };
                    self.user_consts.insert(name, (v, dim));
                }
                None => self.m.diagnostics.push(err(format!("$Constant {}: '{}' is not a constant", lhs.trim(), text.trim()), span)),
            },
            _ => self.m.diagnostics.push(err(format!("$Constant {}: cannot read '{}'", lhs.trim(), text.trim()), span)),
        }
    }

    /// A lookup table by file name, read once.
    fn table(&mut self, name: &str, span: Span) -> Result<Arc<crate::lookup::Table>, Diagnostic> {
        let key = name.to_ascii_lowercase();
        if let Some(t) = self.tables.get(&key) {
            return Ok(t.clone());
        }
        let text =
            self.opts.files.read(name).ok_or_else(|| err(format!("cannot find the table '{name}' (attach the CSV file to the project, or put it next to the script)"), span))?;
        let t = Arc::new(crate::lookup::Table::parse(name, &text, &self.m.unit_system).map_err(|e| err(e, span))?);
        self.tables.insert(key, t.clone());
        Ok(t)
    }

    /// Text of a string variable or constant (`F$`, `F#$`).
    fn string_var(&self, name: &str, span: Span) -> Result<String, Diagnostic> {
        self.strings.get(&canon(name)).cloned().ok_or_else(|| err(format!("string variable {name} is not set (write {name} = 'text')"), span))
    }

    fn literal(&self, value: f64, unit: &Option<String>, span: Span) -> Result<f64, Diagnostic> {
        match unit {
            None => Ok(value),
            Some(u) => {
                let un = parse_unit(u).map_err(|e| err(e, span))?;
                if let Some(a) = self.m.unit_system.angle_unit(&un) {
                    // in the unit the trigonometric functions take
                    return Ok(if a.symbol.eq_ignore_ascii_case(un.symbol.trim()) || a.factor == un.factor { value } else { un.convert(value, &a) });
                }
                if un.dim.is_none() {
                    return Ok(un.to_si(value));
                }
                let target = self.m.unit_system.unit_for(un.dim);
                Ok(un.convert(value, &target))
            }
        }
    }

    /// Evaluate an expression that must be a compile-time constant.
    fn const_eval(&self, e: &Expr, env: &HashMap<String, f64>) -> Option<f64> {
        Some(match e {
            Expr::Num { value, unit, span } => self.literal(*value, unit, *span).ok()?,
            Expr::Var { name, idx, .. } if idx.is_empty() => {
                if let Some(v) = env.get(name) {
                    *v
                } else if let Some(c) = builtin_const(name, &self.m.unit_system) {
                    c
                } else if let Some((c, _)) = self.user_consts.get(name) {
                    *c
                } else {
                    *self.consts.get(name)?
                }
            }
            Expr::Var { .. } => {
                let (k, ..) = self.var_key(e, env).ok()?;
                *self.consts.get(&k)?
            }
            Expr::Neg(a, _) => -self.const_eval(a, env)?,
            Expr::Bin(op, a, b, _) => {
                let (x, y) = (self.const_eval(a, env)?, self.const_eval(b, env)?);
                match op {
                    BinOp::Add => x + y,
                    BinOp::Sub => x - y,
                    BinOp::Mul => x * y,
                    BinOp::Div => x / y,
                    BinOp::Pow => x.powf(y),
                    BinOp::And => ((x != 0.0) && (y != 0.0)) as i32 as f64,
                    BinOp::Or => ((x != 0.0) || (y != 0.0)) as i32 as f64,
                }
            }
            Expr::Call { name, args, .. } if args.iter().all(|a| a.name.is_none()) => {
                let v: Option<Vec<f64>> = args.iter().map(|a| self.const_eval(&a.value, env)).collect();
                let v = v?;
                match (name.as_str(), v.len()) {
                    ("round", 1) => v[0].round(),
                    ("floor", 1) | ("int", 1) => v[0].floor(),
                    ("ceil", 1) => v[0].ceil(),
                    ("trunc", 1) => v[0].trunc(),
                    ("abs", 1) => v[0].abs(),
                    ("sqrt", 1) => v[0].sqrt(),
                    ("min", _) if !v.is_empty() => v.iter().cloned().fold(f64::INFINITY, f64::min),
                    ("max", _) if !v.is_empty() => v.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    /// Constants of the script (variables, not `$Constant`) an expression uses.
    fn consts_in(&self, e: &Expr, env: &HashMap<String, f64>, out: &mut Vec<String>) {
        match e {
            Expr::Var { name, idx, .. } => {
                let fixed = idx.is_empty() && (env.contains_key(name) || builtin_const(name, &self.m.unit_system).is_some() || self.user_consts.contains_key(name));
                if let (false, Ok((k, ..))) = (fixed, self.var_key(e, env)) {
                    if self.consts.contains_key(&k) {
                        out.push(k);
                    }
                }
            }
            Expr::Neg(a, _) | Expr::Not(a, _) => self.consts_in(a, env, out),
            Expr::Bin(_, a, b, _) | Expr::Cmp(_, a, b, _) => {
                self.consts_in(a, env, out);
                self.consts_in(b, env, out);
            }
            Expr::Call { args, .. } => args.iter().for_each(|a| self.consts_in(&a.value, env, out)),
            Expr::Num { .. } | Expr::Str { .. } => {}
        }
    }

    /// Fill [`Model::structural`] once the equations are laid out.
    fn mark_structural(&mut self) {
        let mut todo: Vec<String> = self.layout_consts.take().into_iter().collect();
        let mut seen = HashSet::new();
        while let Some(k) = todo.pop() {
            if let Some(&v) = self.m.var_index.get(&k) {
                self.m.structural.insert(v);
            }
            todo.extend(self.const_deps.get(&k).into_iter().flatten().filter(|d| !seen.contains(*d)).cloned());
            seen.insert(k);
        }
    }

    fn int_eval(&self, e: &Expr, env: &HashMap<String, f64>) -> Result<i64, Diagnostic> {
        let v = self.const_eval(e, env).ok_or_else(|| err("index/range must be a constant (a number, a loop index or a variable set to a constant)", e.span()))?;
        if !v.is_finite() || (v - v.round()).abs() > 1e-9 {
            return Err(err(format!("index must be an integer, got {v}"), e.span()));
        }
        if !matches!(e, Expr::Num { .. }) {
            let mut used = Vec::new();
            self.consts_in(e, env, &mut used);
            self.layout_consts.borrow_mut().extend(used);
        }
        Ok(v.round() as i64)
    }

    /// Canonical key and display name of a (possibly indexed) variable.
    fn var_key(&self, e: &Expr, env: &HashMap<String, f64>) -> Result<(String, String, String, Vec<i64>), Diagnostic> {
        let Expr::Var { name, display, idx, .. } = e else { unreachable!() };
        if idx.is_empty() {
            return Ok((name.clone(), display.clone(), name.clone(), vec![]));
        }
        let mut ix = Vec::with_capacity(idx.len());
        for i in idx {
            ix.push(self.int_eval(i, env)?);
        }
        let s = ix.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        Ok((format!("{name}[{s}]"), format!("{display}[{s}]"), name.clone(), ix))
    }

    fn intern(&mut self, key: String, display: String, base: String, index: Vec<i64>, line: u32) -> VarId {
        if let Some(&v) = self.m.var_index.get(&key) {
            return v;
        }
        let id = self.m.vars.len() as VarId;
        self.m.vars.push(VarInfo { name: key.clone(), display, base, index, unit_hint: None, line });
        self.m.var_index.insert(key, id);
        id
    }

    // ------------------------------------------------------------ statements
    fn stmt(&mut self, s: &Stmt, env: &HashMap<String, f64>) {
        match s {
            Stmt::Directive { .. } => {}
            // a string variable: no equation
            Stmt::Equation { lhs: Expr::Var { idx, .. }, rhs: Expr::Str { .. }, .. } if idx.is_empty() => {}
            Stmt::Equation { lhs: Expr::Var { name, idx, .. }, rhs: Expr::Var { name: from, idx: i2, .. }, .. }
                if idx.is_empty() && i2.is_empty() && name.ends_with('$') && from.ends_with('$') => {}
            Stmt::Equation { lhs, rhs, span, trailing_comment, unit } => {
                let n = self.m.eqs.len();
                if let Err(d) = self.equation(lhs, rhs, *span, env, trailing_comment.as_deref()) {
                    self.m.diagnostics.push(d);
                }
                if let Some(u) = unit {
                    if self.m.eqs.len() == n + 1 {
                        self.eq_units.push((n, u.clone(), *span));
                    }
                }
            }
            Stmt::Duplicate { var, from, to, body, span } => {
                let (a, b) = match (self.int_eval(from, env), self.int_eval(to, env)) {
                    (Ok(a), Ok(b)) => (a, b),
                    (Err(d), _) | (_, Err(d)) => {
                        self.m.diagnostics.push(d);
                        return;
                    }
                };
                if b.saturating_sub(a) > MAX_UNROLL {
                    self.m.diagnostics.push(err("Duplicate range too large", *span));
                    return;
                }
                let mut env2 = env.clone();
                for i in a..=b {
                    // nested ranges multiply: count the iterations of all
                    self.unrolled_dup += 1;
                    if self.unrolled_dup > MAX_UNROLL {
                        if self.unrolled_dup == MAX_UNROLL + 1 {
                            self.m.diagnostics.push(err(format!("Duplicate blocks write out more than {MAX_UNROLL} iterations"), *span));
                        }
                        return;
                    }
                    env2.insert(var.clone(), i as f64);
                    for st in body {
                        self.stmt(st, &env2);
                    }
                }
            }
            Stmt::Call { name, inputs, outputs, span } if self.modules.contains_key(name) => {
                if let Err(d) = self.module_call(name, inputs, outputs, *span, env) {
                    self.m.diagnostics.push(d);
                }
            }
            Stmt::Call { name, inputs, outputs, span } => {
                if let Err(d) = self.call_stmt(name, inputs, outputs, *span, env) {
                    self.m.diagnostics.push(d);
                }
            }
        }
    }

    fn equation(&mut self, lhs: &Expr, rhs: &Expr, span: Span, env: &HashMap<String, f64>, comment: Option<&str>) -> Result<(), Diagnostic> {
        let mut t = Tape::default();
        let mut lw = Lower { b: self, env: env.clone(), slots: None, const_dims: Vec::new(), bound: HashMap::new(), arrays: HashMap::new(), loads: Vec::new() };
        let l = lw.expr(lhs, &mut t)?;
        let r = lw.expr(rhs, &mut t)?;
        let const_dims = std::mem::take(&mut lw.const_dims);
        let root = t.push(Op::F2(F2::Sub, l, r));
        let vars = t.vars_of(root);
        let (nlhs, nrhs, nroot) = clear_denominators(&mut t, l, r).unwrap_or((l, r, root));
        let text = self.src.get(span.start..span.end).unwrap_or("").to_string();
        let label = if env.is_empty() {
            text.clone()
        } else {
            let mut ks: Vec<_> = env.iter().collect();
            ks.sort_by(|a, b| a.0.cmp(b.0));
            format!("{text}   ({})", ks.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", "))
        };
        if vars.is_empty() {
            // constant equation: check consistency
            let v = t.const_value(root).unwrap_or(f64::NAN);
            let sc = t.const_value(l).unwrap_or(0.0).abs().max(t.const_value(r).unwrap_or(0.0).abs()).max(1.0);
            if !(v.abs() <= 1e-9 * sc) {
                self.m.diagnostics.push(Diagnostic { msg: format!("equation has no variables and is not satisfied (residual {v:.4e})"), span, severity: Severity::Error });
            }
            return Ok(());
        }
        // unit hint: `x = 10 [bar]` or trailing `{bar}` comment
        let target = match (lhs, rhs) {
            (Expr::Var { .. }, _) => Some(lhs),
            (_, Expr::Var { .. }) => Some(rhs),
            _ => None,
        };
        if let Some(tv) = target {
            if let Ok((key, ..)) = self.var_key(tv, env) {
                if let Some(&id) = self.m.var_index.get(&key) {
                    let other = if std::ptr::eq(tv, lhs) { rhs } else { lhs };
                    let hint = match other {
                        Expr::Num { unit: Some(u), .. } => Some(u.clone()),
                        _ => comment.and_then(|c| {
                            let c = c.trim();
                            (!c.is_empty() && c.len() < 24 && parse_unit_known(c).is_ok()).then(|| c.to_string())
                        }),
                    };
                    if let Some(h) = hint {
                        let vi = &mut self.m.vars[id as usize];
                        if vi.unit_hint.is_none() {
                            vi.unit_hint = Some(h);
                        }
                    }
                }
            }
        }
        let terms = additive_terms(&t, &[l, r]);
        let nterms = additive_terms(&t, &[nlhs, nrhs]);
        self.m.eqs.push(Equation { tape: t, root, lhs: l, rhs: r, vars, nroot, nlhs, nrhs, terms, nterms, const_dims, span, text, label });
        Ok(())
    }

    /// `Call M(a, b : c)` of a Module: its equations, with the parameters
    /// replaced by the arguments and its other variables renamed `M1.x`,
    /// `M2.x`, ... for each use, solved with the rest of the model.
    fn module_call(&mut self, name: &str, inputs: &[Expr], outputs: &[Expr], span: Span, env: &HashMap<String, f64>) -> Result<(), Diagnostic> {
        let m = self.modules[name].clone();
        if inputs.len() != m.params.len() || outputs.len() != m.outputs.len() {
            return Err(err(
                format!("{} takes {} input(s) and {} output(s) ({}({} : {}))", m.display, m.params.len(), m.outputs.len(), m.display, m.params.join(", "), m.outputs.join(", ")),
                span,
            ));
        }
        if self.module_depth > 20 {
            return Err(err(format!("{}: modules call each other too deeply (recursion?)", m.display), span));
        }
        let k = {
            let n = self.module_uses.entry(name.to_string()).or_insert(0);
            *n += 1;
            *n
        };
        let map: HashMap<String, Expr> = m.params.iter().chain(&m.outputs).cloned().zip(inputs.iter().chain(outputs).cloned()).collect();
        let r = Rename { map, prefix: format!("{}{k}", m.display), b: self };
        let body: Vec<Stmt> = m.body.iter().map(|s| r.stmt(s)).collect();
        self.module_depth += 1;
        for s in &body {
            self.stmt(s, env);
        }
        self.module_depth -= 1;
        Ok(())
    }

    fn call_stmt(&mut self, name: &str, inputs: &[Expr], outputs: &[Expr], span: Span, env: &HashMap<String, f64>) -> Result<(), Diagnostic> {
        let cell = self.func_map.get(name).cloned().ok_or_else(|| err(format!("unknown procedure '{name}'"), span))?;
        let src = cell.source.as_ref().unwrap();
        if !src.is_procedure {
            return Err(err(format!("'{}' is a Function; use it inside an expression", src.display), span));
        }
        if inputs.len() != src.params.len() || outputs.len() != src.outputs.len() {
            return Err(err(format!("'{}' expects {} inputs and {} outputs", src.display, src.params.len(), src.outputs.len()), span));
        }
        for (k, out) in outputs.iter().enumerate() {
            let mut t = Tape::default();
            let mut lw = Lower { b: self, env: env.clone(), slots: None, const_dims: Vec::new(), bound: HashMap::new(), arrays: HashMap::new(), loads: Vec::new() };
            let l = lw.expr(out, &mut t)?;
            let mut args = Vec::new();
            for e in inputs {
                args.push(lw.expr(e, &mut t)?);
            }
            let f = Arc::new(UserFn { cell: cell.clone(), index: k, label: format!("{}:{}", src.display, src.outputs[k]) });
            let r = ext(&mut t, f, &args);
            let root = t.push(Op::F2(F2::Sub, l, r));
            let vars = t.vars_of(root);
            let text = self.src.get(span.start..span.end).unwrap_or("").to_string();
            let terms = vec![l, r];
            self.m.eqs.push(Equation {
                tape: t,
                root,
                lhs: l,
                rhs: r,
                vars,
                nroot: root,
                nlhs: l,
                nrhs: r,
                nterms: terms.clone(),
                terms,
                const_dims: Vec::new(),
                span,
                label: format!("{text}  [output {}]", k + 1),
                text,
            });
        }
        Ok(())
    }

    // ------------------------------------------------------------ functions
    fn compile_func(&mut self, f: &FuncDef) -> Result<(), Diagnostic> {
        let mut slots: HashMap<String, u32> = HashMap::new();
        for p in &f.params {
            let n = slots.len() as u32;
            slots.insert(p.clone(), n);
        }
        let out_names: Vec<String> = if f.is_procedure { f.outputs.clone() } else { vec![f.name.clone()] };
        for o in &out_names {
            if !slots.contains_key(o) {
                let n = slots.len() as u32;
                slots.insert(o.clone(), n);
            }
        }
        let mut lw = Lower { b: self, env: HashMap::new(), slots: Some(slots), const_dims: Vec::new(), bound: HashMap::new(), arrays: HashMap::new(), loads: Vec::new() };
        let body = lw.fblock(&f.body)?;
        let narrays = lw.arrays.len();
        let slots = lw.slots.take().unwrap();
        let out_slots = out_names.iter().map(|o| slots[o]).collect();
        // a name that is read but never set is always "no value" (NaN), and
        // comparisons with it are false: mostly a typing mistake
        let (mut read, mut set) = (HashSet::new(), HashSet::new());
        slots_used(&body, &mut read, &mut set);
        let mut unset: Vec<&String> =
            slots.iter().filter(|(n, s)| **s >= f.params.len() as u32 && !n.starts_with('\u{1}') && read.contains(*s) && !set.contains(*s)).map(|(n, _)| n).collect();
        unset.sort();
        if !unset.is_empty() {
            let names = unset.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ");
            self.m.diagnostics.push(Diagnostic {
                msg: format!("'{}' uses {names}, which it never sets: a function only knows its arguments and the variables it assigns", f.display),
                span: f.span,
                severity: Severity::Warning,
            });
        }
        let cell = self.func_map[&f.name].clone();
        let _ = cell.def.set(CompiledFunc { name: f.display.clone(), nparams: f.params.len(), nslots: slots.len(), narrays, out_slots, body });
        Ok(())
    }

    // ------------------------------------------------------------ directives
    fn directive(&mut self, name: &str, args: &str, span: Span) {
        match name {
            "unitsystem" | "customunits" => {}
            "guess" => {
                for item in split_top(args) {
                    match self.assign_item(&item, span) {
                        Ok((ids, v)) => {
                            for id in ids {
                                self.m.guesses.insert(id, v);
                            }
                        }
                        Err(d) => self.m.diagnostics.push(d),
                    }
                }
            }
            "bounds" | "limits" => {
                for item in split_top(args) {
                    let Some((lhs, rhs)) = item.split_once('=') else {
                        self.m.diagnostics.push(err("expected `$Bounds x = lo .. hi`", span));
                        continue;
                    };
                    let Some((lo, hi)) = rhs.split_once("..") else {
                        self.m.diagnostics.push(err("expected `lo .. hi` in $Bounds", span));
                        continue;
                    };
                    let parse_num = |s: &str, b: &Builder| -> Option<f64> {
                        let s = s.trim();
                        match s.to_lowercase().as_str() {
                            "inf" | "+inf" | "infinity" => return Some(f64::INFINITY),
                            "-inf" | "-infinity" => return Some(f64::NEG_INFINITY),
                            _ => {}
                        }
                        let pr = parse(&format!("__x = {s}"));
                        if let Some(Stmt::Equation { rhs, .. }) = pr.program.stmts.first() {
                            b.const_eval(rhs, &HashMap::new())
                        } else {
                            None
                        }
                    };
                    let (Some(l), Some(h)) = (parse_num(lo, self), parse_num(hi, self)) else {
                        self.m.diagnostics.push(err("bounds must be constants", span));
                        continue;
                    };
                    if l.is_nan() || h.is_nan() || l > h {
                        self.m.diagnostics.push(err(format!("$Bounds {}: the lower bound ({l}) is above the upper one ({h})", lhs.trim()), span));
                        continue;
                    }
                    for id in self.match_vars(lhs.trim()) {
                        self.m.bounds.insert(id, (l, h));
                    }
                }
            }
            "units" => {
                for item in split_top(args) {
                    let Some((lhs, u)) = item.split_once('=') else {
                        self.m.diagnostics.push(err("expected `$Units x = unit`", span));
                        continue;
                    };
                    if let Err(e) = parse_unit(u.trim()) {
                        self.m.diagnostics.push(err(e, span));
                        continue;
                    }
                    let ids = self.match_vars(lhs.trim());
                    if ids.is_empty() {
                        self.m.diagnostics.push(Diagnostic { msg: format!("$Units: no variable matches '{}'", lhs.trim()), span, severity: Severity::Warning });
                    }
                    for id in ids {
                        self.m.display_units.insert(id, u.trim().to_string());
                    }
                }
            }
            "control" => {
                // $Control vary a, b to make expr = expr
                // (ASCII case only: the offsets must hold in `args`)
                let l = args.to_ascii_lowercase();
                let (Some(v0), Some(t0)) = (l.find("vary"), l.find(" to make ").filter(|t| l.find("vary").is_some_and(|v| v + 4 <= *t))) else {
                    self.m.diagnostics.push(err("expected `$Control vary x[, y] to make expr = target`", span));
                    return;
                };
                let vary = args[v0 + 4..t0].split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                let target = args[t0 + 9..].trim().to_string();
                self.m.controls.push(ControlSpec { vary, target, span });
            }
            "include" | "constant" => {}
            "tabstops" | "arrays" | "warnings" | "checkunits" | "complex" | "uniterrors" | "ifnot" | "endif" | "if" | "common" | "reference" | "private" | "local" => {
                self.m.diagnostics.push(Diagnostic { msg: format!("${name} is ignored"), span, severity: Severity::Info });
            }
            other => self.m.diagnostics.push(Diagnostic { msg: format!("unknown directive ${other}"), span, severity: Severity::Warning }),
        }
    }

    /// `name = value` item in `$Guess`.
    fn assign_item(&self, item: &str, span: Span) -> Result<(Vec<VarId>, f64), Diagnostic> {
        let (lhs, rhs) = item.split_once('=').ok_or_else(|| err("expected `name = value`", span))?;
        let pr = parse(&format!("__x = {}", rhs.trim()));
        let v = match pr.program.stmts.first() {
            Some(Stmt::Equation { rhs, .. }) => self.const_eval(rhs, &HashMap::new()),
            _ => None,
        }
        .ok_or_else(|| err(format!("'{}' is not a constant", rhs.trim()), span))?;
        let ids = self.match_vars(lhs.trim());
        if ids.is_empty() {
            return Err(Diagnostic { msg: format!("no variable matches '{}'", lhs.trim()), span, severity: Severity::Warning });
        }
        Ok((ids, v))
    }

    /// Variables matching `name`, `name[3]` or `name[*]`.
    fn match_vars(&self, pat: &str) -> Vec<VarId> {
        let p = canon(pat).replace(' ', "");
        if let Some(base) = p.strip_suffix("[*]") {
            return self.m.vars.iter().enumerate().filter(|(_, v)| v.base == base && !v.index.is_empty()).map(|(i, _)| i as VarId).collect();
        }
        self.m.var_index.get(&p).map(|v| vec![*v]).unwrap_or_default()
    }
}

/// Local slots read and set by a function body.
fn slots_used(body: &[IStmt], read: &mut HashSet<u32>, set: &mut HashSet<u32>) {
    fn ex(e: &Expr1, read: &mut HashSet<u32>, set: &mut HashSet<u32>) {
        read.extend(e.tape.ops.iter().filter_map(|op| if let Op::Var(s) = op { Some(*s) } else { None }));
        for l in &e.loads {
            set.insert(l.slot);
            l.idx.iter().for_each(|i| ex(i, read, set));
        }
    }
    for s in body {
        match s {
            IStmt::Assign(slot, e) => {
                set.insert(*slot);
                ex(e, read, set);
            }
            IStmt::AssignIdx(_, idx, e) => {
                idx.iter().for_each(|i| ex(i, read, set));
                ex(e, read, set);
            }
            IStmt::If(c, a, b) => {
                ex(c, read, set);
                slots_used(a, read, set);
                slots_used(b, read, set);
            }
            IStmt::Repeat(b, c) | IStmt::While(c, b) => {
                ex(c, read, set);
                slots_used(b, read, set);
            }
            IStmt::For { slot, from, to, step, body } => {
                set.insert(*slot);
                [Some(from), Some(to), step.as_ref()].into_iter().flatten().for_each(|e| ex(e, read, set));
                slots_used(body, read, set);
            }
            IStmt::Call(_, ins, outs) => {
                ins.iter().for_each(|e| ex(e, read, set));
                set.extend(outs);
            }
            IStmt::Warning(_, x) | IStmt::Error(_, x) => x.iter().for_each(|e| ex(e, read, set)),
            IStmt::Return => {}
        }
    }
}

fn additive_terms(t: &Tape, roots: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut st: Vec<u32> = roots.to_vec();
    while let Some(n) = st.pop() {
        match t.ops[n as usize] {
            Op::F2(F2::Add | F2::Sub, a, b) => {
                st.push(a);
                st.push(b)
            }
            Op::F1(F1::Neg, a) => st.push(a),
            _ => out.push(n),
        }
    }
    out
}

/// `a/b = c/d` -> `a*d = c*b` when the denominators depend on variables.
fn clear_denominators(t: &mut Tape, l: u32, r: u32) -> Option<(u32, u32, u32)> {
    let div = |t: &Tape, n: u32| match t.ops[n as usize] {
        Op::F2(F2::Div, a, b) if !t.vars_of(b).is_empty() => Some((a, b)),
        _ => None,
    };
    let (dl, dr) = (div(t, l), div(t, r));
    let (nl, nr) = match (dl, dr) {
        (None, None) => return None,
        (Some((a, b)), None) => (a, t.push(Op::F2(F2::Mul, r, b))),
        (None, Some((c, d))) => (t.push(Op::F2(F2::Mul, l, d)), c),
        (Some((a, b)), Some((c, d))) => (t.push(Op::F2(F2::Mul, a, d)), t.push(Op::F2(F2::Mul, c, b))),
    };
    let root = t.push(Op::F2(F2::Sub, nl, nr));
    Some((nl, nr, root))
}

fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// Built-in constants. Physical constants follow CODATA 2018 and are
/// returned in the model unit system.
pub fn builtin_const(name: &str, us: &UnitSystem) -> Option<f64> {
    let conv = |v_si: f64, dim: Dim| us.unit_for(dim).from_si(v_si);
    Some(match name {
        "pi" | "pi#" => std::f64::consts::PI,
        "e#" => std::f64::consts::E,
        "g#" => conv(9.80665, Dim::LENGTH.div(Dim::TIME.powi(2))),
        "r#" => conv(8.314462618, Dim::SPEC_ENTROPY.mul(Dim::MOLAR_MASS)),
        // W/(m²·K⁴), in the model units of power per area and per (absolute
        // degree)⁴: use it with absolute temperatures, abstemp(T)
        "sigma#" => {
            let f = |d: Dim| us.unit_for(d).factor;
            5.670374419e-8 * f(Dim::LENGTH.powi(2)) * f(Dim::TEMP).powi(4) / f(Dim::POWER)
        }
        "k#" => 1.380649e-23,
        "n_a#" | "na#" => 6.02214076e23,
        "h#" => 6.62607015e-34,
        "c#" => 299792458.0,
        "true" => 1.0,
        "false" => 0.0,
        _ => return None,
    })
}

/// Dimension of the built-in constants that carry one, for the unit check
/// and the inferred display units: R#/molarmass(N2) is a specific entropy.
pub fn builtin_const_dim(name: &str) -> Option<Dim> {
    match name {
        "r#" => Some(Dim::MOLAR_ENTROPY),
        "g#" => Some(Dim::LENGTH.div(Dim::TIME.powi(2))),
        _ => None,
    }
}

pub const BUILTIN_CONSTS: &[(&str, &str)] = &[
    ("pi", "π = 3.14159…"),
    ("g#", "Standard gravity 9.80665 m/s²"),
    ("R#", "Universal gas constant 8.314462618 J/mol-K, in model units (8.314 kJ/kmol-K in Engineering)"),
    ("sigma#", "Stefan–Boltzmann constant 5.670374419e-8 W/m²-K⁴, in model units (5.67e-11 kW/m²-K⁴ in Engineering); use it with abstemp(T)"),
    ("k#", "Boltzmann constant 1.380649e-23 J/K"),
    ("N_A#", "Avogadro constant 6.02214076e23 1/mol"),
    ("h#", "Planck constant 6.62607015e-34 J-s"),
    ("c#", "Speed of light 299792458 m/s"),
];

/// Instantiation of a Module body: parameters → arguments, locals → `M1.x`.
struct Rename<'a, 'b> {
    map: HashMap<String, Expr>,
    prefix: String,
    b: &'a Builder<'b>,
}

/// Leading arguments of a built-in function that name a fluid, a table or
/// columns, not variables.
fn name_args(f: &str) -> usize {
    match f {
        "interpolate" | "interpolate1" | "interpolate2" | "interpolate3" => 3,
        "convert" | "converttemp" => 2,
        "lookup"
        | "interpolate2dm"
        | "t_sat"
        | "p_sat"
        | "enthalpy_vaporization"
        | "normalboilingpt"
        | "humrat"
        | "relhum"
        | "wetbulb"
        | "dewpoint"
        | "enthalpy_formation"
        | "lhv"
        | "hhv" => 1,
        f if props::property_function(f).is_some() => 1,
        _ => 0,
    }
}

impl Rename<'_, '_> {
    fn keep(&self, name: &str) -> bool {
        name.ends_with('#') || name.ends_with('$') || builtin_const(name, &self.b.m.unit_system).is_some() || self.b.user_consts.contains_key(name)
    }
    fn var(&self, display: &str) -> (String, String) {
        let d = format!("{}.{display}", self.prefix);
        (canon(&d), d)
    }
    fn expr(&self, e: &Expr) -> Expr {
        match e {
            Expr::Var { name, display, idx, span } => {
                if idx.is_empty() {
                    if let Some(x) = self.map.get(name) {
                        return x.clone();
                    }
                }
                if self.keep(name) {
                    return e.clone();
                }
                let (n, d) = self.var(display);
                Expr::Var { name: n, display: d, idx: idx.iter().map(|i| self.expr(i)).collect(), span: *span }
            }
            Expr::Num { .. } | Expr::Str { .. } => e.clone(),
            Expr::Neg(a, s) => Expr::Neg(Box::new(self.expr(a)), *s),
            Expr::Not(a, s) => Expr::Not(Box::new(self.expr(a)), *s),
            Expr::Bin(op, a, b, s) => Expr::Bin(*op, Box::new(self.expr(a)), Box::new(self.expr(b)), *s),
            Expr::Cmp(op, a, b, s) => Expr::Cmp(*op, Box::new(self.expr(a)), Box::new(self.expr(b)), *s),
            Expr::Call { name, display, args, span } => {
                let fixed = name_args(name);
                let args = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let bare = a.name.is_none() && matches!(&a.value, Expr::Var { idx, name, .. } if idx.is_empty() && !self.map.contains_key(name));
                        if (i < fixed || (i == 1 && matches!(name.as_str(), "in_unit" | "from_unit"))) && bare {
                            return a.clone();
                        }
                        // the index of sum / product
                        let n = match (&a.name, name.as_str(), i) {
                            (Some(n), "sum" | "product", 1) => Some(self.var(n).1),
                            _ => a.name.clone(),
                        };
                        Arg { name: n, value: self.expr(&a.value) }
                    })
                    .collect();
                Expr::Call { name: name.clone(), display: display.clone(), args, span: *span }
            }
        }
    }
    fn stmt(&self, s: &Stmt) -> Stmt {
        match s {
            Stmt::Equation { lhs, rhs, span, trailing_comment, unit } => {
                Stmt::Equation { lhs: self.expr(lhs), rhs: self.expr(rhs), span: *span, trailing_comment: trailing_comment.clone(), unit: unit.clone() }
            }
            Stmt::Duplicate { var, from, to, body, span } => {
                Stmt::Duplicate { var: self.var(var).0, from: self.expr(from), to: self.expr(to), body: body.iter().map(|b| self.stmt(b)).collect(), span: *span }
            }
            Stmt::Call { name, inputs, outputs, span } => {
                Stmt::Call { name: name.clone(), inputs: inputs.iter().map(|e| self.expr(e)).collect(), outputs: outputs.iter().map(|e| self.expr(e)).collect(), span: *span }
            }
            Stmt::Directive { .. } => s.clone(),
        }
    }
}

/// Text of an array element as written, for messages.
fn display_of(e: &Expr) -> String {
    match e {
        Expr::Var { display, .. } => format!("{display}[...]"),
        _ => String::new(),
    }
}

fn ext(t: &mut Tape, f: Arc<dyn crate::funcs::ExtFn>, args: &[u32]) -> u32 {
    let st = t.args.len() as u32;
    t.args.extend_from_slice(args);
    t.push(Op::Ext(f, st, args.len() as u32))
}

pub fn math_f1(name: &str) -> Option<F1> {
    Some(match name {
        "sin" => F1::Sin,
        "cos" => F1::Cos,
        "tan" => F1::Tan,
        "asin" | "arcsin" => F1::Asin,
        "acos" | "arccos" => F1::Acos,
        "atan" | "arctan" => F1::Atan,
        "sinh" => F1::Sinh,
        "cosh" => F1::Cosh,
        "tanh" => F1::Tanh,
        "exp" => F1::Exp,
        "ln" | "log" => F1::Ln,
        "log10" => F1::Log10,
        "sqrt" => F1::Sqrt,
        "abs" => F1::Abs,
        "sign" => F1::Sign,
        "floor" | "int" => F1::Floor,
        "ceil" => F1::Ceil,
        "round" => F1::Round,
        "trunc" => F1::Trunc,
        "step" => F1::Step,
        "erf" => F1::Erf,
        "erfc" => F1::Erfc,
        "gamma_" => F1::Gamma,
        "factorial" => F1::Factorial,
        "bessel_j0" => F1::BesselJ0,
        "bessel_j1" => F1::BesselJ1,
        "bessel_y0" => F1::BesselY0,
        "bessel_y1" => F1::BesselY1,
        "bessel_i0" => F1::BesselI0,
        "bessel_i1" => F1::BesselI1,
        "bessel_k0" => F1::BesselK0,
        "bessel_k1" => F1::BesselK1,
        _ => return None,
    })
}

pub const MATH_FUNCTIONS: &[(&str, &str)] = &[
    ("sin", "sin(x)"),
    ("cos", "cos(x)"),
    ("tan", "tan(x)"),
    ("asin", "asin(x)"),
    ("acos", "acos(x)"),
    ("atan", "atan(x)"),
    ("atan2", "atan2(y, x)"),
    ("sinh", "sinh(x)"),
    ("cosh", "cosh(x)"),
    ("tanh", "tanh(x)"),
    ("exp", "exp(x)"),
    ("ln", "Natural logarithm ln(x)"),
    ("log10", "Base-10 logarithm log10(x)"),
    ("sqrt", "sqrt(x)"),
    ("abs", "abs(x)"),
    ("sign", "sign(x)"),
    ("floor", "floor(x)"),
    ("ceil", "ceil(x)"),
    ("round", "round(x)"),
    ("trunc", "trunc(x)"),
    ("step", "step(x) = 1 if x >= 0 else 0"),
    ("erf", "Error function erf(x)"),
    ("erfc", "Complementary error function erfc(x) = 1 - erf(x)"),
    ("gamma_", "Gamma function gamma_(x); gamma_(n+1) = n!"),
    ("factorial", "factorial(n) = n! of round(n); 1 for n <= 0"),
    ("bessel_j0", "Bessel function of the first kind, order 0: bessel_j0(x)"),
    ("bessel_j1", "Bessel function of the first kind, order 1: bessel_j1(x)"),
    ("bessel_y0", "Bessel function of the second kind, order 0: bessel_y0(x), x > 0"),
    ("bessel_y1", "Bessel function of the second kind, order 1: bessel_y1(x), x > 0"),
    ("bessel_i0", "Modified Bessel function of the first kind, order 0: bessel_i0(x)"),
    ("bessel_i1", "Modified Bessel function of the first kind, order 1: bessel_i1(x)"),
    ("bessel_k0", "Modified Bessel function of the second kind, order 0: bessel_k0(x), x > 0"),
    ("bessel_k1", "Modified Bessel function of the second kind, order 1: bessel_k1(x), x > 0"),
    ("min", "min(a, b, ...)"),
    ("max", "max(a, b, ...)"),
    ("average", "average(a, b, ...): arithmetic mean"),
    ("mod", "mod(a, b)"),
    ("pow", "pow(a, b)"),
    ("convert", "convert(from, to): factor between two units, e.g. convert(bar, kPa) = 100"),
    ("converttemp", "converttemp(from, to, T): temperature in another scale, e.g. converttemp(C, K, 25)"),
    (
        "in_unit",
        "in_unit(x, unit): x expressed in a named unit, as a plain number, whatever the model units (for correlations fitted in fixed units), e.g. in_unit(P, MPa), in_unit(T, K)",
    ),
    ("from_unit", "from_unit(y, unit): a plain number read in a named unit, converted to model units, e.g. h = from_unit(2.5*in_unit(T, K), kJ/kg)"),
    ("abstemp", "abstemp(T): absolute temperature of T in the model's degree size (K for a °C or K model, R for °F or R), for radiation (T⁴), ideal gases and temperature ratios"),
    ("ifelse", "ifelse(condition, a, b)"),
    ("if", "if(a, b, x, y, z): x if a<b, y if a=b, z if a>b"),
    ("sum", "sum(expr, i=1, N)"),
    ("product", "product(expr, i=1, N)"),
];

/// Expression lowering, shared by equations (`slots == None`, identifiers
/// are model variables) and function bodies (identifiers are local slots).
struct Lower<'b, 's> {
    b: &'b mut Builder<'s>,
    env: HashMap<String, f64>,
    slots: Option<HashMap<String, u32>>,
    const_dims: Vec<(u32, Dim)>,
    /// Variables bound to a tape node (the variable of `integral`)
    bound: HashMap<String, u32>,
    /// Arrays local to a function body, by name
    arrays: HashMap<String, u32>,
    /// Array elements the expression being compiled reads
    loads: Vec<crate::funcs::Load>,
}

/// Nodes and weights of the n-point Gauss-Legendre rule on [-1, 1], from
/// Newton's method on P_n (Press et al., Numerical Recipes, 3rd ed., §4.6).
pub fn gauss_legendre(n: usize) -> Vec<(f64, f64)> {
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        let mut x = (std::f64::consts::PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
        let mut dp = 1.0;
        for _ in 0..100 {
            // P_n(x) and P_n'(x) by the three-term recurrence
            let (mut p0, mut p1) = (1.0, x);
            for k in 2..=n {
                let p2 = ((2 * k - 1) as f64 * x * p1 - (k - 1) as f64 * p0) / k as f64;
                p0 = p1;
                p1 = p2;
            }
            dp = n as f64 * (x * p1 - p0) / (x * x - 1.0);
            let dx = p1 / dp;
            x -= dx;
            if dx.abs() < 1e-15 {
                break;
            }
        }
        r.push((x, 2.0 / ((1.0 - x * x) * dp * dp)));
    }
    r
}

impl Lower<'_, '_> {
    fn slot(&mut self, name: &str) -> u32 {
        let slots = self.slots.as_mut().unwrap();
        let n = slots.len() as u32;
        *slots.entry(name.to_string()).or_insert(n)
    }

    fn fexpr(&mut self, e: &Expr) -> Result<Expr1, Diagnostic> {
        let saved = std::mem::take(&mut self.loads);
        let mut t = Tape::default();
        let root = self.expr(e, &mut t);
        let loads = std::mem::replace(&mut self.loads, saved);
        Ok(Expr1 { tape: t, root: root?, loads })
    }

    fn array(&mut self, name: &str) -> u32 {
        let n = self.arrays.len() as u32;
        *self.arrays.entry(name.to_string()).or_insert(n)
    }

    /// A fresh local slot, for intermediate values.
    fn temp_slot(&mut self) -> u32 {
        let n = self.slots.as_ref().map_or(0, |s| s.len());
        self.slot(&format!("\u{1}{n}"))
    }

    fn fblock(&mut self, body: &[FStmt]) -> Result<Vec<IStmt>, Diagnostic> {
        let mut out = Vec::new();
        for s in body {
            let mut after = Vec::new();
            out.push(match s {
                FStmt::Assign { target, idx, value, .. } => {
                    let e = self.fexpr(value)?;
                    if idx.is_empty() {
                        IStmt::Assign(self.slot(target), e)
                    } else {
                        let array = self.array(target);
                        let ix = idx.iter().map(|i| self.fexpr(i)).collect::<Result<Vec<_>, _>>()?;
                        IStmt::AssignIdx(array, ix, e)
                    }
                }
                FStmt::If { cond, then, els, .. } => IStmt::If(self.fexpr(cond)?, self.fblock(then)?, self.fblock(els)?),
                FStmt::Repeat { body, until, .. } => IStmt::Repeat(self.fblock(body)?, self.fexpr(until)?),
                FStmt::While { cond, body, .. } => IStmt::While(self.fexpr(cond)?, self.fblock(body)?),
                FStmt::For { var, from, to, step, body, .. } => {
                    let slot = self.slot(var);
                    let step = match step {
                        Some(s) => Some(self.fexpr(s)?),
                        None => None,
                    };
                    IStmt::For { slot, from: self.fexpr(from)?, to: self.fexpr(to)?, step, body: self.fblock(body)? }
                }
                FStmt::Call { name, inputs, outputs, span } if (name == "error" || name == "warning") && !self.b.func_map.contains_key(name) => {
                    // EES `Call Error('message XXXF1', x)`, `Call Warning(...)`
                    let (msg, rest) = match inputs.split_first() {
                        Some((Expr::Str { value, .. }, rest)) => (value.clone(), rest),
                        _ => ("Error".to_string(), &inputs[..]),
                    };
                    if !outputs.is_empty() || rest.len() > 1 {
                        return Err(err("Call Error('message', value): a message and at most one value", *span));
                    }
                    let x = rest.first().map(|e| self.fexpr(e)).transpose()?;
                    if name == "warning" {
                        IStmt::Warning(msg, x)
                    } else {
                        IStmt::Error(msg, x)
                    }
                }
                FStmt::Call { name, inputs, outputs, span } => {
                    let cell = self.b.func_map.get(name).cloned().ok_or_else(|| err(format!("unknown procedure '{name}'"), *span))?;
                    let ins = inputs.iter().map(|e| self.fexpr(e)).collect::<Result<Vec<_>, _>>()?;
                    let mut outs = Vec::new();
                    for (n, idx) in outputs {
                        if idx.is_empty() {
                            outs.push(self.slot(n));
                        } else {
                            // `Call p(x : a[i])`: through a slot into the array
                            let tmp = self.temp_slot();
                            outs.push(tmp);
                            let array = self.array(n);
                            let ix = idx.iter().map(|i| self.fexpr(i)).collect::<Result<Vec<_>, _>>()?;
                            after.push(IStmt::AssignIdx(array, ix, crate::funcs::single(Op::Var(tmp))));
                        }
                    }
                    IStmt::Call(cell, ins, outs)
                }
                FStmt::Return { .. } => IStmt::Return,
            });
            out.append(&mut after);
        }
        Ok(out)
    }

    fn expr(&mut self, e: &Expr, t: &mut Tape) -> Result<u32, Diagnostic> {
        match e {
            Expr::Num { value, unit, span } => {
                let v = self.b.literal(*value, unit, *span)?;
                let n = t.constant(v);
                if let Some(u) = unit {
                    if let Ok(un) = parse_unit(u) {
                        self.const_dims.push((n, un.dim));
                    }
                }
                Ok(n)
            }
            Expr::Str { span, .. } => Err(err("string not allowed here", *span)),
            Expr::Var { name, idx, span, .. } => {
                if name.contains("::") {
                    return Err(err(format!("'{name}' is a fluid name (Fluid::Ideal / Fluid::Real); it is only allowed as the fluid of a property function"), *span));
                }
                if idx.is_empty() {
                    if let Some(n) = self.bound.get(name) {
                        return Ok(*n);
                    }
                    if let Some(v) = self.env.get(name) {
                        return Ok(t.constant(*v));
                    }
                    if let Some(c) = builtin_const(name, &self.b.m.unit_system) {
                        let n = t.constant(c);
                        if let Some(d) = builtin_const_dim(name) {
                            self.const_dims.push((n, d));
                        }
                        return Ok(n);
                    }
                    if let Some((c, d)) = self.b.user_consts.get(name).copied() {
                        let n = t.constant(c);
                        if let Some(d) = d {
                            self.const_dims.push((n, d));
                        }
                        return Ok(n);
                    }
                    if name.ends_with('$') {
                        return Err(err(format!("{name} is a string variable: it can only name a fluid, a table or a column"), *span));
                    }
                }
                if self.slots.is_some() {
                    if !idx.is_empty() {
                        // array element: read into a slot before the expression is evaluated
                        let array = self.array(name);
                        let idx = idx.iter().map(|i| self.fexpr(i)).collect::<Result<Vec<_>, _>>()?;
                        let slot = self.temp_slot();
                        self.loads.push(crate::funcs::Load { slot, array, name: display_of(e), idx });
                        return Ok(t.push(Op::Var(slot)));
                    }
                    let s = self.slot(name);
                    return Ok(t.push(Op::Var(s)));
                }
                let (key, display, base, index) = self.b.var_key(e, &self.env)?;
                let id = self.b.intern(key, display, base, index, span.line);
                Ok(t.push(Op::Var(id)))
            }
            Expr::Neg(a, _) => {
                let x = self.expr(a, t)?;
                Ok(t.push(Op::F1(F1::Neg, x)))
            }
            Expr::Not(a, _) => {
                let x = self.expr(a, t)?;
                Ok(t.push(Op::F1(F1::Not, x)))
            }
            Expr::Bin(op, a, b, _) => {
                let x = self.expr(a, t)?;
                let y = self.expr(b, t)?;
                let f = match op {
                    BinOp::Add => F2::Add,
                    BinOp::Sub => F2::Sub,
                    BinOp::Mul => F2::Mul,
                    BinOp::Div => F2::Div,
                    BinOp::Pow => F2::Pow,
                    BinOp::And => F2::And,
                    BinOp::Or => F2::Or,
                };
                Ok(t.push(Op::F2(f, x, y)))
            }
            Expr::Cmp(op, a, b, _) => {
                let x = self.expr(a, t)?;
                let y = self.expr(b, t)?;
                let f = match op {
                    CmpOp::Lt => F2::Lt,
                    CmpOp::Le => F2::Le,
                    CmpOp::Gt => F2::Gt,
                    CmpOp::Ge => F2::Ge,
                    CmpOp::Eq => F2::Eq,
                    CmpOp::Ne => F2::Ne,
                };
                Ok(t.push(Op::F2(f, x, y)))
            }
            Expr::Call { name, display, args, span } => self.call(name, display, args, *span, t),
        }
    }

    fn positional(&mut self, args: &[Arg], n: usize, display: &str, span: Span, t: &mut Tape) -> Result<Vec<u32>, Diagnostic> {
        if args.len() != n {
            return Err(err(format!("{display}() takes {n} argument(s), got {}", args.len()), span));
        }
        if let Some(a) = args.iter().find(|a| a.name.is_some()) {
            let n = a.name.as_deref().unwrap_or_default();
            self.warn(format!("{display}() takes its arguments by position: the name '{n} =' is ignored"), a.value.span());
        }
        args.iter().map(|a| self.expr(&a.value, t)).collect()
    }

    fn warn(&mut self, msg: String, span: Span) {
        self.b.m.diagnostics.push(Diagnostic { msg, span, severity: Severity::Warning });
    }

    /// Arguments of a user function in the order of its parameters: those
    /// given by name (`f(b=1, a=5)`) go to the parameter of that name, the
    /// others fill the remaining ones in order.
    fn by_name(&mut self, args: &[Arg], params: &[String], display: &str, span: Span) -> Result<Vec<Arg>, Diagnostic> {
        if args.len() != params.len() || args.iter().all(|a| a.name.is_none()) {
            return Ok(args.to_vec());
        }
        let mut out: Vec<Option<Arg>> = vec![None; params.len()];
        for a in args.iter() {
            let Some(n) = &a.name else { continue };
            let Some(k) = params.iter().position(|p| *p == canon(n)) else {
                self.warn(format!("{display}: no argument is called '{n}' (they are {}): the arguments are taken by position", params.join(", ")), a.value.span());
                return Ok(args.iter().map(|a| Arg { name: None, value: a.value.clone() }).collect());
            };
            if out[k].is_some() {
                return Err(err(format!("{display}: the argument '{n}' is given twice"), span));
            }
            out[k] = Some(Arg { name: None, value: a.value.clone() });
        }
        let mut rest = args.iter().filter(|a| a.name.is_none()).cloned();
        Ok(out.into_iter().filter_map(|o| o.or_else(|| rest.next())).collect())
    }

    fn call(&mut self, name: &str, display: &str, args: &[Arg], span: Span, t: &mut Tape) -> Result<u32, Diagnostic> {
        // ---- a value in a named unit and back: in_unit(x, MPa), from_unit(y, kJ/kg)
        if name == "in_unit" || name == "from_unit" {
            if args.len() != 2 || args.iter().any(|a| a.name.is_some()) {
                return Err(err(format!("{display}(x, unit) takes a value and a unit, e.g. {display}(P, MPa)"), span));
            }
            let sp = args[1].value.span();
            let txt = self.b.src.get(sp.start..sp.end).unwrap_or("").trim().trim_matches(['\'', '"']).to_string();
            let u = parse_unit(&txt).map_err(|e| err(format!("{display}: {e}"), sp))?;
            let mu = self.b.m.unit_system.unit_for(u.dim);
            // a temperature difference (dK, dC, ...) converts by the degree
            // size alone, an absolute temperature with the scale offsets
            let mu = if u.is_delta() { Unit { offset: 0.0, ..mu } } else { mu };
            let (from, to) = if name == "in_unit" { (&mu, &u) } else { (&u, &mu) };
            // affine: y = a·x + c
            let c = from.convert(0.0, to);
            let a = from.convert(1.0, to) - c;
            let x = self.expr(&args[0].value, t)?;
            if let Op::Var(v) = t.ops[x as usize] {
                self.b.unit_args.push((v, u.clone(), display.to_string(), span));
            }
            if name == "in_unit" {
                // a plain number in the named unit: no dimension, so that no
                // display unit or unit check converts it again
                let x = t.push(Op::F1(F1::Opaque, x));
                let k = t.constant(a);
                let y = t.push(Op::F2(F2::Mul, x, k));
                let c = t.constant(c);
                return Ok(t.push(Op::F2(F2::Add, y, c)));
            }
            // back in model units, with the dimension of the named unit
            let x = t.push(Op::F1(F1::Opaque, x));
            let k = t.constant(a);
            let y = t.push(Op::F2(F2::Mul, x, k));
            let c = t.constant(c);
            self.const_dims.push((c, u.dim));
            return Ok(t.push(Op::F2(F2::Add, y, c)));
        }
        // ---- absolute temperature in the model's degree size
        if name == "abstemp" {
            if args.len() != 1 || args[0].name.is_some() {
                return Err(err(format!("{display}(T) takes one temperature, e.g. abstemp(T[1])"), span));
            }
            let u = self.b.m.unit_system.unit_for(Dim::TEMP);
            // (T·f + o) / f: K from °C, R from °F; unchanged in K and R
            let x = self.expr(&args[0].value, t)?;
            let c = t.constant(u.offset / u.factor);
            let z = t.push(Op::F2(F2::Add, x, c));
            // an absolute temperature, not a model temperature: no dimension,
            // or a display unit would add the offset again
            return Ok(t.push(Op::F1(F1::Opaque, z)));
        }
        // ---- EES unit conversions: convert(from, to), converttemp(from, to, T)
        if name == "convert" || name == "converttemp" {
            let n = if name == "convert" { 2 } else { 3 };
            if args.len() != n || args.iter().any(|a| a.name.is_some()) {
                return Err(err(
                    if n == 2 {
                        format!("{display}(from, to) takes two units, e.g. convert(kJ, J)")
                    } else {
                        format!("{display}(from, to, T) takes two temperature units and a value, e.g. converttemp(C, K, T)")
                    },
                    span,
                ));
            }
            let unit = |a: &Arg| -> Result<crate::units::Unit, Diagnostic> {
                let sp = a.value.span();
                let txt = self.b.src.get(sp.start..sp.end).unwrap_or("").trim().trim_matches(['\'', '"']).to_string();
                parse_unit(&txt).map_err(|e| err(format!("{display}: {e}"), sp))
            };
            let (from, to) = (unit(&args[0])?, unit(&args[1])?);
            if from.dim != to.dim {
                return Err(err(format!("{display}: '{}' and '{}' have different dimensions", from.symbol, to.symbol), span));
            }
            if n == 2 {
                // ratio of the scale factors (EES convert): a pure number
                return Ok(t.constant(from.factor / to.factor));
            }
            if from.dim != Dim::TEMP {
                return Err(err(format!("{display}: '{}' is not a temperature unit", from.symbol), span));
            }
            // T_to = (T_from * f_from + o_from - o_to) / f_to
            let x = self.expr(&args[2].value, t)?;
            let k = t.constant(from.factor / to.factor);
            let c = t.constant((from.offset - to.offset) / to.factor);
            let y = t.push(Op::F2(F2::Mul, x, k));
            let z = t.push(Op::F2(F2::Add, y, c));
            // the result is in the target scale, not in the model's
            // temperature unit: it must not take (or give) the dimension of
            // a model temperature, or a display unit would convert it again
            return Ok(t.push(Op::F1(F1::Opaque, z)));
        }
        // ---- definite integral: integral(expr, x, a, b), 20-point Gauss-Legendre
        if name == "integral" {
            if args.len() != 4 || args.iter().any(|a| a.name.is_some()) {
                return Err(err(format!("{display}(expression, x, from, to): the integral of the expression over x"), span));
            }
            let Expr::Var { name: var, idx, .. } = &args[1].value else {
                return Err(err(format!("{display}: the second argument is the variable of integration"), args[1].value.span()));
            };
            if !idx.is_empty() {
                return Err(err(format!("{display}: the variable of integration cannot be an array element"), args[1].value.span()));
            }
            let a = self.expr(&args[2].value, t)?;
            let b = self.expr(&args[3].value, t)?;
            let two = t.constant(2.0);
            let s = t.push(Op::F2(F2::Add, a, b));
            let mid = t.push(Op::F2(F2::Div, s, two));
            let d = t.push(Op::F2(F2::Sub, b, a));
            let half = t.push(Op::F2(F2::Div, d, two));
            let saved = self.bound.remove(var);
            let mut acc: Option<u32> = None;
            for (xi, wi) in gauss_legendre(20) {
                let k = t.constant(xi);
                let off = t.push(Op::F2(F2::Mul, half, k));
                let x = t.push(Op::F2(F2::Add, mid, off));
                self.bound.insert(var.clone(), x);
                let f = self.expr(&args[0].value, t);
                let f = match f {
                    Ok(f) => f,
                    Err(e) => {
                        self.bound.remove(var);
                        return Err(e);
                    }
                };
                let w = t.constant(wi);
                let wf = t.push(Op::F2(F2::Mul, w, f));
                acc = Some(match acc {
                    None => wf,
                    Some(p) => t.push(Op::F2(F2::Add, p, wf)),
                });
            }
            match saved {
                Some(n) => self.bound.insert(var.clone(), n),
                None => self.bound.remove(var),
            };
            return Ok(t.push(Op::F2(F2::Mul, half, acc.unwrap())));
        }
        // ---- unrolled reductions: sum(expr, i=a, b)
        if (name == "sum" || name == "product") && args.len() == 3 && args[1].name.is_some() {
            let var = canon(args[1].name.as_ref().unwrap());
            let a = self.b.int_eval(&args[1].value, &self.env)?;
            let bnd = self.b.int_eval(&args[2].value, &self.env)?;
            let mut acc: Option<u32> = None;
            let saved = self.env.get(&var).copied();
            // each term is written out: a huge range would take all memory
            let n = bnd.saturating_sub(a).max(-1).saturating_add(1);
            if n > MAX_UNROLL || self.b.unrolled + n > MAX_UNROLL_SUM {
                return Err(err(format!("{display}: range too large ({n} terms)"), span));
            }
            self.b.unrolled += n;
            for i in a..=bnd {
                self.env.insert(var.clone(), i as f64);
                let v = self.expr(&args[0].value, t)?;
                acc = Some(match acc {
                    None => v,
                    Some(p) => t.push(Op::F2(if name == "sum" { F2::Add } else { F2::Mul }, p, v)),
                });
            }
            match saved {
                Some(s) => self.env.insert(var, s),
                None => self.env.remove(&var),
            };
            return Ok(acc.unwrap_or_else(|| t.constant(if name == "sum" { 0.0 } else { 1.0 })));
        }
        if let Some(f) = math_f1(name) {
            let a = self.positional(args, 1, display, span, t)?;
            let a0 = if self.b.m.unit_system.degrees && matches!(f, F1::Sin | F1::Cos | F1::Tan) {
                let k = t.constant(std::f64::consts::PI / 180.0);
                t.push(Op::F2(F2::Mul, a[0], k))
            } else {
                a[0]
            };
            let r = t.push(Op::F1(f, a0));
            if self.b.m.unit_system.degrees && matches!(f, F1::Asin | F1::Acos | F1::Atan) {
                let k = t.constant(180.0 / std::f64::consts::PI);
                return Ok(t.push(Op::F2(F2::Mul, r, k)));
            }
            return Ok(r);
        }
        match name {
            "min" | "max" => {
                if args.is_empty() {
                    return Err(err(format!("{display}() needs arguments"), span));
                }
                let v: Vec<u32> = args.iter().map(|a| self.expr(&a.value, t)).collect::<Result<_, _>>()?;
                let f = if name == "min" { F2::Min } else { F2::Max };
                return Ok(v[1..].iter().fold(v[0], |acc, x| t.push(Op::F2(f, acc, *x))));
            }
            "average" => {
                if args.is_empty() {
                    return Err(err(format!("{display}() needs arguments"), span));
                }
                let v: Vec<u32> = args.iter().map(|a| self.expr(&a.value, t)).collect::<Result<_, _>>()?;
                let s = v[1..].iter().fold(v[0], |acc, x| t.push(Op::F2(F2::Add, acc, *x)));
                let n = t.constant(v.len() as f64);
                return Ok(t.push(Op::F2(F2::Div, s, n)));
            }
            "pow" | "atan2" | "mod" => {
                let a = self.positional(args, 2, display, span, t)?;
                let f = match name {
                    "pow" => F2::Pow,
                    "atan2" => F2::Atan2,
                    _ => F2::Mod,
                };
                let r = t.push(Op::F2(f, a[0], a[1]));
                if name == "atan2" && self.b.m.unit_system.degrees {
                    let k = t.constant(180.0 / std::f64::consts::PI);
                    return Ok(t.push(Op::F2(F2::Mul, r, k)));
                }
                return Ok(r);
            }
            "ifelse" => {
                let a = self.positional(args, 3, display, span, t)?;
                return Ok(t.push(Op::Select(a[0], a[1], a[2])));
            }
            "if" => {
                // EES IF(A, B, X, Y, Z)
                let a = self.positional(args, 5, display, span, t)?;
                let lt = t.push(Op::F2(F2::Lt, a[0], a[1]));
                let eq = t.push(Op::F2(F2::Eq, a[0], a[1]));
                let inner = t.push(Op::Select(eq, a[3], a[4]));
                return Ok(t.push(Op::Select(lt, a[2], inner)));
            }
            _ => {}
        }
        // ---- lookup tables
        if matches!(name, "lookup" | "interpolate" | "interpolate1" | "interpolate2" | "interpolate3" | "interpolate2dm") {
            return self.table_call(name, display, args, span, t);
        }
        // ---- thermophysical properties
        if let Some(r) = self.property_call(name, display, args, span, t)? {
            return Ok(r);
        }
        // ---- user functions
        if let Some(cell) = self.b.func_map.get(name).cloned() {
            let src = cell.source.as_ref().unwrap();
            if src.is_procedure {
                return Err(err(format!("'{}' is a Procedure; use `Call {}(...)`", src.display, src.display), span));
            }
            let args = self.by_name(args, &src.params, display, span)?;
            let a = self.positional(&args, src.params.len(), display, span, t)?;
            let f = Arc::new(UserFn { cell: cell.clone(), index: 0, label: src.display.clone() });
            return Ok(ext(t, f, &a));
        }
        Err(err(format!("unknown function '{display}'"), span))
    }

    /// `lookup`, `interpolate`, `interpolate1/2/3`, `interpolate2dm`.
    fn table_call(&mut self, name: &str, display: &str, args: &[Arg], span: Span, t: &mut Tape) -> Result<u32, Diagnostic> {
        use crate::lookup::{Kind, TableCall};
        let Some(first) = args.first() else {
            return Err(err(format!("{display}('table', ...): give the table (a CSV file) first"), span));
        };
        let tname = self.str_arg(first)?;
        let table = self.b.table(&tname, first.value.span())?;
        let label = format!("{display}('{tname}')");
        let is_text = |a: &Arg| matches!(&a.value, Expr::Str { .. }) || matches!(&a.value, Expr::Var { name, idx, .. } if idx.is_empty() && name.ends_with('$'));
        let (kind, nodes) = match name {
            "lookup" => {
                if args.len() != 3 || args.iter().any(|a| a.name.is_some()) {
                    return Err(err(format!("{display}('table', row, column) takes three arguments"), span));
                }
                let row = self.expr(&args[1].value, t)?;
                if is_text(&args[2]) {
                    let c = table.col(&self.str_arg(&args[2])?).map_err(|e| err(e, args[2].value.span()))?;
                    (Kind::Lookup(Some(c)), vec![row])
                } else {
                    let col = self.expr(&args[2].value, t)?;
                    (Kind::Lookup(None), vec![row, col])
                }
            }
            "interpolate2dm" => {
                if args.len() != 3 || args.iter().any(|a| a.name.is_some()) {
                    return Err(err(format!("{display}('table', x, y) takes three arguments"), span));
                }
                (Kind::Grid, vec![self.expr(&args[1].value, t)?, self.expr(&args[2].value, t)?])
            }
            _ => {
                let order = match name {
                    "interpolate1" => 1,
                    "interpolate2" => 2,
                    _ => 3,
                };
                let usage = format!("{display}('table', 'ColA', 'ColB', ColB=value [, first row, last row])");
                if !(4..=6).contains(&args.len()) || args[1].name.is_some() || args[2].name.is_some() {
                    return Err(err(usage, span));
                }
                let c1 = table.col(&self.str_arg(&args[1])?).map_err(|e| err(e, args[1].value.span()))?;
                let c2 = table.col(&self.str_arg(&args[2])?).map_err(|e| err(e, args[2].value.span()))?;
                let known = args[3].name.as_deref().ok_or_else(|| err(usage.clone(), args[3].value.span()))?;
                let k = table.col(known).map_err(|e| err(e, args[3].value.span()))?;
                let out = if k == c1 {
                    c2
                } else if k == c2 {
                    c1
                } else {
                    return Err(err(format!("{display}: '{known}' must be one of the two columns named before"), args[3].value.span()));
                };
                let n = table.rows();
                let row = |a: Option<&Arg>, default: usize| -> Result<usize, Diagnostic> {
                    match a {
                        None => Ok(default),
                        Some(a) => {
                            let v = self.b.const_eval(&a.value, &self.env).ok_or_else(|| err("first and last row must be constants", a.value.span()))?;
                            Ok(v.round().max(0.0) as usize)
                        }
                    }
                };
                let lo = row(args.get(4), 1)?.max(1);
                let hi = row(args.get(5), n)?;
                let hi = if hi == 0 || hi > n { n } else { hi };
                if hi < lo + 1 {
                    return Err(err(format!("{display}: rows {lo}..{hi} hold fewer than two points"), span));
                }
                (Kind::Interp(k, out, order, lo - 1, hi), vec![self.expr(&args[3].value, t)?])
            }
        };
        Ok(ext(t, Arc::new(TableCall { label, table, kind }), &nodes))
    }

    fn fluid_arg(&self, a: &Arg) -> Result<String, Diagnostic> {
        match &a.value {
            Expr::Var { display, idx, span, .. } if idx.is_empty() && a.name.is_none() && display.ends_with('$') => self.b.string_var(display, *span),
            Expr::Var { display, idx, .. } if idx.is_empty() && a.name.is_none() => Ok(display.clone()),
            Expr::Str { value, .. } => Ok(value.clone()),
            other => Err(err("expected a fluid name (e.g. CO2, Water, R134a, CO2::Ideal or 'IF97::Water')", other.span())),
        }
    }

    fn str_arg(&self, a: &Arg) -> Result<String, Diagnostic> {
        match &a.value {
            Expr::Str { value, .. } => Ok(value.clone()),
            Expr::Var { display, idx, span, .. } if idx.is_empty() && display.ends_with('$') => self.b.string_var(display, *span),
            Expr::Var { display, idx, .. } if idx.is_empty() => Ok(display.clone()),
            other => Err(err("expected a string", other.span())),
        }
    }

    fn check_fluid(&self, fluid: &str, span: Span) -> Result<(), Diagnostic> {
        if self.b.opts.check_fluids {
            props::backend::check_fluid(&props::coolprop_fluid(fluid)).map_err(|e| err(e, span))?;
        }
        Ok(())
    }

    fn property_call(&mut self, name: &str, display: &str, args: &[Arg], span: Span, t: &mut Tape) -> Result<Option<u32>, Diagnostic> {
        let us = self.b.m.unit_system.clone();
        // ---- EES humid air: enthalpy(AirH2O, T=, P=, w=), humrat(AirH2O, ...), ...
        let air_h2o = args.first().and_then(|a| self.fluid_arg(a).ok()).is_some_and(|f| props::is_humid_air(props::split_model(&f).0));
        // `Fluid::Ideal` has no saturation states
        let no_ideal = |fluid: &str| -> Result<(), Diagnostic> {
            if props::split_model(fluid).1 == props::Model::Ideal {
                return Err(err(format!("{display}: an ideal gas has no saturation states; use the real fluid ({})", props::split_model(fluid).0), span));
            }
            Ok(())
        };
        if air_h2o {
            let Some(out) = props::HaCall::output(name) else {
                return Err(err(format!("{display} is not available for AirH2O"), span));
            };
            let mut ins = Vec::new();
            let mut nodes = Vec::new();
            for a in &args[1..] {
                let Some(n) = &a.name else {
                    return Err(err(format!("{display}(AirH2O, ...): inputs must be named (T, P, w, R, B, D, h)"), a.value.span()));
                };
                let k = props::HaCall::input(n).ok_or_else(|| err(format!("unknown humid-air input '{n}' (use T, P, w, R, B = wet bulb, D = dew point, h)"), a.value.span()))?;
                ins.push(k);
                nodes.push(self.expr(&a.value, t)?);
            }
            if ins.len() != 3 || !ins.iter().any(|i| i.0 == "P") {
                return Err(err(format!("{display}(AirH2O, ...) needs P and two more inputs, e.g. T=..., P=..., R=..."), span));
            }
            let hc = props::HaCall { label: format!("{display}(AirH2O)"), out, ins, us };
            return Ok(Some(ext(t, Arc::new(hc), &nodes)));
        }
        // ---- latent heat: enthalpy_vaporization(Fluid, T=) or (Fluid, P=)
        if name == "enthalpy_vaporization" {
            let (Some(f), Some(a)) = (args.first(), args.get(1)) else {
                return Err(err(format!("{display}(Fluid, T=...) or {display}(Fluid, P=...)"), span));
            };
            let fluid = self.fluid_arg(f)?;
            self.check_fluid(&fluid, span)?;
            no_ideal(&fluid)?;
            let k = a.name.as_deref().and_then(Key::from_input).filter(|k| matches!(k, Key::T | Key::P)).ok_or_else(|| err(format!("{display}: give T=... or P=..."), span))?;
            let x = self.expr(&a.value, t)?;
            let mut h = [0u32; 2];
            for (i, q) in [1.0, 0.0].into_iter().enumerate() {
                let qn = t.constant(q);
                let pc = PropCall::new(format!("{display}({fluid})"), &fluid, Key::H, vec![k, Key::Q], Some(&us)).map_err(|e| err(e, span))?;
                h[i] = ext(t, Arc::new(pc), &[x, qn]);
            }
            return Ok(Some(t.push(Op::F2(F2::Sub, h[0], h[1]))));
        }
        if matches!(name, "enthalpy_formation" | "lhv" | "hhv") {
            // per kg of the fluid or mixture, a constant
            let [f] = args else { return Err(err(format!("{display}(Fluid) takes the fluid (or a mixture 'A[x]&B[y]') only"), span)) };
            let fluid = self.fluid_arg(f)?;
            let d = crate::combustion::molar(&fluid).map_err(|e| err(format!("{display}: {e}"), span))?;
            let per_mol = match name {
                "enthalpy_formation" => d.hf,
                "lhv" => d.lhv,
                _ => d.hhv,
            };
            // kJ/mol / (g/mol) = 1e6 J/kg; per kmol in a molar unit system
            let (si, dim) = if us.molar { (per_mol * 1e3, Dim::MOLAR_ENERGY) } else { (per_mol / d.m * 1e6, Dim::SPEC_ENERGY) };
            let v = us.unit_for(dim).from_si(si);
            let n = t.constant(v);
            self.const_dims.push((n, dim));
            return Ok(Some(n));
        }
        if name == "normalboilingpt" {
            // T_sat at 1 atm, a constant of the fluid
            let [f] = args else { return Err(err(format!("{display}(Fluid) takes the fluid only"), span)) };
            let fluid = self.fluid_arg(f)?;
            self.check_fluid(&fluid, span)?;
            no_ideal(&fluid)?;
            let base = props::split_model(&fluid).0;
            let pc = PropCall::new(format!("{display}({base})"), base, Key::T, vec![Key::P, Key::Q], Some(&us)).map_err(|e| err(e, span))?;
            use crate::funcs::ExtFn;
            let p = us.unit_for(Dim::PRESSURE).from_si(101_325.0);
            let v = pc.eval(&[p, 0.0]).map_err(|e| err(e, span))?;
            let n = t.constant(v);
            self.const_dims.push((n, Dim::TEMP));
            return Ok(Some(n));
        }
        let sat = match name {
            "t_sat" => Some((Key::T, Key::P)),
            "p_sat" => Some((Key::P, Key::T)),
            _ => None,
        };
        if let Some((out, inp)) = sat {
            if args.len() != 2 {
                return Err(err(format!("{display}(Fluid, {}=...) takes 2 arguments", if inp == Key::P { "P" } else { "T" }), span));
            }
            if let Some(k) = args[1].name.as_deref().and_then(Key::from_input).filter(|k| *k != inp) {
                let (want, other) = if inp == Key::P { ("P", "p_sat") } else { ("T", "t_sat") };
                let hint = if matches!(k, Key::T | Key::P) { format!(" (for the other one use {other})") } else { String::new() };
                return Err(err(format!("{display}(Fluid, {want}=...) does not take {}{hint}", args[1].name.as_deref().unwrap_or_default()), args[1].value.span()));
            }
            let fluid = self.fluid_arg(&args[0])?;
            self.check_fluid(&fluid, span)?;
            no_ideal(&fluid)?;
            let x = self.expr(&args[1].value, t)?;
            let q = t.constant(0.0);
            let pc = PropCall::new(format!("{display}({fluid})"), &fluid, out, vec![inp, Key::Q], Some(&us)).map_err(|e| err(e, span))?;
            return Ok(Some(ext(t, Arc::new(pc), &[x, q])));
        }
        if let Some(out) = props::property_function(name) {
            if args.is_empty() {
                return Err(err(format!("{display}() needs a fluid as first argument"), span));
            }
            let fluid = self.fluid_arg(&args[0])?;
            let mixture = fluid.contains('&');
            if !mixture {
                self.check_fluid(&fluid, span)?;
            }
            let mut keys = Vec::new();
            let mut nodes = Vec::new();
            for a in &args[1..] {
                let Some(n) = &a.name else {
                    return Err(err(format!("{display}: inputs must be named, e.g. P=..., T=..."), a.value.span()));
                };
                let k = Key::from_input(n).ok_or_else(|| err(format!("unknown property input '{n}' (use T, P, h, s, u, v, d, x)"), a.value.span()))?;
                keys.push(k);
                nodes.push(self.expr(&a.value, t)?);
            }
            let trivial = out.is_fluid_constant();
            // property model: `Fluid::Ideal`, `Fluid::Real`, or from the number of inputs
            let (base, model) = props::split_model(&fluid);
            let ideal = match model {
                props::Model::Ideal => true,
                props::Model::Real => false,
                props::Model::Auto => keys.len() == 1 && out != Key::SurfTension,
            };
            if mixture && self.b.opts.check_fluids {
                // the ideal-gas mixture needs its components only; the real
                // one also the binary interaction parameters of every pair
                if ideal && !trivial {
                    for c in props::coolprop_fluid(base).trim_start_matches("HEOS::").split('&') {
                        self.check_fluid(c.split('[').next().unwrap_or(c), span)?;
                    }
                } else if let Err(e) = props::backend::check_fluid(&props::coolprop_fluid(&fluid)) {
                    let hint = if e.contains("binary pair") {
                        format!("; CoolProp has no interaction parameters for that pair: the ideal-gas mixture {display}('{base}::Ideal', ...) needs none")
                    } else {
                        String::new()
                    };
                    return Err(err(format!("{e}{hint}"), span));
                }
            }
            if trivial {
                if !keys.is_empty() {
                    return Err(err(format!("{display}(Fluid) takes no state inputs"), span));
                }
            } else if ideal {
                // ideal gas: EES `enthalpy(CO2, T=T)`, or explicit `entropy(CO2::Ideal, T=T, P=P)`
                if keys.is_empty() {
                    return Err(err(format!("{display}({fluid}, ...): give the state inputs, e.g. T=..."), span));
                }
                let label = format!("{display}({base}, ideal gas)");
                let g = props::IdealGasCall::new(label, base, out, keys, Some(&us)).map_err(|e| err(e, span))?;
                return Ok(Some(ext(t, Arc::new(g), &nodes)));
            } else if keys.len() != 2 && !(out == Key::SurfTension && keys.len() == 1) {
                let hint = if model == props::Model::Real {
                    format!("{base}::Real is the real fluid, which needs two state inputs (use {base}::Ideal for the ideal gas)")
                } else {
                    "exactly two state inputs are required (one input, T, gives the ideal-gas value; Fluid::Ideal selects the ideal gas)".to_string()
                };
                return Err(err(format!("{display}: {hint}"), span));
            }
            if out == Key::SurfTension && keys.len() == 1 {
                keys.push(Key::Q);
                nodes.push(t.constant(0.0));
            }
            let label = format!("{display}({base})");
            let pc = PropCall::new(label, base, out, keys, Some(&us)).map_err(|e| err(e, span))?;
            if trivial {
                use crate::funcs::ExtFn;
                let v = pc.eval(&[]).map_err(|e| err(e, span))?;
                let n = t.constant(v);
                // molarmass(Fluid) is kg/kmol, Tcrit a temperature, ...
                self.const_dims.push((n, if us.molar { out.molar_dim() } else { out.dim() }));
                return Ok(Some(n));
            }
            return Ok(Some(ext(t, Arc::new(pc), &nodes)));
        }
        match name {
            "propssi" => {
                if args.len() != 6 {
                    return Err(err("PropsSI('Out', 'In1', v1, 'In2', v2, 'Fluid')", span));
                }
                let out = self.str_arg(&args[0])?;
                let n1 = self.str_arg(&args[1])?;
                let n2 = self.str_arg(&args[3])?;
                let fluid = self.str_arg(&args[5])?;
                self.check_fluid(&fluid, span)?;
                let v1 = self.expr(&args[2].value, t)?;
                let v2 = self.expr(&args[4].value, t)?;
                let label = format!("PropsSI({out},{fluid})");
                let keys = (Key::from_coolprop(&out), Key::from_input(&n1).or(Key::from_coolprop(&n1)), Key::from_input(&n2).or(Key::from_coolprop(&n2)));
                if let (Some(o), Some(a), Some(b)) = keys {
                    if let Ok(pc) = PropCall::new(label.clone(), &fluid, o, vec![a, b], None) {
                        return Ok(Some(ext(t, Arc::new(pc), &[v1, v2])));
                    }
                }
                let rc = RawCall { label, kind: RawKind::PropsSI { out, in1: n1, in2: n2, fluid: props::coolprop_fluid(&fluid) } };
                Ok(Some(ext(t, Arc::new(rc), &[v1, v2])))
            }
            "props1si" => {
                if args.len() != 2 {
                    return Err(err("Props1SI('Fluid', 'Out')", span));
                }
                let a = self.str_arg(&args[0])?;
                let b = self.str_arg(&args[1])?;
                // CoolProp accepts both argument orders
                let v =
                    props::backend::props1_si(&props::coolprop_fluid(&a), &b).or_else(|_| props::backend::props1_si(&props::coolprop_fluid(&b), &a)).map_err(|e| err(e, span))?;
                Ok(Some(t.constant(v)))
            }
            "hapropssi" => {
                if args.len() != 7 {
                    return Err(err("HAPropsSI('Out', 'In1', v1, 'In2', v2, 'In3', v3)", span));
                }
                let out = self.str_arg(&args[0])?;
                let n1 = self.str_arg(&args[1])?;
                let n2 = self.str_arg(&args[3])?;
                let n3 = self.str_arg(&args[5])?;
                let v1 = self.expr(&args[2].value, t)?;
                let v2 = self.expr(&args[4].value, t)?;
                let v3 = self.expr(&args[6].value, t)?;
                let rc = RawCall { label: format!("HAPropsSI({out})"), kind: RawKind::HAPropsSI { out, in1: n1, in2: n2, in3: n3 } };
                Ok(Some(ext(t, Arc::new(rc), &[v1, v2, v3])))
            }
            _ => Ok(None),
        }
    }
}
