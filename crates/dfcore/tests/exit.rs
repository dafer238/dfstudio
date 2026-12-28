//! End of the process while other threads use CoolProp.

use dfcore::props::{backend::props, Key};

const CHILD: &str = "DFCORE_EXIT_CHILD";

/// Body of the child processes of the next test; does nothing otherwise.
#[test]
fn child_ends_with_threads_running() {
    let Ok(wait_us) = std::env::var(CHILD) else { return };
    for t in 0..6 {
        std::thread::spawn(move || {
            for f in ["Water", "CO2", "Air", "Nitrogen", "R134a", "Oxygen", "Argon", "Methane"] {
                props(f, Key::H, &[Key::P, Key::T], &[1e5, 400.0], None).unwrap();
            }
            for k in 0..40 * t {
                props("CO2", Key::T, &[Key::P, Key::H], &[8e6 + 100.0 * k as f64 + t as f64, 4e5], None).unwrap();
            }
        });
    }
    props("Water", Key::H, &[Key::P, Key::T], &[1e5, 401.0], None).unwrap();
    std::thread::sleep(std::time::Duration::from_micros(wait_us.parse().unwrap()));
}

/// CoolProp destroys its tables when the process ends. Threads that still
/// calculate, or that end at that moment and free their states, must not
/// touch them ("double free or corruption", and an abort at exit).
#[test]
fn process_ends_cleanly_while_threads_calculate() {
    let exe = std::env::current_exe().unwrap();
    for wait_us in [100, 2_000, 5_000, 10_000, 20_000, 40_000] {
        let out = std::process::Command::new(&exe).args(["--exact", "child_ends_with_threads_running"]).env(CHILD, wait_us.to_string()).output().unwrap();
        assert!(out.status.success(), "{:?} after {wait_us} us: {}", out.status, String::from_utf8_lossy(&out.stderr));
    }
}
