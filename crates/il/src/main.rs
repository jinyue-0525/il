mod cli;
mod code;
mod daemon;
mod management;
mod messages;
mod render;
mod workspace;

fn main() -> std::process::ExitCode {
    cli::run()
}
