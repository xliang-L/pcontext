//! HTTP transport fixture only. Production code never generates candidates locally.
use super::LlmDistillConfig;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
};

pub fn provider(
    n: usize,
    reply: impl Fn(usize, Vec<String>) -> (u16, Value) + Send + 'static,
) -> (LlmDistillConfig, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = LlmDistillConfig {
        provider: pcontext_core::ModelSource::Api,
        binding: None,
        progress: None,
        semantic_review: false,
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        api_key: String::new(),
        model: "test-model".into(),
    };
    let worker = thread::spawn(move || {
        for i in 0..n {
            let (mut conn, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&conn);
            let mut len = None;
            for line in reader.by_ref().lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                    len = Some(value.parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; len.unwrap()];
            reader.read_exact(&mut body).unwrap();
            let messages: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(messages["messages"][0]["role"], "system");
            let text = messages["messages"][1]["content"].as_str().unwrap();
            let mut payload: Value = serde_json::from_str(text).unwrap();
            let turns = serde_json::from_value(payload["user_messages"].take()).unwrap();
            let (code, answer) = reply(i, turns);
            let raw = json!({"choices":[{"message":{"content":answer.to_string()}}]}).to_string();
            write!(conn,"HTTP/1.1 {code} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",raw.len()).unwrap();
        }
    });
    (cfg, worker)
}

pub fn echo(_: usize, turns: Vec<String>) -> (u16, Value) {
    let suggestions=turns.into_iter().map(|s|{
        assert!(!s.contains("ghp_")&&!s.contains("<REDACTED:")&&!s.contains("Understood!"));
        json!({"title":"Test collector","kind":"methodology","body":s,"evidence":s,"scenes":["coding"],"useful":true})
    }).collect::<Vec<_>>();
    (200, json!({"candidates":suggestions}))
}
