use super::*;
use futures::StreamExt;
use pretty_assertions::assert_eq;
use std::net::TcpListener;

#[test]
fn the_endpoint() {
    assert_eq!(parse_endpoint(None, true, 1080), Some(Endpoint::Vsock(1080)));
    assert_eq!(parse_endpoint(None, false, 1080), None);
    assert_eq!(parse_endpoint(Some("off"), true, 1080), None);
    assert_eq!(
        parse_endpoint(Some("tcp:127.0.0.1:9"), false, 1080),
        Some(Endpoint::Tcp("127.0.0.1:9".into()))
    );
    assert_eq!(parse_endpoint(Some("vsock:2000"), false, 1080), Some(Endpoint::Vsock(2000)));
}

#[test]
fn the_head_leaves_out_what_may_not_go() {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers.insert("accept-encoding", HeaderValue::from_static("gzip"));
    headers.insert("x-refused", HeaderValue::from_static("1"));
    headers.insert("authorization", HeaderValue::from_static("Bearer collabo-host-key"));
    let outgoing = Outgoing {
        method: "POST".into(),
        url: "https://api.openai.com/v1/responses".into(),
        headers,
        body: Bytes::from_static(b"{}"),
    };
    let refused = HashSet::from(["x-refused".to_string()]);
    let head = String::from_utf8(encode(&outgoing, &refused).unwrap()).unwrap();
    assert_eq!(
        head,
        "POST https://api.openai.com/v1/responses\ncontent-type: application/json\n\
         authorization: Bearer collabo-host-key\ncontent-length: 2\n\n"
    );
}

#[test]
fn the_refused_header_is_named_in_the_message() {
    assert_eq!(
        refused_header("request header \"OpenAI-Beta\" is not allowed").as_deref(),
        Some("openai-beta")
    );
    assert_eq!(refused_header("no quotes"), None);
}

#[test]
fn heads_chunks_and_trailers() {
    let mut wire: &[u8] = b"200 OK\ncontent-type: text/event-stream\n\n5\nhello1\n 0\nOK\n";
    let (status, headers) = read_head(&mut wire).unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "text/event-stream");
    assert_eq!(read_chunk(&mut wire).unwrap(), Some(Bytes::from_static(b"hello")));
    assert_eq!(read_chunk(&mut wire).unwrap(), Some(Bytes::from_static(b" ")));
    assert_eq!(read_chunk(&mut wire).unwrap(), None);

    let mut wire: &[u8] = b"ERROR denied: api.example.com is not allowed\n";
    assert_eq!(
        read_head(&mut wire).unwrap_err(),
        Failure::new("denied", "api.example.com is not allowed")
    );

    let mut wire: &[u8] = b"2\nhi0\nERROR network: reset\n";
    read_chunk(&mut wire).unwrap();
    assert_eq!(
        read_chunk(&mut wire).unwrap_err().to_string(),
        "collaboCore host: network: reset"
    );
}

/// A host that refuses `openai-beta` once, then answers with the request it saw, in two chunks.
fn fake_host() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\n" {
                    break;
                }
                if let Some(value) = line.strip_prefix("content-length: ") {
                    length = value.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            if head.contains("openai-beta:") {
                stream.write_all(b"ERROR header-not-allowed: request header \"openai-beta\" is not allowed\n").unwrap();
                continue;
            }
            let echo = format!("{head}{}", String::from_utf8_lossy(&body));
            let (first, second) = echo.split_at(echo.len() / 2);
            let answer = format!(
                "201 Created\nx-request-id: r1\n\n{:x}\n{first}{:x}\n{second}0\nOK\n",
                first.len(),
                second.len()
            );
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    address
}

#[tokio::test]
async fn a_request_through_a_host() {
    let address = fake_host();
    let client = reqwest::Client::new();
    let request = client
        .post("https://api.openai.com/v1/responses")
        .header("openai-beta", "responses=experimental")
        .header("content-type", "application/json")
        .body("{\"model\":\"m\"}")
        .build()
        .unwrap();
    let response = send(Endpoint::Tcp(address), request).await.unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(response.headers()["x-request-id"], "r1");
    assert_eq!(response.url().as_str(), "https://api.openai.com/v1/responses");
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        body.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(
        String::from_utf8(body).unwrap(),
        "POST https://api.openai.com/v1/responses\ncontent-type: application/json\n\
         content-length: 13\n{\"model\":\"m\"}"
    );
    assert!(refused().lock().unwrap().contains("openai-beta"));
}

#[tokio::test]
async fn an_unreachable_host_is_an_error_response() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    drop(listener);
    let request = reqwest::Client::new()
        .get("https://api.openai.com/v1/models")
        .build()
        .unwrap();
    let response = send(Endpoint::Tcp(address), request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let body: serde_json::Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
    assert!(body["error"]["message"].as_str().unwrap().starts_with("collaboCore host (io): "));
}

#[tokio::test]
async fn a_refused_placeholder_key_says_what_to_do() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 && line != "\n" {
            line.clear();
        }
        let body = "{\"error\":{\"message\":\"Incorrect API key provided\"}}";
        let answer = format!("401 Unauthorized\ncontent-type: application/json\n\n{:x}\n{body}0\nOK\n", body.len());
        stream.write_all(answer.as_bytes()).unwrap();
    });
    let request = reqwest::Client::new()
        .get("https://api.openai.com/v1/models")
        .bearer_auth(crate::settings::HOST_KEY_PLACEHOLDER)
        .build()
        .unwrap();
    let response = send(Endpoint::Tcp(address), request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let body: serde_json::Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("codex login --device-auth"), "{message}");
}
