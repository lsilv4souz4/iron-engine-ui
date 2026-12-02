//! Minimal WebSocket client (RFC 6455) over plain TCP, enough to talk to a
//! local Chrome DevTools endpoint (`ws://127.0.0.1:port/...`): text frames,
//! client masking, fragmented and control frames. No TLS, no extensions.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub struct WebSocket {
    stream: BufReader<TcpStream>,
    mask_seed: u32,
}

impl WebSocket {
    /// Connects to `ws://host:port/path`.
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, String> {
        let rest = url
            .strip_prefix("ws://")
            .ok_or_else(|| format!("not a ws:// url: {url}"))?;
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let stream =
            TcpStream::connect(authority).map_err(|e| format!("connect {authority}: {e}"))?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        let mut stream = BufReader::new(stream);
        let request = format!(
            "GET /{path} HTTP/1.1\r\nHost: {authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: aXJvbi1lbmdpbmUtdGVzdA==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .get_mut()
            .write_all(request.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut status = String::new();
        stream.read_line(&mut status).map_err(|e| e.to_string())?;
        if !status.contains(" 101 ") {
            return Err(format!("websocket handshake refused: {}", status.trim()));
        }
        loop {
            let mut line = String::new();
            stream.read_line(&mut line).map_err(|e| e.to_string())?;
            if line == "\r\n" || line.is_empty() {
                break;
            }
        }
        Ok(Self {
            stream,
            mask_seed: 0x9e37_79b9,
        })
    }

    /// Sends one text message.
    pub fn send(&mut self, text: &str) -> Result<(), String> {
        let payload = text.as_bytes();
        let mut frame = vec![0x81u8];
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | len as u8);
        } else if len <= 0xFFFF {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        self.mask_seed = self
            .mask_seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let mask = self.mask_seed.to_be_bytes();
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream
            .get_mut()
            .write_all(&frame)
            .map_err(|e| e.to_string())
    }

    /// Receives the next text message (pings are answered, binary skipped).
    pub fn receive(&mut self) -> Result<String, String> {
        let mut message = Vec::new();
        loop {
            let mut head = [0u8; 2];
            self.stream
                .read_exact(&mut head)
                .map_err(|e| format!("websocket read: {e}"))?;
            let fin = head[0] & 0x80 != 0;
            let opcode = head[0] & 0x0F;
            let mut len = u64::from(head[1] & 0x7F);
            if len == 126 {
                let mut b = [0u8; 2];
                self.stream.read_exact(&mut b).map_err(|e| e.to_string())?;
                len = u64::from(u16::from_be_bytes(b));
            } else if len == 127 {
                let mut b = [0u8; 8];
                self.stream.read_exact(&mut b).map_err(|e| e.to_string())?;
                len = u64::from_be_bytes(b);
            }
            let mut payload = vec![0u8; usize::try_from(len).map_err(|e| e.to_string())?];
            self.stream
                .read_exact(&mut payload)
                .map_err(|e| e.to_string())?;
            match opcode {
                0x8 => return Err("websocket closed".to_owned()),
                0x9 => {
                    // Ping: answer with the same payload (masked, as a client).
                    let mut pong = vec![0x8A, 0x80 | payload.len().min(125) as u8, 0, 0, 0, 0];
                    pong.extend(payload.iter().take(125));
                    let _ = self.stream.get_mut().write_all(&pong);
                }
                0xA => {}
                _ => {
                    message.extend_from_slice(&payload);
                    if fin {
                        if opcode == 0x2 {
                            message.clear();
                            continue;
                        }
                        return String::from_utf8(message).map_err(|e| e.to_string());
                    }
                }
            }
        }
    }
}
