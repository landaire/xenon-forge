//! `xex-relocations attach` makes a XEX of the Xbox 360 SDK relocatable, and
//! `xex-relocations rebase` moves a relocatable XEX to another load address.

use std::fs;
use std::io;
use std::num::ParseIntError;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;
use thiserror::Error;
use xex_relocations::RelocationError;
use xex_relocations::attach_pe;
use xex_relocations::rebase;

#[derive(Debug, Parser)]
#[command(about = "Makes XEX files relocatable and moves them to other load addresses")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Add the base relocations of a PE file to the XEX that ImageXex made from it
    Attach {
        xex: PathBuf,
        /// The PE file, linked by the SDK without /FIXED
        #[arg(long)]
        pe: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Move a relocatable XEX, as if it had been linked at the new address
    Rebase {
        xex: PathBuf,
        /// A multiple of 64 KB in the 256 MB region of the old address, in hexadecimal
        #[arg(long, value_parser = parse_address)]
        load_address: u32,
        #[arg(short, long)]
        output: PathBuf,
    },
}

#[derive(Debug, Error)]
enum CommandError {
    #[error("cannot read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("cannot write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("{}: {source}", xex.display())]
    Relocation { xex: PathBuf, source: RelocationError },
}

fn parse_address(text: &str) -> Result<u32, ParseIntError> {
    u32::from_str_radix(text.strip_prefix("0x").unwrap_or(text), 16)
}

fn read(path: &Path) -> Result<Vec<u8>, CommandError> {
    fs::read(path).map_err(|source| CommandError::Read { path: path.to_owned(), source })
}

fn run(command: Command) -> Result<(), CommandError> {
    let (xex, output, result) = match command {
        Command::Attach { xex, pe, output } => {
            let result = attach_pe(&read(&xex)?, &read(&pe)?);
            (xex, output, result)
        }
        Command::Rebase { xex, load_address, output } => {
            let result = rebase(&read(&xex)?, load_address);
            (xex, output, result)
        }
    };
    let data = result.map_err(|source| CommandError::Relocation { xex, source })?;

    fs::write(&output, data).map_err(|source| CommandError::Write { path: output, source })
}

fn main() -> ExitCode {
    let Err(error) = run(Arguments::parse().command) else {
        return ExitCode::SUCCESS;
    };

    eprintln!("xex-relocations: {error}");

    ExitCode::FAILURE
}
