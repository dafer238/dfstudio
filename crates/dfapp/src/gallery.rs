//! Export gallery (test only): every plot, cycle diagram and component
//! chart of the built-in examples, in several styles and formats, written to
//! `$DF_GALLERY` for visual review. Without the variable it still builds
//! every figure and encodes it, as a smoke test.

#[cfg(test)]
mod tests {
    use crate::analysis::{run, Request};
    use crate::figplot::{mm_to_pt, render};
    use crate::figure::{encode, Format};
    use crate::plots::{PlotInputs, PlotKind, PlotsUi};
    use crate::plotstyle::{PlotStyle, Preset};

    fn out(dir: &Option<String>, name: &str, fig: &crate::figure::Figure, formats: &[Format]) {
        for f in formats {
            let b = encode(fig, *f, 300.0, name).unwrap();
            assert!(b.len() > 100, "{name}");
            if let Some(d) = dir {
                std::fs::write(format!("{d}/{name}.{}", f.ext()), b).unwrap();
            }
        }
    }

    #[test]
    fn export_gallery() {
        let dir = std::env::var("DF_GALLERY").ok();
        if let Some(d) = &dir {
            std::fs::create_dir_all(d).unwrap();
        }
        for t in &crate::templates::ALL {
            let mut s = crate::app::Settings::default();
            s.text = t.script.to_string();
            s.cycle = (t.diagram)();
            (t.studies)(&mut s);
            let a = run(Request {
                gen: 1,
                text: s.text.clone(),
                opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
                solve: true,
                solve_opts: Default::default(),
                warm: None,
                fallback: None,
                init: Default::default(),
            });
            let du = s.units_for(&a.model);
            for table in &mut s.tables {
                let _ = table.solve_now(&a, &du);
            }
            let stem = t.name.replace(' ', "_");
            let studies = crate::studies_ui::StudiesUi::default();
            let inp =
                PlotInputs { analysis: &a, tables: &s.tables, studies: &studies, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text, cycle: Some(&s.cycle) };
            let mut ui = PlotsUi::default();
            for (i, def) in s.plots.plots.iter().enumerate() {
                if def.kind == PlotKind::Surface {
                    continue;
                }
                for p in [Preset::Ieee, Preset::Elsevier, Preset::Nature, Preset::Presentation, Preset::Classic] {
                    let mut st = PlotStyle::preset(p);
                    let mut ps = s.plots.clone();
                    ps.apply_style(st.clone(), true);
                    let spec = ui.spec(&ps.plots[i], &inp, &st, false).unwrap();
                    let fig = render(&spec, &st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
                    let name = format!("{stem}_plot{i}_{p:?}");
                    out(&dir, &name, &fig, if p == Preset::Ieee { &Format::ALL } else { &[Format::Png] });
                    if p == Preset::Elsevier {
                        st.dark = true;
                        let fig = render(&spec, &st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
                        out(&dir, &format!("{name}_dark"), &fig, &[Format::Png]);
                    }
                }
            }
            let cinp = crate::cycle::CycleInputs { analysis: &a, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text };
            if let Some(fig) = crate::cycle::diagram_figure(&s.cycle, &cinp, 1.0) {
                out(&dir, &format!("{stem}_diagram"), &fig, &Format::ALL);
            }
            let st = PlotStyle::preset(Preset::Ieee);
            for c in &s.cycle.comps {
                let r = crate::components::report(&s.cycle, &cinp, c.id, Default::default());
                for ch in r.charts.iter().filter(|c| c.missing.is_empty()) {
                    let fig = render(&crate::components::chart_spec(ch, &st), &st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
                    let key = crate::components::chart_key(ch).replace(|c: char| !c.is_alphanumeric(), "_");
                    out(&dir, &format!("{stem}_{}_{key}", c.label.replace(|c: char| !c.is_alphanumeric(), "_")), &fig, &[Format::Png, Format::Svg]);
                }
            }
        }
    }

    /// The figure options of 1.6 (label placement with leader lines and
    /// boxes, data labels, hand-set limits, grid and legend colours) on the
    /// examples, written to `$DF_GALLERY` when set.
    #[test]
    fn options_gallery() {
        use crate::plots::DataLabels;
        let dir = std::env::var("DF_GALLERY").ok();
        if let Some(d) = &dir {
            std::fs::create_dir_all(d).unwrap();
        }
        for t in crate::templates::ALL.iter().filter(|t| t.name == "Simple Rankine" || t.name == "Simple Brayton") {
            let mut s = crate::app::Settings::default();
            s.text = t.script.to_string();
            (t.studies)(&mut s);
            let a = run(Request {
                gen: 1,
                text: s.text.clone(),
                opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
                solve: true,
                solve_opts: Default::default(),
                warm: None,
                fallback: None,
                init: Default::default(),
            });
            let du = s.units_for(&a.model);
            for table in &mut s.tables {
                let _ = table.solve_now(&a, &du);
            }
            let stem = t.name.replace(' ', "_");
            let studies = crate::studies_ui::StudiesUi::default();
            let inp =
                PlotInputs { analysis: &a, tables: &s.tables, studies: &studies, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text, cycle: Some(&s.cycle) };
            let mut ui = PlotsUi::default();
            let base = PlotStyle::preset(Preset::Ieee);
            let mut ps = s.plots.clone();
            ps.apply_style(base.clone(), true);
            for (i, def) in ps.plots.iter_mut().enumerate() {
                if def.kind == PlotKind::Surface {
                    continue;
                }
                let has_y2 = def.series.iter().any(|x| x.y2);
                let mut variants: Vec<(&str, PlotStyle, [Option<f64>; 6])> = vec![("leaders", base.clone(), [None; 6])];
                let mut boxed = base.clone();
                boxed.label_boxes = true;
                boxed.grid_color = Some([70, 110, 200]);
                boxed.grid_alpha = 0.35;
                boxed.legend_color = Some([255, 248, 220]);
                boxed.legend_alpha = 0.6;
                variants.push(("boxes_grid_legend", boxed, [None; 6]));
                if def.kind == PlotKind::XY {
                    for (k, x) in def.series.iter_mut().enumerate() {
                        if k == 0 {
                            x.data_labels = DataLabels::All;
                        } else {
                            x.data_labels = DataLabels::Selected;
                            x.label_points = "1, 4-5".into();
                        }
                    }
                    def.grid = true;
                }
                if def.kind == PlotKind::Property {
                    // process labels with typeset efficiencies (eta_s)
                    def.processes = true;
                }
                let spec0 = ui.spec(def, &inp, &base, false).unwrap();
                if def.kind == PlotKind::Property {
                    // zoom on the low-pressure side by hand
                    variants.push(("limits", base.clone(), [Some(0.0), Some(9.0), Some(0.0), Some(120.0), None, None]));
                } else {
                    let xs: Vec<f64> = spec0.series.iter().flat_map(|x| x.pts.iter().map(|p| p[0])).collect();
                    let (x0, x1) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                    let lim = [Some(x0), Some(x1), Some(0.0), None, if has_y2 { Some(0.0) } else { None }, None];
                    variants.push(("limits", base.clone(), lim));
                }
                for (tag, st, lim) in variants {
                    let mut spec = ui.spec(def, &inp, &st, false).unwrap();
                    spec.limits = lim;
                    let fig = render(&spec, &st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
                    out(&dir, &format!("{stem}_plot{i}_{tag}"), &fig, &[Format::Png, Format::Pdf, Format::Svg, Format::Emf]);
                }
            }
        }
    }

    /// Every kind of typeset name and unit in every format, written to
    /// `$DF_GALLERY` when set: accents (Q_dot, m_ddot, T_bar, h_hat,
    /// x_tilde, v_vec), Greek letters, sub- and superscripts, primes,
    /// degrees, unit exponents, in a plot title, axes, legend and labels.
    #[test]
    fn symbols_gallery() {
        use crate::figplot::{owned, Lbl, PlotSpec, SeriesSpec, TextSpec};
        use crate::plots::Marker;
        let dir = std::env::var("DF_GALLERY").ok();
        if let Some(d) = &dir {
            std::fs::create_dir_all(d).unwrap();
        }
        let names = ["Q_dot", "m_ddot", "T_bar", "h_hat", "x_tilde", "v_vec", "eta_is_t", "Delta T", "h|o_f", "s_prime", "Q\u{307} (combining)", "W_dot_net"];
        for preset in [Preset::Ieee, Preset::Nature] {
            let st = PlotStyle::preset(preset);
            let mut spec = PlotSpec { title: "Q_dot_in and eta_th against T_bar".into(), legend: true, grid: true, ..Default::default() };
            spec.x_label = owned(&crate::varname::head_segs("T_bar [C]"));
            spec.y_label = owned(&crate::varname::head_segs("Q_dot [kW]"));
            spec.y2_label = vec![Lbl::Name("eta_th".into()), Lbl::Text(" [".into()), Lbl::Unit("-".into()), Lbl::Text("]".into())];
            for (k, n) in names.iter().enumerate().take(6) {
                let mut s = SeriesSpec::line((0..6).map(|i| [i as f64 * 20.0, (k * 10 + i * i) as f64]).collect(), st.color(k), st.line_pt);
                s.label = owned(&crate::varname::label_segs(&format!("{n} [{}]", if k % 2 == 0 { "kJ/kg-K" } else { "kJ/kg-C" })));
                s.legend = true;
                s.marker = Marker::Circle;
                s.size = st.marker_pt;
                spec.series.push(s);
            }
            for (k, n) in names.iter().enumerate().skip(6) {
                spec.texts.push(TextSpec {
                    at: [10.0 + 15.0 * (k - 6) as f64, 40.0 + 3.0 * k as f64],
                    text: format!("{n} = 25 C"),
                    color: None,
                    above: true,
                    bold: false,
                    rel: 0.85,
                    pin: None,
                });
            }
            let fig = render(&spec, &st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
            out(&dir, &format!("symbols_{preset:?}"), &fig, &Format::ALL);
        }
    }

    /// A full report of every template, portrait and landscape, written to
    /// `$DF_GALLERY` when set.
    #[test]
    fn report_gallery() {
        use crate::report::{build, Content, Paper, ReportOpts};
        let dir = std::env::var("DF_GALLERY").ok();
        for t in &crate::templates::ALL {
            let mut s = crate::app::Settings::default();
            s.text = t.script.to_string();
            s.cycle = (t.diagram)();
            (t.studies)(&mut s);
            let a = run(Request {
                gen: 1,
                text: s.text.clone(),
                opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
                solve: true,
                solve_opts: Default::default(),
                warm: None,
                fallback: None,
                init: Default::default(),
            });
            let du = s.units_for(&a.model);
            for table in &mut s.tables {
                let _ = table.solve_now(&a, &du);
            }
            let st = PlotStyle::preset(Preset::Ieee);
            let size = (mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
            let studies = crate::studies_ui::StudiesUi::default();
            let role = |_: usize| "calc";
            let opts = ReportOpts::default();
            let src = crate::tables::Source {
                a: &a,
                units: &du,
                unit_prefs: Some(&s.unit_prefs),
                script: &s.text,
                init: &s.init,
                tables: &s.tables,
                opt: &s.opt,
                opt_result: None,
                opt_vars: &[],
                goal: None,
                cycle: &s.cycle,
                role: &role,
                reports: None,
            };
            let book = crate::tables::collect(&src, opts.include());
            let inp =
                PlotInputs { analysis: &a, tables: &s.tables, studies: &studies, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text, cycle: Some(&s.cycle) };
            let mut ui = PlotsUi::default();
            let mut ps = s.plots.clone();
            ps.apply_style(st.clone(), true);
            let plots = ps
                .plots
                .iter()
                .filter(|d| d.kind != PlotKind::Surface)
                .filter_map(|d| ui.spec(d, &inp, &st, false).map(|sp| (d.name.clone(), render(&sp, &st, size.0, size.1))))
                .collect();
            let cinp = crate::cycle::CycleInputs { analysis: &a, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text };
            let diagram = crate::cycle::diagram_figure(&s.cycle, &cinp, 1.0);
            let charts = crate::cycle::component_order(&s.cycle)
                .into_iter()
                .map(|(id, _, _)| {
                    let r = crate::components::report(&s.cycle, &cinp, id, s.cycle.path_diagram);
                    let figs = r.charts.iter().filter(|c| c.missing.is_empty()).map(|ch| render(&crate::components::chart_spec(ch, &st), &st, size.0, size.1)).collect();
                    (r.title.clone(), figs)
                })
                .collect();
            let c = Content { title: t.name.to_string(), subtitle: "Unit system: test".into(), script: s.text.clone(), book, plots, opt_plot: None, diagram, charts };
            let stem = t.name.replace(' ', "_");
            for (tag, o) in
                [("A4", opts.clone()), ("A4_landscape", ReportOpts { landscape: true, ..opts.clone() }), ("Letter", ReportOpts { paper: Paper::Letter, ..opts.clone() })]
            {
                let b = build(&c, &o);
                assert!(b.starts_with(b"%PDF") && b.len() > 5000, "{stem} {tag}");
                if let Some(d) = &dir {
                    std::fs::write(format!("{d}/{stem}_report_{tag}.pdf"), b).unwrap();
                }
            }
        }
    }

    /// Every kind of the "+ New plot" menu, as created (defaults), on the
    /// examples with a parametric table: built, drawn in every export
    /// format and written as Python, without a panic. Written to
    /// `$DF_GALLERY` when set.
    #[test]
    fn new_plot_kinds() {
        let dir = std::env::var("DF_GALLERY").ok();
        if let Some(d) = &dir {
            std::fs::create_dir_all(d).unwrap();
        }
        let t = crate::templates::ALL.iter().find(|t| t.name == "Simple Brayton").unwrap();
        let mut s = crate::app::Settings::default();
        s.text = t.script.to_string();
        (t.studies)(&mut s);
        let a = run(Request {
            gen: 1,
            text: s.text.clone(),
            opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
            solve: true,
            solve_opts: Default::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        });
        let du = s.units_for(&a.model);
        for table in &mut s.tables {
            let _ = table.solve_now(&a, &du);
        }
        let studies = crate::studies_ui::StudiesUi::default();
        let inp = PlotInputs { analysis: &a, tables: &s.tables, studies: &studies, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text, cycle: Some(&s.cycle) };
        let mut ui = PlotsUi::default();
        for (_, kinds) in PlotKind::MENU {
            for &kind in kinds.iter().filter(|k| **k != PlotKind::Surface) {
                let def = PlotsUi::new_plot(kind, &s.plots, &inp);
                for p in [Preset::Ieee, Preset::Presentation] {
                    let st = PlotStyle::preset(p);
                    let spec = ui.spec(&def, &inp, &st, false).unwrap();
                    let fig = render(&spec, &st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
                    let name = format!("new_{}_{p:?}", def.name.replace(' ', "_"));
                    out(&dir, &name, &fig, if p == Preset::Ieee { &Format::ALL } else { &[Format::Png] });
                    assert!(!ui.python(&def, &inp, &st).is_empty());
                }
            }
        }
    }
}
