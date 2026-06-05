use maze_shared::{
    decode_server, encode_client, ClientPacket, ServerPacket, MAX_PACKET_SIZE, PROTOCOL_VERSION,
};
use std::fmt;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

const JOIN_ATTEMPTS: usize = 5;
const JOIN_WAIT: Duration = Duration::from_secs(1);

pub struct Connection {
    pub socket: UdpSocket,
    pub server: SocketAddr,
    pub session: u64,
    pub player_id: u32,
    pub level: u8,
}

#[derive(Debug)]
pub enum JoinError {
    Io(io::Error),
    Encode,
    Rejected(&'static str),
    Timeout,
}

impl fmt::Display for JoinError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "network error: {error}"),
            Self::Encode => formatter.write_str("could not encode join request"),
            Self::Rejected(reason) => write!(formatter, "server rejected the join: {reason}"),
            Self::Timeout => write!(
                formatter,
                "server did not respond after {JOIN_ATTEMPTS} attempts ({JOIN_WAIT:?} each)"
            ),
        }
    }
}

pub fn join(server: SocketAddr, username: &str) -> Result<Connection, JoinError> {
    let bind_address = if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(bind_address).map_err(JoinError::Io)?;
    socket
        .set_read_timeout(Some(JOIN_WAIT))
        .map_err(JoinError::Io)?;
    let request = encode_client(&ClientPacket::Join {
        version: PROTOCOL_VERSION,
        username: username.to_owned(),
    })
    .map_err(|_| JoinError::Encode)?;
    let mut buffer = [0_u8; MAX_PACKET_SIZE];

    for attempt in 1..=JOIN_ATTEMPTS {
        socket.send_to(&request, server).map_err(JoinError::Io)?;
        loop {
            match socket.recv_from(&mut buffer) {
                Ok((length, source)) if source == server => {
                    match decode_server(&buffer[..length]) {
                        Some(ServerPacket::JoinAccepted {
                            session,
                            player_id,
                            level,
                            ..
                        }) => {
                            socket.set_read_timeout(None).map_err(JoinError::Io)?;
                            socket.set_nonblocking(true).map_err(JoinError::Io)?;
                            return Ok(Connection {
                                socket,
                                server,
                                session,
                                player_id,
                                level,
                            });
                        }
                        Some(ServerPacket::JoinRejected { reason }) => {
                            return Err(JoinError::Rejected(reason.message()));
                        }
                        _ => continue,
                    }
                }
                Ok(_) => continue,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if attempt < JOIN_ATTEMPTS {
                        eprintln!("No response, retrying ({}/{JOIN_ATTEMPTS})...", attempt + 1);
                    }
                    break;
                }
                Err(error) => return Err(JoinError::Io(error)),
            }
        }
    }
    Err(JoinError::Timeout)
}

pub fn send(socket: &UdpSocket, server: SocketAddr, packet: &ClientPacket) -> bool {
    let Ok(bytes) = encode_client(packet) else {
        return false;
    };
    socket.send_to(&bytes, server).is_ok()
}
