use clap::Parser;
use std::net::SocketAddr;

#[derive(Debug, Parser)]
#[command(name = "maze-server", about = "Authoritative multiplayer maze server")]
struct Args {
    #[arg(long, default_value = "0.0.0.0:34254")]
    bind: SocketAddr,
    #[arg(long, default_value_t = 1)]
    level: u8,
}

fn main() -> std::io::Result<()> {
    let args = Args::parse();
    maze_server::run(args.bind, args.level)
}
