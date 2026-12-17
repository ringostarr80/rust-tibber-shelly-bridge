use reqwest::StatusCode;
use std::time::Duration;

// reqwest has no timeout by default, so a server that never answers would block the run and its retries
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub fn is_permanent(error: &reqwest::Error) -> bool {
    let rejected = error.status().is_some_and(|status| {
        status.is_client_error()
            && status != StatusCode::REQUEST_TIMEOUT
            && status != StatusCode::TOO_MANY_REQUESTS
    });

    // A builder error means that the request is invalid and was never sent
    rejected || error.is_builder()
}

#[cfg(test)]
pub mod test_server {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    pub fn serve(status: &str, body: &str) -> (String, JoinHandle<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let length = body.len();
        let answer = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{body}");

        let request = thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut request = String::new();
            // Wait for the request, the client rejects an answer that comes before it
            stream.peek(&mut [0]).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            // Closing with unread data would reset the connection before the client has the answer
            stream.read_to_string(&mut request).unwrap();
            request
        });

        (url, request)
    }
}
