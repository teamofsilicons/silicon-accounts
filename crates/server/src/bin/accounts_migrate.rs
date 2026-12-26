//! `accounts-migrate`: prepares the database for this version on a server without containers. The
//! same as `server migrate` in the container image; see `accounts_server::migrate`.

fn main() -> std::process::ExitCode {
    accounts_server::migrate::main(std::env::args().skip(1))
}
