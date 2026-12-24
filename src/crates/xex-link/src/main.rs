//! Link a fully-linked PPC ELF executable into an Xbox 360 XEX.
//!
//! This is the single post-link step of the toolchain: it takes the ELF that
//! rustc/clang + rust-lld produce and emits a devkit-signed XEX that Xenia (and
//! the devkit) load directly. The intermediate PE image is built in memory; no
//! separate ELF-to-EXE or EXE-to-XEX tool is required. `link-script` writes
//! the GNU ld script that the ELF is linked with, from the same manifest.
//! `--xdk-pe` takes a module of the Xbox 360 SDK in place of the ELF.

mod args;
mod elf;
mod error;
mod exports;
mod imports;
mod kind;
mod layout;
mod link;
mod listing;
mod manifest;
mod pdata;
mod pe;
mod relocations;
mod resources;
mod script;
mod xdk;

use std::process::ExitCode;

use crate::args::Command;
use crate::args::USAGE;
use crate::error::Report;
use crate::error::Result;
use crate::error::io;
use crate::link::link;
use crate::listing::imports;
use crate::script::link_script;

fn run(command: Command) -> Result<()> {
    match command {
        Command::Link(config) => link(config),
        Command::LinkScript { output, manifest } => io(&output, std::fs::write(&output, link_script(&manifest))),
        Command::Imports { input, expect } => imports(&input, &expect),
    }
}

fn fail(report: &Report) -> ExitCode {
    eprintln!("xex-link: {report:?}");

    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let command = match Command::from_args() {
        Ok(command) => command,
        Err(report) => {
            let status = fail(&report);
            eprintln!("\n{USAGE}");
            return status;
        }
    };

    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(report) => fail(&report),
    }
}
