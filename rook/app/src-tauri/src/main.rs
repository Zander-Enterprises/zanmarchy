use std::process::ExitCode;

fn main() -> ExitCode {
    rook_lib::run(std::env::args_os().skip(1))
}
