//! Generate the committed reference inventory JSON files from raw extractions.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use magick_harness::inventory::{build_inventory, layout_probe_source, parse_clang_ast};

#[derive(Parser, Debug)]
#[command(
    name = "inventory-gen",
    about = "Generate reference inventory artifacts"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Build the six inventory JSON files from a raw extraction directory.
    Build {
        /// Directory containing meta.json, help.txt, formats.txt, nm.txt, ast.json and layout.txt.
        raw_dir: PathBuf,
        /// Output directory for the generated JSON files.
        out_dir: PathBuf,
    },
    /// Emit the C layout probe from a Clang AST JSON dump.
    EmitLayoutProbe {
        /// Clang `-ast-dump=json` output.
        ast_json: PathBuf,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Build { raw_dir, out_dir } => {
            let stats = build_inventory(&raw_dir, &out_dir)?;
            println!(
                "inventory: {} commands, {} options, {} formats, {} symbols, {} structs, {} enums",
                stats.commands,
                stats.options,
                stats.formats,
                stats.symbols,
                stats.structs,
                stats.enums
            );
        }
        Command::EmitLayoutProbe { ast_json } => {
            let text = fs::read_to_string(&ast_json)
                .with_context(|| format!("reading {}", ast_json.display()))?;
            let decls = parse_clang_ast(&text).map_err(anyhow::Error::msg)?;
            print!("{}", layout_probe_source(&decls));
        }
    }
    Ok(())
}
