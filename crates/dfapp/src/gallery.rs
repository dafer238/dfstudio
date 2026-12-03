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
                init: Default::default(),
            });
            let du = s.units_for(&a.model);
            for table in &mut s.tables {
                let _ = table.solve_now(&a, &du);
            }
            let stem = t.name.replace(' ', "_");
            let studies = crate::studies_ui::StudiesUi::default();
            let inp = PlotInputs { analysis: &a, tables: &s.tables, studies: &studies, display_units: &du, script: &s.text };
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
            let cinp = crate::cycle::CycleInputs { analysis: &a, display_units: &du, script: &s.text };
            if let Some(fig) = crate::cycle::diagram_figure(&s.cycle, &cinp, 180.0) {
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
}
