use std::io::Read;
use std::net::{TcpListener, TcpStream};

/// Chrome may open a spare connection before the one carrying the request
/// and close it unused; serve the first connection that sends bytes.
pub fn first_request(listener: &TcpListener) -> TcpStream {
    loop {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 8192];
        if stream.read(&mut request).unwrap_or(0) > 0 {
            return stream;
        }
    }
}
