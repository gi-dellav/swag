//! `swag` — static webapp generator.
//!
//! Thin clap-derive CLI over [`swag_corelib`]: this crate parses arguments,
//! prompts for missing values and renders results. All behaviour lives in the
//! library.

mod cli;
mod commands;
mod output;
mod prompt;

use clap::Parser;
use swag_corelib::Error;

fn main() {
    let code = match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("swag: {err}");
            1
        }
    };
    // `std::process::exit` after all output is flushed: `println!` panics on
    // a broken pipe otherwise, and nothing else needs unwinding.
    std::process::exit(code);
}

fn run() -> Result<i32, Error> {
    commands::dispatch(cli::Cli::parse())
}
