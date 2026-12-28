//! DeltaF Studio desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysis;
mod app;
#[cfg(all(test, feature = "bench-io"))]
mod bench_io;
mod chartpy;
mod charts;
mod chartview;
mod clipboard;
mod cmap;
mod colour_ui;
mod completion;
mod components;
mod curves;
mod cycle;
mod deps;
mod editor;
mod export_ui;
mod expr;
mod figplot;
mod figure;
mod find;
mod format;
mod gallery;
mod icons;
mod labels;
mod library;
mod markdown;
mod mixture_ui;
mod numfmt;
mod pdf;
mod pinch;
mod plots;
mod plotstyle;
mod project;
mod psychro;
mod recent;
mod report;
mod sankey;
mod sidebar;
mod studies_ui;
mod support;
mod tables;
mod templates;
mod units_ui;
mod varname;
mod vle;

/// `dfstudio --report project.df report.pdf`: solve a project and write its
/// cycle-diagram report without opening a window.
fn report(args: &[String]) -> std::process::ExitCode {
    use std::process::ExitCode;
    let (Some(src), Some(out)) = (args.get(2), args.get(3)) else {
        eprintln!("usage: dfstudio --report project.df report.pdf");
        return ExitCode::from(2);
    };
    let f = match dfcore::dffile::DfFile::load(src) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{src}: {e}");
            return ExitCode::from(1);
        }
    };
    let mut s = app::Settings::default();
    let (files, _, lost) = project::apply_df(f, &mut s);
    if !lost.is_empty() {
        eprintln!("{src}: could not read: {}", lost.join(", "));
    }
    let a = analysis::run(analysis::Request {
        gen: 1,
        text: s.text.clone(),
        opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: project::script_files(&files, std::path::Path::new(src).parent()) },
        solve: true,
        solve_opts: Default::default(),
        warm: None,
        fallback: None,
        init: s.init.clone().into(),
    });
    let converged = a.solution.as_ref().is_some_and(|x| x.converged);
    let _units = dfcore::units::enter_ctx(&a.model.units);
    let bytes = cycle::report_pdf(&s.cycle, &cycle::CycleInputs { analysis: &a, display_units: &s.units_for(&a.model), unit_prefs: Some(&s.unit_prefs), script: &s.text });
    if let Err(e) = std::fs::write(out, bytes) {
        eprintln!("{out}: {e}");
        return ExitCode::from(1);
    }
    println!("wrote {out}{}", if converged { "" } else { " (solution NOT converged)" });
    if converged {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// `dfstudio --write-examples DIR`: write the built-in templates as example
/// projects (equations, solution and cycle diagram), for the installers.
fn write_examples(args: &[String]) -> i32 {
    let Some(dir) = args.get(2) else {
        eprintln!("usage: dfstudio --write-examples DIR");
        return 2;
    };
    let dir = std::path::Path::new(dir);
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("{}: {e}", dir.display());
        return 1;
    }
    let mut code = 0;
    for t in &templates::ALL {
        let mut s = app::Settings::default();
        s.text = t.script.to_string();
        s.cycle = (t.diagram)();
        (t.studies)(&mut s);
        let a = analysis::run(analysis::Request {
            gen: 1,
            text: s.text.clone(),
            opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
            solve: true,
            solve_opts: Default::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        });
        if !a.solution.as_ref().is_some_and(|x| x.converged) {
            eprintln!("{}: not converged", t.name);
            code = 1;
        }
        // solve the parametric tables so their plots show when the example opens
        let du = s.units_for(&a.model);
        for table in &mut s.tables {
            match table.solve_now(&a, &du) {
                Ok(()) if table.converged.iter().all(|c| *c) => {}
                Ok(()) => eprintln!("{}: some parametric rows did not converge", t.name),
                Err(e) => {
                    eprintln!("{}: parametric table: {e}", t.name);
                    code = 1;
                }
            }
        }
        let p = dir.join(format!("{}.df", t.name));
        match project::to_df(&s, &Default::default(), Some(&a), &[], &Default::default()).save(&p) {
            Ok(()) => println!("wrote {}", p.display()),
            Err(e) => {
                eprintln!("{}: {e}", p.display());
                code = 1;
            }
        }
    }
    code
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--write-examples") {
        std::process::exit(write_examples(&args));
    }
    if args.get(1).map(String::as_str) == Some("--report") {
        std::process::exit(match report(&args) {
            c if c == std::process::ExitCode::SUCCESS => 0,
            _ => 1,
        });
    }
    let file = std::env::args().nth(1);
    // OpenGL (glow) first. Where it is not available, as on virtual machines
    // and remote sessions without a GPU (Windows offers only OpenGL 1.1
    // there), fall back to wgpu, which uses Direct3D 12 (with its software
    // renderer) on Windows and Vulkan or Metal elsewhere.
    match run(eframe::Renderer::Glow, file.clone()) {
        Err(e) => {
            eprintln!("OpenGL renderer unavailable ({e}); trying wgpu");
            run(eframe::Renderer::Wgpu, file)
        }
        ok => ok,
    }
}

fn run(renderer: eframe::Renderer, file: Option<String>) -> eframe::Result {
    let opts = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("DeltaF Studio")
            .with_app_id("dfstudio")
            .with_icon(eframe::egui::IconData { rgba: include_bytes!("../../../packaging/icons/icon_64.rgba").to_vec(), width: 64, height: 64 })
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native("DeltaF Studio", opts, Box::new(move |cc| Ok(Box::new(app::DfApp::new(cc, file)))))
}
