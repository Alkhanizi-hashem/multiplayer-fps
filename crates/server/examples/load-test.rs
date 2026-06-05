use clap::Parser;
use maze_shared::{
    decode_server, encode_client, ClientPacket, ServerPacket, MAX_PACKET_SIZE, PROTOCOL_VERSION,
};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Parser)]
#[command(about = "Connect headless clients to a running Maze Wars server")]
struct Args {
    #[arg(long, default_value = "127.0.0.1:34254")]
    server: SocketAddr,
    #[arg(long, default_value_t = 12)]
    clients: usize,
    #[arg(long, default_value_t = 180)]
    seconds: u64,
}

struct Bot {
    socket: UdpSocket,
    session: u64,
    sequence: u32,
    snapshots: u64,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let mut bots = Vec::with_capacity(args.clients);
    for index in 0..args.clients {
        bots.push(join(args.server, index)?);
    }
    println!("Connected {} clients to {}", bots.len(), args.server);

    let started = Instant::now();
    let mut next_input = started;
    let mut buffer = [0_u8; MAX_PACKET_SIZE];
    while started.elapsed() < Duration::from_secs(args.seconds) {
        let now = Instant::now();
        if now >= next_input {
            for (index, bot) in bots.iter_mut().enumerate() {
                bot.sequence = bot.sequence.wrapping_add(1);
                let phase = (started.elapsed().as_secs() as usize + index) % 8;
                let packet = ClientPacket::Input {
                    session: bot.session,
                    sequence: bot.sequence,
                    forward: i8::from(phase < 5),
                    strafe: i8::from(phase >= 5),
                    angle: 0.0,
                    pitch: 0.0,
                    fire: phase == 0,
                };
                let bytes = encode_client(&packet)?;
                bot.socket.send_to(&bytes, args.server)?;
            }
            next_input += Duration::from_millis(16);
        }

        for bot in &mut bots {
            loop {
                match bot.socket.recv_from(&mut buffer) {
                    Ok((length, source)) if source == args.server => {
                        if matches!(
                            decode_server(&buffer[..length]),
                            Some(ServerPacket::Snapshot(_))
                        ) {
                            bot.snapshots += 1;
                        }
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => return Err(error.into()),
                }
            }
        }
        thread::sleep(Duration::from_millis(1));
    }

    let missing = bots.iter().filter(|bot| bot.snapshots == 0).count();
    let total: u64 = bots.iter().map(|bot| bot.snapshots).sum();
    println!("Received {total} snapshots; clients without snapshots: {missing}");
    if missing != 0 {
        return Err("one or more clients received no snapshots".into());
    }
    Ok(())
}

fn join(server: SocketAddr, index: usize) -> Result<Bot, Box<dyn std::error::Error>> {
    let bind = if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(bind)?;
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    let request = encode_client(&ClientPacket::Join {
        version: PROTOCOL_VERSION,
        username: format!("bot{index:02}"),
    })?;
    let mut buffer = [0_u8; MAX_PACKET_SIZE];

    for _ in 0..5 {
        socket.send_to(&request, server)?;
        match socket.recv_from(&mut buffer) {
            Ok((length, source)) if source == server => match decode_server(&buffer[..length]) {
                Some(ServerPacket::JoinAccepted { session, .. }) => {
                    socket.set_read_timeout(None)?;
                    socket.set_nonblocking(true)?;
                    return Ok(Bot {
                        socket,
                        session,
                        sequence: 0,
                        snapshots: 0,
                    });
                }
                Some(ServerPacket::JoinRejected { reason }) => {
                    return Err(reason.message().into());
                }
                _ => {}
            },
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(format!("bot {index} could not join").into())
}
