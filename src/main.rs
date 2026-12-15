//! SigmaOS-appstream-metadata — metainfo validation/install CLI.
//!
//! Commands:
//!   metadata validate FILE.metainfo.xml   Validate one file
//!   metadata validate-dir DIR             Validate all in a dir
//!   metadata install FILE [--system]      Install into metainfo dir
//!   metadata uninstall FILE               Remove installed file
//!   metadata list [--system]              List installed files
//!
//! User dir: $XDG_DATA_HOME/metainfo or ~/.local/share/metainfo.
//! System dir (--system): /usr/share/metainfo.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use appstream_metadata::{
    install, installed, system_metainfo_dir, uninstall, user_metainfo_dir, validate_dir,
    validate_file, DirReport,
};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-appstream-metadata: {msg}");
    ExitCode::FAILURE
}

const USAGE: &str = "usage: sigmaos-appstream-metadata <command>\n\
         \n\
         commands:\n\
         \x20 validate FILE.metainfo.xml\n\
         \x20 validate-dir DIR\n\
         \x20 install FILE.metainfo.xml [--system]\n\
         \x20 uninstall FILE.metainfo.xml [--system]\n\
         \x20 list [--system]";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn dest_dir(args: &[String]) -> PathBuf {
    if args.iter().any(|a| a == "--system") {
        system_metainfo_dir()
    } else {
        user_metainfo_dir()
    }
}

fn print_validation(path: &Path, v: &appstream_metadata::Validation) {
    println!("{}: {} — {}", path.display(), v.id, v.name);
    println!("  summary: {}", v.summary);
    for w in &v.warnings {
        println!("  warning: {w}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        help();
    }
    let positional: Vec<&String> = args[1..].iter().filter(|a| !a.starts_with('-')).collect();

    match args[0].as_str() {
        "validate" => {
            let Some(f) = positional.first() else { usage() };
            match validate_file(Path::new(f)) {
                Ok(v) => {
                    print_validation(Path::new(f), &v);
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "validate-dir" => {
            let Some(d) = positional.first() else { usage() };
            match validate_dir(Path::new(d)) {
                Ok(report) => {
                    let DirReport { ok, errors } = report;
                    for (p, v) in &ok {
                        println!("OK   {}", p.display());
                        for w in &v.warnings {
                            println!("     warning: {w}");
                        }
                    }
                    for (p, e) in &errors {
                        println!("FAIL {}: {e}", p.display());
                    }
                    if errors.is_empty() {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => fail(e),
            }
        }
        "install" => {
            let Some(f) = positional.first() else { usage() };
            let dir = dest_dir(&args);
            match install(Path::new(f), &dir) {
                Ok(p) => {
                    println!("installed {}", p.display());
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "uninstall" => {
            let Some(f) = positional.first() else { usage() };
            let fname = Path::new(f)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(f);
            let dir = dest_dir(&args);
            match uninstall(&dir, fname) {
                Ok(()) => {
                    println!("removed {fname}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "list" => {
            let dir = dest_dir(&args);
            match installed(&dir) {
                Ok(names) => {
                    for n in names {
                        println!("{n}");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        _ => usage(),
    }
}
