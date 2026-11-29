// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::PathBuf;
use std::process::ExitCode;

use csrs_assets::{deps, manifest::Manifest, scan};

const USAGE: &str = "usage:
  csrs-assets scan <game-data> [-o <manifest.json>]
      Walk <game-data>/valve and <game-data>/cstrike with the CSJS packer's rules and
      write a manifest of asset names, sizes and SHA-256 hashes (stdout by default).
  csrs-assets deps <game-data> <map>...
      List the files each map names statically (used WADs, sky, entity paths, .res,
      side files) as TSV: asset, size, reasons. MISSING lines name absent files.
      A summary per map goes to stderr.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("csrs-assets: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("scan") => {
            let mut root = None;
            let mut output = None;
            let mut rest = args[1..].iter();
            while let Some(arg) = rest.next() {
                match arg.as_str() {
                    "-o" => output = Some(PathBuf::from(rest.next().ok_or("-o needs a path")?)),
                    _ if root.is_none() && !arg.starts_with('-') => root = Some(PathBuf::from(arg)),
                    _ => return Err(format!("unexpected argument {arg:?}\n{USAGE}")),
                }
            }
            let root = root.ok_or(USAGE)?;
            let result = scan::scan(&root).map_err(|e| e.to_string())?;
            eprintln!("{} files, {} bytes, {} skipped", result.files.len(), result.total_bytes(), result.skipped);
            let json = Manifest::new(result.files).to_json();
            match output {
                Some(path) => std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display())),
                None => {
                    print!("{json}");
                    Ok(())
                }
            }
        }
        Some("deps") => {
            let (root, maps) = match &args[1..] {
                [root, maps @ ..] if !maps.is_empty() && !root.starts_with('-') => (PathBuf::from(root), maps),
                _ => return Err(USAGE.to_string()),
            };
            let index = scan::index(&root).map_err(|e| e.to_string())?;
            for map in maps {
                let result = deps::deps(&index, map).map_err(|e| e.to_string())?;
                print!("{}", result.to_tsv());
                eprintln!("{}", result.summary());
            }
            Ok(())
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_string()),
    }
}
