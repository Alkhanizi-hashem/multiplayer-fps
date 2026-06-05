use crate::Position;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 4;
pub const MAX_PACKET_SIZE: usize = 1200;
pub const MAX_PLAYERS: usize = 24;
const MAGIC: [u8; 2] = *b"MW";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ClientPacket {
    Join {
        version: u16,
        username: String,
    },
    Input {
        session: u64,
        sequence: u32,
        forward: i8,
        strafe: i8,
        angle: f32,
        pitch: f32,
        fire: bool,
    },
    Ping {
        session: u64,
        client_time: u32,
    },
    Leave {
        session: u64,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ServerPacket {
    JoinAccepted {
        session: u64,
        player_id: u32,
        level: u8,
        server_tick: u32,
    },
    JoinRejected {
        reason: RejectReason,
    },
    Snapshot(Snapshot),
    Pong {
        client_time: u32,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum RejectReason {
    VersionMismatch,
    InvalidUsername,
    NameInUse,
    ServerFull,
}

impl RejectReason {
    pub const fn message(self) -> &'static str {
        match self {
            Self::VersionMismatch => "client and server versions do not match",
            Self::InvalidUsername => "username must be 1-16 ASCII letters, digits, '-' or '_'",
            Self::NameInUse => "that username is already in use",
            Self::ServerFull => "the server is full",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Snapshot {
    pub server_tick: u32,
    pub acknowledged_input: u32,
    pub players: Vec<PlayerState>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PlayerState {
    pub id: u32,
    pub username: String,
    pub position: Position,
    pub angle: f32,
    pub pitch: f32,
    pub score: u16,
    pub deaths: u16,
    pub alive: bool,
}

pub fn valid_username(username: &str) -> bool {
    !username.is_empty()
        && username.len() <= 16
        && username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

pub fn encode_client(packet: &ClientPacket) -> Result<Vec<u8>, postcard::Error> {
    encode(packet)
}

pub fn decode_client(bytes: &[u8]) -> Option<ClientPacket> {
    decode(bytes)
}

pub fn encode_server(packet: &ServerPacket) -> Result<Vec<u8>, postcard::Error> {
    encode(packet)
}

pub fn decode_server(bytes: &[u8]) -> Option<ServerPacket> {
    decode(bytes)
}

fn encode<T: Serialize>(packet: &T) -> Result<Vec<u8>, postcard::Error> {
    let payload = postcard::to_stdvec(packet)?;
    let mut bytes = Vec::with_capacity(payload.len() + MAGIC.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    if bytes.len() <= MAGIC.len() || bytes.len() > MAX_PACKET_SIZE || bytes[..2] != MAGIC {
        return None;
    }
    postcard::from_bytes(&bytes[MAGIC.len()..]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_round_trip_and_bad_packets_fail() {
        let packet = ClientPacket::Input {
            session: 42,
            sequence: u32::MAX,
            forward: 1,
            strafe: -1,
            angle: 0.25,
            pitch: -0.1,
            fire: true,
        };
        let encoded = encode_client(&packet).unwrap();
        assert_eq!(decode_client(&encoded), Some(packet));
        assert_eq!(decode_client(b"bad packet"), None);
        assert_eq!(decode_client(&vec![0; MAX_PACKET_SIZE + 1]), None);
    }

    #[test]
    fn usernames_are_strict_and_bounded() {
        assert!(valid_username("player-01"));
        assert!(!valid_username(""));
        assert!(!valid_username("name with spaces"));
        assert!(!valid_username("this-name-is-far-too-long"));
    }
}
