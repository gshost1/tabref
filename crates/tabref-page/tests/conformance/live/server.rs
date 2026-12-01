use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const HTML: &str = include_str!("network.html");

pub(super) fn url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            thread::spawn(move || handle(connection));
        }
    });
    url
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(&mut stream);
    let mut headers = String::new();
    loop {
        let offset = headers.len();
        if !reader.read_line(&mut headers).is_ok_and(|bytes| bytes > 2) {
            break;
        }
        if offset > 8_192 {
            return;
        }
    }
    let path = headers.split_whitespace().nth(1).unwrap_or("/");
    let route = path.split('?').next().unwrap_or(path);
    match route {
        "/" | "/pushed" => reply(&mut stream, "text/html; charset=utf-8", HTML),
        "/next" => reply(
            &mut stream,
            "text/html; charset=utf-8",
            "<!doctype html><title>Next</title><p>Next document</p>",
        ),
        "/delay/400" | "/delay/1200" | "/delay/4000" => {
            let ms = route.rsplit('/').next().unwrap().parse().unwrap();
            thread::sleep(Duration::from_millis(ms));
            reply(&mut stream, "text/plain", "Finished");
        }
        "/event-source" => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\ndata: ready\n\n");
            thread::sleep(Duration::from_secs(4));
        }
        "/ws" => {
            if let Some(key) = headers.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("Sec-WebSocket-Key")
                    .then(|| value.trim())
            }) {
                let _ = write!(
                    stream,
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                    websocket_accept(key)
                );
                thread::sleep(Duration::from_secs(4));
            }
        }
        "/download" => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=conformance.txt\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntest");
        }
        _ => reply(&mut stream, "text/plain", "OK"),
    }
}

fn reply(stream: &mut TcpStream, mime: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn websocket_accept(key: &str) -> String {
    const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut message = [key.as_bytes(), GUID.as_bytes()].concat();
    let bits = (message.len() as u64) * 8;
    message.push(0x80);
    message.resize((message.len() + 8).div_ceil(64) * 64 - 8, 0);
    message.extend_from_slice(&bits.to_be_bytes());
    let mut state = [
        0x67452301_u32,
        0xefcdab89,
        0x98badcfe,
        0x10325476,
        0xc3d2e1f0,
    ];
    for block in message.chunks_exact(64) {
        let mut words = [0_u32; 80];
        for (dst, src) in words.iter_mut().zip(block.chunks_exact(4)) {
            *dst = u32::from_be_bytes(src.try_into().unwrap());
        }
        for i in 16..80 {
            words[i] = (words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (i, word) in words.into_iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            [a, b, c, d, e] = [next, a, b.rotate_left(30), c, d];
        }
        for (slot, delta) in state.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let digest: Vec<_> = state.into_iter().flat_map(u32::to_be_bytes).collect();
    let mut encoded = String::new();
    for chunk in digest.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        encoded.push(char::from(ALPHABET[(a >> 2) as usize]));
        encoded.push(char::from(ALPHABET[((a & 3) << 4 | b >> 4) as usize]));
        encoded.push(if chunk.len() >= 2 {
            char::from(ALPHABET[((b & 15) << 2 | c >> 6) as usize])
        } else {
            '='
        });
        encoded.push(if chunk.len() == 3 {
            char::from(ALPHABET[(c & 63) as usize])
        } else {
            '='
        });
    }
    encoded
}

#[test]
fn websocket_fixture_uses_rfc_example_accept_key() {
    if !crate::common::live() {
        return;
    }
    assert_eq!(
        websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}
