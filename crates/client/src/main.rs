mod game;
mod network;
mod render;

use macroquad::prelude::*;
use maze_shared::{level_spec, Maze};
use std::io::{self, Write};
use std::net::SocketAddr;

fn prompt(label: &str) -> io::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut value = String::new();
    io::stdin().read_line(&mut value)?;
    Ok(value.trim().to_owned())
}

fn read_server_address() -> SocketAddr {
    loop {
        let input =
            prompt("Server address (IP:port, local: 127.0.0.1:34254): ").unwrap_or_else(|error| {
                eprintln!("Could not read server address: {error}");
                std::process::exit(1);
            });
        match input.parse::<SocketAddr>() {
            Ok(address) if address.ip().is_unspecified() => eprintln!(
                "{} is a server bind address. Connect to 127.0.0.1:34254 on this machine, or use the server machine's LAN IP.",
                address.ip()
            ),
            Ok(address) => return address,
            Err(error) => eprintln!("Invalid socket address: {error}"),
        }
    }
}

fn read_username() -> String {
    loop {
        let username = prompt("Username: ").unwrap_or_else(|error| {
            eprintln!("Could not read username: {error}");
            std::process::exit(1);
        });
        if maze_shared::protocol::valid_username(&username) {
            return username;
        }
        eprintln!("Username must be 1-16 ASCII letters, digits, '-' or '_'.");
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Maze Wars".to_owned(),
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        ..Default::default()
    }
}

fn main() {
    let server = read_server_address();
    let username = read_username();
    println!("Joining {server}...");

    let connection = network::join(server, &username).unwrap_or_else(|error| {
        eprintln!("Unable to join: {error}");
        std::process::exit(1);
    });
    let maze = Maze::for_level(connection.level).unwrap_or_else(|| {
        eprintln!("Server selected unsupported level {}", connection.level);
        std::process::exit(1);
    });
    let level_name = level_spec(connection.level)
        .map_or("Unknown", |spec| spec.name)
        .to_owned();

    macroquad::Window::from_config(window_conf(), async move {
        game::run(connection, maze, level_name).await;
    });
}
