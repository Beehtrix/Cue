//! The models installed in a local Ollama, and which ones suit this computer.
//! Talks only to the address the user configured when it is on this machine (plain HTTP/1.0 over a local socket: no new
//! dependency, nothing leaves the computer). The pure parts (parsing, fit, suggestions) are unit-tested.
use crate::win32::job::Job;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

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

/// Connect to `host_port`, IPv4 first. `localhost` resolves to `::1` first on Windows, and Ollama listens only on
/// `127.0.0.1`, so a plain connect stalls ~2 s on the dead `::1` before falling back (longer than our probe timeout,
/// which made a running Ollama look stopped).
async fn connect(host_port: &str) -> Option<TcpStream> {
    let mut addrs: Vec<_> = tokio::net::lookup_host(host_port).await.ok()?.collect();
    addrs.sort_by_key(|a| !a.is_ipv4());
    for a in addrs {
        if let Ok(s) = TcpStream::connect(a).await {
            return Some(s);
        }
    }
    None
}

/// `GET /api/tags` from `host_port`. None if Ollama is not reachable or answers something unexpected.
pub async fn list_json(host_port: &str) -> Option<String> {
    let work = async {
        let mut s = connect(host_port).await?;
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

/// What `Host::ensure_running` found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Start {
    /// Already answering (started by the user or by an earlier call); Cue leaves it alone.
    Up,
    /// Cue started it just now.
    Started,
    NotInstalled,
    Failed,
}

/// `ollama.exe` in the per-user install folder, else the first one on PATH.
pub fn find_exe(local_app_data: Option<&Path>, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let installed = local_app_data.map(|d| d.join("Programs").join("Ollama").join("ollama.exe"));
    let on_path = path_var.into_iter().flat_map(std::env::split_paths).map(|d| d.join("ollama.exe"));
    installed.into_iter().chain(on_path).find(|p| p.is_file())
}

fn exe() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("CUE_OLLAMA_EXE") {
        return Some(p.into()); // live checks start a fake server here, never the real Ollama
    }
    find_exe(std::env::var_os("LOCALAPPDATA").map(PathBuf::from).as_deref(), std::env::var_os("PATH").as_deref())
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const START_WAIT: Duration = Duration::from_secs(12);

/// Poll until something answers at `host_port`, at most `START_WAIT`.
async fn wait_up(host_port: &str) -> bool {
    tokio::time::timeout(START_WAIT, async {
        while list_json(host_port).await.is_none() {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    })
    .await
    .is_ok()
}

/// The `ollama serve` that Cue started, if any. Its Job Object ends it when Cue exits or crashes; an Ollama that was
/// already running is never put in one, so Cue never stops anything it did not start.
#[derive(Default)]
pub struct Host {
    started: tokio::sync::Mutex<Option<(Job, Child)>>,
}

impl Host {
    /// Make sure something answers at `host_port` (a local address): start `ollama serve` hidden if it is installed
    /// and not running, then wait for it. Calls are serialized, so two triggers never start two copies.
    pub async fn ensure_running(&self, host_port: &str) -> Start {
        let mut slot = self.started.lock().await;
        if list_json(host_port).await.is_some() {
            return Start::Up;
        }
        // Our own copy still running but slow to answer (busy loading or answering): wait for it, never kill it.
        if let Some((_, child)) = slot.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return if wait_up(host_port).await { Start::Up } else { Start::Failed };
            }
        }
        *slot = None; // not answering and gone: forget the dead copy
        let Some(exe) = exe() else { return Start::NotInstalled };
        let mut cmd = Command::new(exe);
        cmd.arg("serve").env("OLLAMA_HOST", host_port);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        cmd.kill_on_drop(true).creation_flags(CREATE_NO_WINDOW);
        let Ok(mut child) = cmd.spawn() else { return Start::Failed };
        let Some(job) = child.raw_handle().and_then(|h| Job::new().ok().filter(|j| j.assign(h).is_ok())) else {
            return Start::Failed; // dropping `child` kills it: better no server than one that outlives Cue
        };
        let up = wait_up(host_port).await;
        if up {
            *slot = Some((job, child));
            Start::Started
        } else {
            Start::Failed
        }
    }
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

    /// Ollama listens on 127.0.0.1 only; the default address says `localhost`, which Windows tries as `::1` first.
    /// That used to stall past the probe timeout and make a running Ollama look stopped.
    #[tokio::test]
    async fn an_ipv4_only_server_is_found_quickly_through_localhost() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let Ok((mut s, _)) = l.accept().await else { return };
            let mut b = [0u8; 512];
            let _ = s.read(&mut b).await;
            let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"models\":[]}").await;
        });
        let t = std::time::Instant::now();
        assert!(list_json(&format!("localhost:{port}")).await.is_some());
        assert!(t.elapsed() < Duration::from_millis(1000), "took {:?}", t.elapsed());
    }

    #[test]
    fn finds_ollama_in_its_install_folder_first_then_on_path() {
        let root = std::env::temp_dir().join(format!("cue-ollama-find-{}", std::process::id()));
        let app = root.join("Programs").join("Ollama");
        let bin = root.join("bin");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let path = std::env::join_paths([&bin]).unwrap();
        assert_eq!(find_exe(Some(&root), Some(&path)), None);
        std::fs::write(bin.join("ollama.exe"), b"").unwrap();
        assert_eq!(find_exe(Some(&root), Some(&path)), Some(bin.join("ollama.exe")));
        std::fs::write(app.join("ollama.exe"), b"").unwrap();
        assert_eq!(find_exe(Some(&root), Some(&path)), Some(app.join("ollama.exe")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_running_ollama_is_not_started_again() {
        use tokio::net::TcpListener;
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let mut b = [0u8; 512];
                let _ = s.read(&mut b).await;
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"models\":[]}").await;
            }
        });
        let host = Host::default();
        assert_eq!(host.ensure_running(&addr).await, Start::Up);
        assert!(host.started.lock().await.is_none(), "must not adopt a server it did not start");
    }

    /// Starts a real child process (a tiny stand-in for `ollama serve`, built with rustc) to check the whole path:
    /// Cue starts it, asking again finds it up, and it ends with Cue's job object (here: when the host is dropped).
    #[tokio::test]
    async fn starts_its_own_server_and_ends_it_with_the_job() {
        let dir = std::env::temp_dir().join(format!("cue-fake-ollama-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("fake.rs");
        std::fs::write(
            &src,
            r#"use std::io::{Read, Write};
fn main() {
    let l = std::net::TcpListener::bind(std::env::var("OLLAMA_HOST").unwrap()).unwrap();
    for s in l.incoming().flatten() {
        let mut s = s;
        let _ = s.read(&mut [0u8; 512]);
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"models\":[]}");
    }
}"#,
        )
        .unwrap();
        let exe_path = dir.join("fake-ollama.exe");
        let built = std::process::Command::new("rustc").arg(&src).arg("-o").arg(&exe_path).status().unwrap();
        assert!(built.success());
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // free now
        let addr = format!("127.0.0.1:{port}");
        std::env::set_var("CUE_OLLAMA_EXE", &exe_path);

        let host = Host::default();
        assert_eq!(host.ensure_running(&addr).await, Start::Started);
        assert!(list_json(&addr).await.is_some());
        assert_eq!(host.ensure_running(&addr).await, Start::Up, "a second call must not start another copy");

        drop(host); // closes the job: the child must die with it
        let mut gone = false;
        for _ in 0..20 {
            if list_json(&addr).await.is_none() {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(gone, "the server it started outlived the host");
    }
}
