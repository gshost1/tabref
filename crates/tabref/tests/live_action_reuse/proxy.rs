use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

pub struct Proxy {
    pub endpoint: String,
    methods: Arc<Mutex<Vec<String>>>,
    sessions: Arc<Mutex<HashSet<String>>>,
}

impl Proxy {
    pub fn new(browser: &tabref_cdp::LaunchedBrowser) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let upstream = browser.port;
        let endpoint = browser
            .endpoint()
            .unwrap()
            .websocket_url
            .as_url()
            .replace(&format!(":{upstream}/"), &format!(":{port}/"));
        let methods = Arc::new(Mutex::new(Vec::new()));
        let sessions = Arc::new(Mutex::new(HashSet::new()));
        let observed_methods = Arc::clone(&methods);
        let observed_sessions = Arc::clone(&sessions);
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let client = client.unwrap();
                let server = TcpStream::connect(("127.0.0.1", upstream)).unwrap();
                let _ = client.set_nodelay(true);
                let _ = server.set_nodelay(true);
                let mut incoming = client.try_clone().unwrap();
                let mut outgoing = server.try_clone().unwrap();
                let methods = Arc::clone(&observed_methods);
                let sessions = Arc::clone(&observed_sessions);
                std::thread::spawn(move || {
                    let mut parser = Requests::default();
                    let mut bytes = [0; 65536];
                    while let Ok(n) = incoming.read(&mut bytes) {
                        if n == 0 {
                            break;
                        }
                        parser.feed(&bytes[..n], |value| {
                            if let Some(method) = value["method"].as_str() {
                                methods.lock().unwrap().push(method.to_owned());
                            }
                        });
                        if outgoing.write_all(&bytes[..n]).is_err() {
                            break;
                        }
                    }
                    let _ = outgoing.shutdown(Shutdown::Both);
                });
                std::thread::spawn(move || {
                    let mut parser = Requests::default();
                    let mut bytes = [0; 65536];
                    let mut attached = HashSet::new();
                    while let Ok(n) = (&server).read(&mut bytes) {
                        if n == 0 {
                            break;
                        }
                        parser.feed(&bytes[..n], |value| {
                            let Some(id) = value["params"]["sessionId"].as_str() else {
                                return;
                            };
                            match value["method"].as_str() {
                                Some("Target.attachedToTarget")
                                    if value["params"]["targetInfo"]["type"] == "page" =>
                                {
                                    attached.insert(id.to_owned());
                                    sessions.lock().unwrap().insert(id.to_owned());
                                }
                                Some("Target.detachedFromTarget") => {
                                    attached.remove(id);
                                    sessions.lock().unwrap().remove(id);
                                }
                                _ => {}
                            }
                        });
                        if (&client).write_all(&bytes[..n]).is_err() {
                            break;
                        }
                    }
                    sessions.lock().unwrap().retain(|id| !attached.contains(id));
                    let _ = client.shutdown(Shutdown::Both);
                });
            }
        });
        Self {
            endpoint,
            methods,
            sessions,
        }
    }

    pub fn captures(&self) -> usize {
        self.methods
            .lock()
            .unwrap()
            .iter()
            .filter(|method| *method == "Accessibility.getFullAXTree")
            .count()
    }

    pub fn mark(&self) -> usize {
        self.methods.lock().unwrap().len()
    }

    pub fn since(&self, mark: usize) -> Vec<String> {
        self.methods.lock().unwrap()[mark..].to_vec()
    }

    pub fn attached(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }
}

#[derive(Default)]
struct Requests {
    bytes: Vec<u8>,
    upgraded: bool,
    message: Vec<u8>,
}

impl Requests {
    fn feed(&mut self, bytes: &[u8], mut observe: impl FnMut(serde_json::Value)) {
        self.bytes.extend_from_slice(bytes);
        if !self.upgraded {
            let Some(end) = self.bytes.windows(4).position(|p| p == b"\r\n\r\n") else {
                return;
            };
            self.bytes.drain(..end + 4);
            self.upgraded = true;
        }
        loop {
            if self.bytes.len() < 2 {
                return;
            }
            let tag = self.bytes[1] & 127;
            let extra = match tag {
                126 => 2,
                127 => 8,
                _ => 0,
            };
            let masked = self.bytes[1] & 128 != 0;
            let offset = 2 + extra + if masked { 4 } else { 0 };
            if self.bytes.len() < offset {
                return;
            }
            let length = match extra {
                2 => u16::from_be_bytes(self.bytes[2..4].try_into().unwrap()) as usize,
                8 => u64::from_be_bytes(self.bytes[2..10].try_into().unwrap()) as usize,
                _ => tag as usize,
            };
            if self.bytes.len() < offset + length {
                return;
            }
            let opcode = self.bytes[0] & 15;
            if opcode == 1 || opcode == 0 {
                for i in 0..length {
                    let mask = if masked {
                        self.bytes[2 + extra + i % 4]
                    } else {
                        0
                    };
                    self.message.push(self.bytes[offset + i] ^ mask);
                }
                if self.bytes[0] & 128 != 0 {
                    if let Ok(value) = serde_json::from_slice(&self.message) {
                        observe(value);
                    }
                    self.message.clear();
                }
            }
            self.bytes.drain(..offset + length);
        }
    }
}
