//! Minimal WebSocket server framing (RFC 6455). tungstenite does the HTTP upgrade; reading and
//! writing frames is done here so one thread can block on reads while others write.

use std::io::{self, Read, Write};

/// Largest accepted message (large evaluate payloads are allowed).
pub const MAX_MESSAGE: usize = 256 * 1024 * 1024;

/// A decoded client message.
#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Text(Vec<u8>),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Close,
}

/// Reassembles fragmented messages. Control frames are returned as they arrive, including
/// between the fragments of a data message, so the partial message is kept across calls.
#[derive(Default)]
pub struct Reader {
    acc: Option<(u8, Vec<u8>)>,
}

impl Reader {
    /// Reads the next complete message or control frame.
    pub fn read<R: Read>(&mut self, r: &mut R) -> io::Result<Message> {
        read_message_with(r, &mut self.acc)
    }
}

#[cfg(test)]
fn read_message<R: Read>(r: &mut R, reader: &mut Reader) -> io::Result<Message> {
    reader.read(r)
}

fn read_message_with<R: Read>(r: &mut R, acc: &mut Option<(u8, Vec<u8>)>) -> io::Result<Message> {
    loop {
        let (fin, opcode, payload) = read_frame(r)?;
        match opcode {
            0x8 => return Ok(Message::Close),
            0x9 => return Ok(Message::Ping(payload)),
            0xA => continue,
            0x0 => {
                let Some((_, buf)) = acc.as_mut() else { return Err(bad("continuation without start")) };
                if buf.len() + payload.len() > MAX_MESSAGE {
                    return Err(bad("message too large"));
                }
                buf.extend_from_slice(&payload);
            }
            0x1 | 0x2 => {
                if acc.is_some() {
                    return Err(bad("new message inside fragmented message"));
                }
                *acc = Some((opcode, payload));
            }
            _ => return Err(bad("unknown opcode")),
        }
        if fin && let Some((op, buf)) = acc.take() {
            return Ok(if op == 0x1 { Message::Text(buf) } else { Message::Binary(buf) });
        }
    }
}

fn read_frame<R: Read>(r: &mut R) -> io::Result<(bool, u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    let fin = h[0] & 0x80 != 0;
    let opcode = h[0] & 0x0f;
    if h[0] & 0x70 != 0 {
        return Err(bad("reserved bits set"));
    }
    let masked = h[1] & 0x80 != 0;
    let len = match h[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            r.read_exact(&mut b)?;
            u16::from_be_bytes(b) as u64
        }
        127 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            u64::from_be_bytes(b)
        }
        n => n as u64,
    };
    if len > MAX_MESSAGE as u64 {
        return Err(bad("frame too large"));
    }
    if opcode >= 0x8 && (len > 125 || !fin) {
        return Err(bad("invalid control frame"));
    }
    if !masked {
        return Err(bad("client frames must be masked"));
    }
    let mut mask = [0u8; 4];
    r.read_exact(&mut mask)?;
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload)?;
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i & 3];
    }
    Ok((fin, opcode, payload))
}

/// Writes one unmasked server frame.
pub fn write_frame<W: Write>(w: &mut W, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut h = [0u8; 10];
    h[0] = 0x80 | opcode;
    let n = payload.len();
    let hl = if n < 126 {
        h[1] = n as u8;
        2
    } else if n <= u16::MAX as usize {
        h[1] = 126;
        h[2..4].copy_from_slice(&(n as u16).to_be_bytes());
        4
    } else {
        h[1] = 127;
        h[2..10].copy_from_slice(&(n as u64).to_be_bytes());
        10
    };
    w.write_all(&h[..hl])?;
    w.write_all(payload)?;
    w.flush()
}

fn bad(m: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m)
}

/// Constant-time byte comparison for the token.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    d == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_frame(fin: bool, op: u8, payload: &[u8]) -> Vec<u8> {
        let mask = [1u8, 2, 3, 4];
        let mut v = vec![(if fin { 0x80 } else { 0 }) | op];
        let n = payload.len();
        if n < 126 {
            v.push(0x80 | n as u8);
        } else if n <= 65535 {
            v.push(0x80 | 126);
            v.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            v.push(0x80 | 127);
            v.extend_from_slice(&(n as u64).to_be_bytes());
        }
        v.extend_from_slice(&mask);
        v.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
        v
    }

    #[test]
    fn reads_text_and_fragments() {
        let mut data = client_frame(true, 1, b"hello");
        data.extend(client_frame(false, 1, b"ab"));
        data.extend(client_frame(true, 9, b"p"));
        data.extend(client_frame(true, 0, b"cd"));
        let big = vec![b'x'; 70000];
        data.extend(client_frame(true, 2, &big));
        let mut r = &data[..];
        let mut rd = Reader::default();
        assert_eq!(read_message(&mut r, &mut rd).unwrap(), Message::Text(b"hello".to_vec()));
        assert_eq!(read_message(&mut r, &mut rd).unwrap(), Message::Ping(b"p".to_vec()));
        assert_eq!(read_message(&mut r, &mut rd).unwrap(), Message::Text(b"abcd".to_vec()));
        assert_eq!(read_message(&mut r, &mut rd).unwrap(), Message::Binary(big));
        assert!(read_message(&mut r, &mut rd).is_err());
    }

    #[test]
    fn rejects_unmasked_and_bad_frames() {
        let mut r: &[u8] = &[0x81, 0x01, b'a'];
        assert!(read_message(&mut r, &mut Reader::default()).is_err());
        let mut r: &[u8] = &[0xF1, 0x80, 0, 0, 0, 0];
        assert!(read_message(&mut r, &mut Reader::default()).is_err());
        let mut r: &[u8] = &[0x00, 0x80, 0, 0, 0, 0];
        assert!(read_message(&mut r, &mut Reader::default()).is_err());
    }

    #[test]
    fn writes_all_length_forms() {
        for n in [0usize, 125, 126, 65535, 65536] {
            let mut out = Vec::new();
            write_frame(&mut out, 1, &vec![b'a'; n]).unwrap();
            let hl = if n < 126 {
                2
            } else if n <= 65535 {
                4
            } else {
                10
            };
            assert_eq!(out.len(), n + hl);
            assert_eq!(out[0], 0x81);
        }
    }

    #[test]
    fn constant_time_compare() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
