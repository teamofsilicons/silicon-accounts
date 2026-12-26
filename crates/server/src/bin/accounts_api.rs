//! `accounts-api`: the Silicon Accounts HTTP service on a server without containers. The same as
//! `server serve` in the container image; see `accounts_server::serve`.

fn main() -> std::process::ExitCode {
    accounts_server::serve::main()
}
