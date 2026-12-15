// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use csrs_assets::{deps, manifest::Manifest, profile, scan, serve, sets, stage, trace, upload};

const USAGE: &str = "usage:
  csrs-assets scan <game-data> [-o <manifest.json>]
      Walk <game-data>/valve and <game-data>/cstrike with the CSJS packer's rules and
      write a manifest of asset names, sizes and SHA-256 hashes (stdout by default).
  csrs-assets deps <game-data> <map>...
      List the files each map names statically (used WADs, sky, entity paths, .res,
      side files) as TSV: asset, size, reasons. MISSING lines name absent files.
      A summary per map goes to stderr.
  csrs-assets trace <game-data> (<map>... | --all) -o <dir> [--image <image>] [--seconds <n>]
      Run the CSJS server image (default csjs-public-server) under strace in one
      throwaway container and write <dir>/<map>.opened.txt: every path the server
      opened under the game data while loading the map. Needs docker on the host.
  csrs-assets sets <game-data> <manifest.json> <traces-dir> [-o <manifest.json>]
      Add sets.global (intersection of all traces, minus WADs and BSPs) and per-map
      sets ((deps + trace) - global) for every <map>.opened.txt in <traces-dir>.
  csrs-assets plan-upload <game-data> <manifest.json> -o <plan.tsv> [-m <manifest.json>]
      Re-hash every manifest file, decide gzip or identity storage, and write the
      upload plan (object key a/<sha256[0..2]>/<sha256>, sizes, source path). -m writes
      the manifest with the storage fields filled in. No network access.
  csrs-assets stage <game-data> <manifest.json> <out-dir> [--overlay <profile-dir>] [--shared <stage-dir>]
      Write the upload tree outside any git work tree: a/<xx>/<sha256> objects (gzipped
      where the manifest says so, sizes checked), m/<build-id>.json and m/latest.json.
      --overlay finds a profile's files (a folder laid over cstrike/). A manifest naming
      a server-only file (rules/server-only.txt) is refused. --shared skips objects another
      stage already holds (serve --objects serves them from there).
  csrs-assets profile <manifest.json> <profile-dir> <list.txt>... [-o <manifest.json>]
      A profile manifest (optional assets): the profile folder's files that the lists
      name (patterns as for base, matched against the profile) added to the files and
      to sets.base, storage decided as plan-upload decides it. Server-only files are
      refused. rules/profile-zbot.txt and rules/profile-hostage-ai.txt are the lists.
  csrs-assets base <manifest.json> <base-list.txt>... [-o <manifest.json>]
      Set sets.base from lists of asset names (one per line, # comments; `*` matches
      any run of characters other than `/`, and a pattern must match a file) and remove
      them from every map set. Names already in global stay in global only.
      rules/client-base.txt is the list of client-side files from the client's source.
  csrs-assets serve <stage-dir> [--listen <addr:port>] [--origin <origin>] [--log <file>] [--objects <stage-dir>]
      Serve a staged tree locally over HTTP/1.1 with the hosting headers (default
      127.0.0.1:8081, Access-Control-Allow-Origin *). Only a/<xx>/<sha256>,
      m/<build-id>.json and m/latest.json are served. One TSV line per response
      (unix_ms, method, path, status, body bytes, peer) to --log or stdout. --objects
      serves a/ objects the stage lacks from another stage (a profile beside the reference).";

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

/// Positional arguments plus `-x value` options and bare `--flags`.
struct Args {
    positional: Vec<String>,
    options: BTreeMap<String, String>,
    flags: Vec<String>,
}

fn parse(args: &[String], with_value: &[&str], flags: &[&str]) -> Result<Args, String> {
    let mut parsed = Args { positional: Vec::new(), options: BTreeMap::new(), flags: Vec::new() };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if with_value.contains(&arg.as_str()) {
            let value = rest.next().ok_or_else(|| format!("{arg} needs a value"))?;
            parsed.options.insert(arg.clone(), value.clone());
        } else if flags.contains(&arg.as_str()) {
            parsed.flags.push(arg.clone());
        } else if arg.starts_with('-') {
            return Err(format!("unexpected argument {arg:?}\n{USAGE}"));
        } else {
            parsed.positional.push(arg.clone());
        }
    }
    Ok(parsed)
}

fn write_or_print(output: Option<&String>, text: &str) -> Result<(), String> {
    match output {
        Some(path) => std::fs::write(path, text).map_err(|e| format!("{path}: {e}")),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn index(root: &Path) -> Result<scan::Index, String> {
    scan::index(root).map_err(|e| e.to_string())
}

fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first() else { return Err(USAGE.to_string()) };
    let rest = &args[1..];
    match command.as_str() {
        "scan" => {
            let a = parse(rest, &["-o"], &[])?;
            let [root] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            let result = scan::scan(Path::new(root)).map_err(|e| e.to_string())?;
            eprintln!("{} files, {} bytes, {} skipped", result.files.len(), result.total_bytes(), result.skipped);
            write_or_print(a.options.get("-o"), &Manifest::new(result.files).to_json())
        }
        "deps" => {
            let a = parse(rest, &[], &[])?;
            let [root, maps @ ..] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            if maps.is_empty() {
                return Err(USAGE.to_string());
            }
            let index = index(Path::new(root))?;
            for map in maps {
                let result = deps::deps(&index, map).map_err(|e| e.to_string())?;
                print!("{}", result.to_tsv());
                eprintln!("{}", result.summary());
            }
            Ok(())
        }
        "trace" => {
            let a = parse(rest, &["-o", "--image", "--seconds"], &["--all"])?;
            let [root, maps @ ..] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            let out = PathBuf::from(a.options.get("-o").ok_or("trace needs -o <dir>")?);
            let image = a.options.get("--image").map_or(trace::DEFAULT_IMAGE, String::as_str);
            let seconds = match a.options.get("--seconds") {
                Some(s) => s.parse().map_err(|_| format!("--seconds: not a number: {s}"))?,
                None => trace::DEFAULT_SECONDS,
            };
            let index = index(Path::new(root))?;
            let maps: Vec<String> = if a.flags.iter().any(|f| f == "--all") {
                if !maps.is_empty() {
                    return Err("give maps or --all, not both".to_string());
                }
                index
                    .files
                    .keys()
                    .filter_map(|n| n.strip_prefix("cstrike/maps/")?.strip_suffix(".bsp").map(str::to_string))
                    .collect()
            } else {
                maps.iter().map(|m| deps::map_name(m).map_err(|e| e.to_string())).collect::<Result<_, _>>()?
            };
            if maps.is_empty() {
                return Err(USAGE.to_string());
            }
            if let Some(m) = maps.iter().find(|m| index.get(&format!("cstrike/maps/{m}.bsp")).is_none()) {
                return Err(format!("map not found: cstrike/maps/{m}.bsp"));
            }
            std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            eprintln!("tracing {} map(s) with {image}, {seconds} s each", maps.len());
            let traces = trace::run(Path::new(root), image, seconds, &maps)?;
            for (map, paths) in &traces {
                let path = out.join(trace::file_name(map));
                let mut text = paths.join("\n");
                text.push('\n');
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                eprintln!("{map}: {} paths opened", paths.len());
            }
            Ok(())
        }
        "sets" => {
            let a = parse(rest, &["-o"], &[])?;
            let [root, manifest_path, traces_dir] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            let index = index(Path::new(root))?;
            let mut manifest = Manifest::read(Path::new(manifest_path))?;
            let mut inputs = BTreeMap::new();
            let entries = std::fs::read_dir(traces_dir).map_err(|e| format!("{traces_dir}: {e}"))?;
            for entry in entries {
                let path = entry.map_err(|e| format!("{traces_dir}: {e}"))?.path();
                let Some(map) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".opened.txt")) else {
                    continue;
                };
                let map = deps::map_name(map).map_err(|e| e.to_string())?;
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let raw: Vec<String> = text.lines().map(str::to_string).collect();
                let static_deps = deps::deps(&index, &map).map_err(|e| e.to_string())?;
                inputs.insert(map, (static_deps, sets::filter(&index, &raw)));
            }
            if inputs.len() < 2 {
                eprintln!("warning: {} trace(s); global is only meaningful as an intersection of several maps", inputs.len());
            }
            for (map, (_, t)) in &inputs {
                eprintln!(
                    "{map}: trace kept {} files; dropped {} dirs, {} unlisted, {} WADs, {} BSPs",
                    t.assets.len(),
                    t.dirs,
                    t.unlisted,
                    t.wads,
                    t.bsps
                );
            }
            let summary = sets::apply(&mut manifest, &index, &inputs)?;
            manifest.stamp();
            eprintln!("global: {} files, {} B", summary.global_files, summary.global_bytes);
            eprintln!("map\tdeps\ttrace_only\tfiles\tbytes");
            for (map, (d, t, files, bytes)) in &summary.maps {
                eprintln!("{map}\t{d}\t{t}\t{files}\t{bytes}");
            }
            write_or_print(a.options.get("-o"), &manifest.to_json())
        }
        "plan-upload" => {
            let a = parse(rest, &["-o", "-m"], &[])?;
            let [root, manifest_path] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            let output = a.options.get("-o").ok_or("plan-upload needs -o <plan.tsv>")?;
            let root = Path::new(root);
            let index = index(root)?;
            let mut manifest = Manifest::read(Path::new(manifest_path))?;
            let plan = upload::plan(&mut manifest, &index, root)?;
            manifest.stamp();
            std::fs::write(output, plan.to_tsv()).map_err(|e| format!("{output}: {e}"))?;
            eprintln!("{}", plan.summary());
            if let Some(path) = a.options.get("-m") {
                std::fs::write(path, manifest.to_json()).map_err(|e| format!("{path}: {e}"))?;
            }
            Ok(())
        }
        "stage" => {
            let a = parse(rest, &["--overlay", "--shared"], &[])?;
            let [root, manifest_path, out] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            let index = index(Path::new(root))?;
            let overlay = a.options.get("--overlay").map(|d| scan::index_game_dir(Path::new(d), "cstrike").map_err(|e| e.to_string())).transpose()?;
            let manifest = Manifest::read(Path::new(manifest_path))?;
            let shared = a.options.get("--shared").map(PathBuf::from);
            let staged = stage::stage_with(&manifest, &index, overlay.as_ref(), shared.as_deref(), Path::new(out))?;
            eprintln!(
                "{} objects written, {} kept, {} in the shared stage, {} B; manifest {}, then m/latest.json",
                staged.written, staged.kept, staged.shared, staged.bytes, staged.manifest_key
            );
            Ok(())
        }
        "base" => {
            let a = parse(rest, &["-o"], &[])?;
            let [manifest_path, lists @ ..] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            if lists.is_empty() {
                return Err(USAGE.to_string());
            }
            let mut manifest = Manifest::read(Path::new(manifest_path))?;
            let lists = lists
                .iter()
                .map(|l| std::fs::read_to_string(l).map(|t| (l.clone(), t)).map_err(|e| format!("{l}: {e}")))
                .collect::<Result<Vec<_>, _>>()?;
            let names = sets::base_names(&manifest, &lists)?;
            let summary = sets::apply_base(&mut manifest, &names)?;
            manifest.validate()?;
            manifest.stamp();
            eprintln!(
                "base: {} files, {} B ({} already in global); {} map-set entries moved to base",
                summary.files, summary.bytes, summary.in_global, summary.removed_from_maps
            );
            write_or_print(a.options.get("-o"), &manifest.to_json())
        }
        "profile" => {
            let a = parse(rest, &["-o"], &[])?;
            let [manifest_path, dir, lists @ ..] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            if lists.is_empty() {
                return Err(USAGE.to_string());
            }
            let mut manifest = Manifest::read(Path::new(manifest_path))?;
            let overlay = scan::index_game_dir(Path::new(dir), "cstrike").map_err(|e| e.to_string())?;
            let lists = lists
                .iter()
                .map(|l| std::fs::read_to_string(l).map(|t| (l.clone(), t)).map_err(|e| format!("{l}: {e}")))
                .collect::<Result<Vec<_>, _>>()?;
            let s = profile::add_profile(&mut manifest, &overlay, &lists)?;
            manifest.stamp();
            eprintln!(
                "profile: {} files added ({} gzipped), {} already in the reference; sets.base +{} files, +{} B; {} profile files left out ({} server-only)",
                s.added, s.gzipped, s.shared, s.base_files, s.base_bytes, s.left_out, s.server_only
            );
            write_or_print(a.options.get("-o"), &manifest.to_json())
        }
        "serve" => {
            let a = parse(rest, &["--listen", "--origin", "--log", "--objects"], &[])?;
            let [dir] = a.positional.as_slice() else { return Err(USAGE.to_string()) };
            let origin = a.options.get("--origin").cloned().unwrap_or_else(|| "*".to_string());
            serve::check_origin(&origin)?;
            let listen = a.options.get("--listen").map_or("127.0.0.1:8081", String::as_str);
            let log: Box<dyn std::io::Write + Send> = match a.options.get("--log") {
                Some(path) => Box::new(
                    std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| format!("{path}: {e}"))?,
                ),
                None => Box::new(std::io::stdout()),
            };
            let objects = a.options.get("--objects").map(|d| serve::root(d)).transpose()?;
            serve::serve(serve::Config { root: serve::root(dir)?, allow_origin: origin, objects }, listen, log)
        }
        "-h" | "--help" => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_string()),
    }
}
