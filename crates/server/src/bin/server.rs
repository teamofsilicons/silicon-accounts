//! `server`: the one program of the container image.
//!
//! - `server serve`: the HTTP service ([`accounts_server::serve`])
//! - `server migrate`: prepares the database once before a new version ([`accounts_server::migrate`])

use std::process::ExitCode;

const USAGE: &str = "Silicon Accounts\n\nUsage: server <command>\n\n  serve     run the HTTP service\n  migrate   prepare the database for this version (run it once before new copies start)\n\nEvery setting comes from the environment; .env.example lists them.";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("serve") => match args.next() {
            None => accounts_server::serve::main(),
            Some(extra) => {
                eprintln!("error: serve takes no arguments, but got '{extra}'\n\n{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("migrate") => accounts_server::migrate::main(args),
        Some("-h" | "--help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("error: unknown command '{other}'\n\n{USAGE}");
            ExitCode::from(2)
        }
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
