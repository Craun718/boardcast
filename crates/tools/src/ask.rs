//! Asks a model a file of questions, for a judge that scores the app's work (eval/bench/judge.py) with the
//! model chosen as in every tool, so a saved key is used without ever leaving the process.
//!
//!   ask <requests.jsonl> <replies.jsonl> [<model>] [--workers N]
//!
//! Each request is `{"id", "messages": [...], "max_tokens"?, "json"?}`; each reply `{"id", "model", "reply",
//! "usage", "ms"}` or `{"id", "error"}`. Temperature 0. A request whose id already has a reply is skipped, so
//! a long run can be resumed; replies are appended as they come. `<model>` is `--llm`, `--deepseek`,
//! `--remote … --model …` or `--saved` (model_flags.rs); the key is never written.

use alcyo_agent::Provider;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let requests = args.next().context("requests.jsonl")?;
    let replies = args.next().context("replies.jsonl")?;
    let mut model = crate::model_flags::ModelFlags::default();
    let mut workers = 1_usize;
    while let Some(flag) = args.next() {
        if model.take(&flag, &mut args)? {
            continue;
        }
        match flag.as_str() {
            "--workers" => workers = args.next().context("count")?.parse()?,
            other => bail!("unknown flag {other}"),
        }
    }
    let (provider, label) = model.or_local()?;
    let done: HashSet<String> = std::fs::File::open(&replies)
        .map(|f| std::io::BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok()).filter(|v| v.get("error").is_none()).filter_map(|v| v["id"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let todo: Vec<Value> = std::io::BufReader::new(std::fs::File::open(&requests).with_context(|| requests.clone())?)
        .lines()
        .map_while(Result::ok)
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(&l))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|r| r["id"].as_str().is_some_and(|id| !done.contains(id)))
        .collect();
    eprintln!("ask: {} to ask of {label}, {} answered before", todo.len(), done.len());
    let out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&replies)?);
    let (next, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(request) = todo.get(i) else { break };
                let started = Instant::now();
                let line = match ask(&provider, request) {
                    Ok((reply, usage)) => json!({ "id": request["id"], "model": label, "reply": reply, "usage": usage, "ms": started.elapsed().as_millis() as u64 }),
                    Err(e) => {
                        failed.fetch_add(1, Ordering::Relaxed);
                        json!({ "id": request["id"], "error": format!("{e:#}") })
                    }
                };
                let mut f = out.lock().expect("replies");
                let _ = writeln!(f, "{line}");
                if (i + 1) % 25 == 0 {
                    eprintln!("ask: {} of {}", i + 1, todo.len());
                }
            });
        }
    });
    let failed = failed.into_inner();
    if failed > 0 {
        bail!("{failed} requests failed; run again to retry them");
    }
    Ok(())
}

/// One request at temperature 0: the reply's text and its usage.
fn ask(provider: &Provider, request: &Value) -> Result<(String, Value)> {
    let messages = request["messages"].as_array().context("messages")?;
    let max_tokens = request["max_tokens"].as_u64().unwrap_or(1024);
    let (url, key, model) = match provider {
        Provider::Remote { base_url, key, model, .. } => {
            let base = base_url.trim().trim_end_matches('/');
            (if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") }, Some(key.clone()), model.clone())
        }
        Provider::Local { base } => (format!("{base}/v1/chat/completions"), None, "local".into()),
    };
    let mut body = json!({ "model": model, "messages": messages, "temperature": 0, "max_tokens": max_tokens, "stream": false });
    if request["json"].as_bool() == Some(true) {
        body["response_format"] = json!({ "type": "json_object" });
    }
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(300)).build();
    let mut last = None;
    for attempt in 0..4 {
        let mut req = agent.post(&url);
        if let Some(key) = &key {
            req = req.set("Authorization", &format!("Bearer {key}"));
        }
        match req.send_json(body.clone()) {
            Ok(resp) => {
                let v: Value = resp.into_json()?;
                let text = v["choices"][0]["message"]["content"].as_str().context("no reply text")?.to_string();
                return Ok((text, v["usage"].clone()));
            }
            // Only the status is kept: a service's error body could echo the request.
            Err(ureq::Error::Status(code, _)) => last = Some(anyhow::anyhow!("HTTP {code}")),
            Err(e) => last = Some(anyhow::anyhow!("{}", e.kind())),
        }
        std::thread::sleep(Duration::from_secs(5 << attempt));
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no reply")))
}
