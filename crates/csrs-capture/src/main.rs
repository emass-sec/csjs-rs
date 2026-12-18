// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::Path;
use std::process::ExitCode;

use csrs_capture::{format, proxy, summary};

const USAGE: &str = "usage:
  csrs-capture proxy --listen <addr:port> --upstream <host:port> -o <file.cap> [--delay-ms <up>[,<down>]]
      Forward every TCP connection on --listen to --upstream, unchanged, and record the
      WebSocket messages of both directions in <file.cap> (keep it under private/).
      --delay-ms holds each direction for a one-way delay before passing it on: <up> ms to the
      server, <down> ms to the client (default: <up>). The simulated round trip is up + down
      (--delay-ms 50 adds 100 ms). Records carry the time the proxy read them, before the delay.
  csrs-capture summary <file.cap> [--prefix]
      Per connection and direction: datagrams by header class (out-of-band, split,
      compressed, netchan), bytes, out-of-band commands, protocol errors.
  csrs-capture dump <file.cap> [--conn <n>] [--limit <n>] [--prefix]
      One line per record with the first bytes (default limit 200).
  --prefix (summary, dump): read the records before the first bad one, for a capture whose
      writer died, and say on stderr where reading stopped.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => {
            eprintln!("csrs-capture: {m}");
            ExitCode::FAILURE
        }
    }
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn read(path: &str, args: &[String]) -> Result<Vec<format::Record>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if !args.iter().any(|a| a == "--prefix") {
        return format::read_all(&bytes).map_err(|e| format!("{path}: {e}"));
    }
    let (records, stop) = format::read_prefix(&bytes).map_err(|e| format!("{path}: {e}"))?;
    if let Some(e) = stop {
        eprintln!("csrs-capture: {path}: read {} records, then stopped: {e}", records.len());
    }
    Ok(records)
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("proxy") => {
            let need = |n: &str| opt(args, n).ok_or(format!("proxy needs {n}\n{USAGE}"));
            let ms = |v: &str| v.parse::<u64>().map(std::time::Duration::from_millis).map_err(|e| format!("--delay-ms {v}: {e}"));
            let delay = match opt(args, "--delay-ms") {
                None => [std::time::Duration::ZERO; 2],
                Some(v) => match v.split_once(',') {
                    Some((up, down)) => [ms(up)?, ms(down)?],
                    None => [ms(v)?; 2],
                },
            };
            proxy::run(need("--listen")?, need("--upstream")?, Path::new(need("-o")?), delay).map_err(|e| e.to_string())
        }
        Some("summary") => {
            let path = args.get(1).ok_or(USAGE)?;
            print!("{}", summary::summary(&read(path, args)?));
            Ok(())
        }
        Some("dump") => {
            let path = args.get(1).ok_or(USAGE)?;
            let num = |n: &str| opt(args, n).map(|v| v.parse::<u64>().map_err(|e| format!("{n}: {e}"))).transpose();
            let conn = num("--conn")?.map(|c| c as u32);
            let limit = num("--limit")?.unwrap_or(200) as usize;
            print!("{}", summary::dump(&read(path, args)?, conn, limit));
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}
