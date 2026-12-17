//! Repository tasks, run as `cargo xtask <task>`.

mod config_doc;
mod site_ref;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("site-ref") => site_ref::run(args.iter().any(|a| a == "--check")),
        _ => {
            eprintln!("usage: cargo xtask site-ref [--check]");
            ExitCode::from(2)
        }
    }
}
