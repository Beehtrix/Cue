//! The models installed in a local Ollama, and which ones suit this computer.
//! Talks only to the address the user configured when it is on this machine (plain HTTP/1.0 over a local socket: no new
//! dependency, nothing leaves the computer). The pure parts (parsing, fit, suggestions) are unit-tested.
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const GB: f64 = 1_073_741_824.0;

/// How well a model fits this computer's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    Ok,
    /// Will run, but expect it to be slow and to crowd out other programs.
    Tight,
    /// Likely to fail or to swap so much that it is unusable.
    TooBig,
}

pub fn fit(model_bytes: u64, ram_bytes: u64) -> Fit {
    if ram_bytes == 0 {
        return Fit::Ok; // unknown: do not warn
    }
    let share = model_bytes as f64 / ram_bytes as f64;
    if share > 0.6 {
        Fit::TooBig
    } else if share > 0.4 {
        Fit::Tight
    } else {
        Fit::Ok
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub name: String,
    pub size_bytes: u64,
    pub fit: Fit,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub name: &'static str,
    pub size_gb: f64,
}

/// A few small models that fit, by memory (and fewer cores step one tier down). Download sizes are approximate.
pub fn suggest(ram_bytes: u64, cores: usize) -> Vec<Suggestion> {
    const SMALL: [Suggestion; 2] = [Suggestion { name: "llama3.2:1b", size_gb: 1.3 }, Suggestion { name: "llama3.2:3b", size_gb: 2.0 }];
    const MID: [Suggestion; 2] = [Suggestion { name: "llama3.2:3b", size_gb: 2.0 }, Suggestion { name: "gemma3:4b", size_gb: 3.3 }];
    const BIG: [Suggestion; 2] = [Suggestion { name: "gemma3:4b", size_gb: 3.3 }, Suggestion { name: "gemma3:12b", size_gb: 8.1 }];
    let ram_gb = ram_bytes as f64 / GB;
    let mut tier = if ram_gb < 7.5 { 0 } else if ram_gb < 15.5 { 1 } else { 2 };
    if cores < 4 && tier > 0 {
        tier -= 1;
    }
    [SMALL, MID, BIG][tier].to_vec()
}

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<Tag>,
}
#[derive(Deserialize)]
struct Tag {
    name: String,
    #[serde(default)]
    size: u64,
}

/// `{"models":[{"name","size"}]}` -> installed models, with their fit for `ram_bytes`. Bad JSON gives none.
pub fn parse_tags(json: &str, ram_bytes: u64) -> Vec<Installed> {
    let Ok(t) = serde_json::from_str::<Tags>(json) else { return Vec::new() };
    t.models.into_iter().map(|m| Installed { fit: fit(m.size, ram_bytes), name: m.name, size_bytes: m.size }).collect()
}

/// `host:port` of a plain-http service address such as `http://localhost:11434/v1`. https and anything else give None.
pub fn host_port(base_url: &str) -> Option<String> {
    let rest = base_url.strip_prefix("http://")?;
    let host = rest.split('/').next()?;
    if host.is_empty() {
        return None;
    }
    Some(if host.contains(':') || host.starts_with('[') { host.to_string() } else { format!("{host}:80") })
}

/// A pull command may only name a model, never anything a shell could act on.
pub fn is_model_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '-'))
}

/// `GET /api/tags` from `host_port`. None if Ollama is not reachable or answers something unexpected.
pub async fn list_json(host_port: &str) -> Option<String> {
    let work = async {
        let mut s = TcpStream::connect(host_port).await.ok()?;
        s.write_all(format!("GET /api/tags HTTP/1.0\r\nHost: {host_port}\r\nConnection: close\r\n\r\n").as_bytes()).await.ok()?;
        let mut buf = Vec::new();
        s.take(2_000_000).read_to_end(&mut buf).await.ok()?;
        let text = String::from_utf8(buf).ok()?;
        let (head, body) = text.split_once("\r\n\r\n")?;
        if !(head.starts_with("HTTP/1.") && head.lines().next()?.contains(" 200")) {
            return None;
        }
        Some(body.to_string())
    };
    tokio::time::timeout(Duration::from_secs(2), work).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    const RAM_16: u64 = 16 * 1_073_741_824;
    const RAM_8: u64 = 8 * 1_073_741_824;

    #[test]
    fn parses_the_tags_reply_and_ignores_junk() {
        let j = r#"{"models":[{"name":"llama3.2:latest","size":2019393189,"digest":"x"},{"name":"big:70b","size":40000000000}]}"#;
        let m = parse_tags(j, RAM_16);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].name.as_str(), m[0].fit), ("llama3.2:latest", Fit::Ok));
        assert_eq!(m[1].fit, Fit::TooBig);
        assert!(parse_tags("not json", RAM_16).is_empty());

        assert!(parse_tags("{}", RAM_16).is_empty());
    }

    #[test]
    fn fit_thresholds() {
        assert_eq!(fit(2_000_000_000, RAM_8), Fit::Ok);
        assert_eq!(fit(4_000_000_000, RAM_8), Fit::Tight);
        assert_eq!(fit(6_000_000_000, RAM_8), Fit::TooBig);
        assert_eq!(fit(6_000_000_000, 0), Fit::Ok, "unknown memory: no warning");
    }

    #[test]
    fn suggestions_grow_with_memory_and_shrink_with_few_cores() {
        let names = |r, c| suggest(r, c).iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(4 * 1_073_741_824, 8), ["llama3.2:1b", "llama3.2:3b"]);
        assert_eq!(names(RAM_8, 8), ["llama3.2:3b", "gemma3:4b"]);
        assert_eq!(names(32 * 1_073_741_824, 8), ["gemma3:4b", "gemma3:12b"]);
        assert_eq!(names(32 * 1_073_741_824, 2), ["llama3.2:3b", "gemma3:4b"], "two cores: one tier down");
        assert_eq!(names(0, 8), ["llama3.2:1b", "llama3.2:3b"], "unknown memory: the smallest tier");
    }

    #[test]
    fn host_port_only_for_plain_http() {
        assert_eq!(host_port("http://localhost:11434/v1").as_deref(), Some("localhost:11434"));
        assert_eq!(host_port("http://127.0.0.1/v1").as_deref(), Some("127.0.0.1:80"));
        assert_eq!(host_port("https://api.openai.com/v1"), None);
        assert_eq!(host_port("http:///v1"), None);
    }

    #[test]
    fn only_model_names_can_be_copied() {
        assert!(is_model_name("llama3.2:3b") && is_model_name("hf.co/user/model:Q4_K_M"));
        assert!(!is_model_name("") && !is_model_name("a b") && !is_model_name("x; rm -rf /") && !is_model_name("a&b"));
    }

    #[tokio::test]
    async fn reads_models_from_a_local_server_and_reports_a_closed_port() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (mut c, _) = l.accept().await.unwrap();
            let mut req = [0u8; 512];
            let _ = c.read(&mut req).await;
            let body = r#"{"models":[{"name":"m:1b","size":1000}]}"#;
            let _ = c.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}").as_bytes()).await;
        });
        let got = list_json(&addr).await.expect("reply");
        assert_eq!(parse_tags(&got, RAM_8)[0].name, "m:1b");
        let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string(); // closed again
        assert!(list_json(&free).await.is_none());
    }
}
