//! Remote model services: the ones Settings offers to fill in, how each is spoken to, and the models each lists.
//!
//! Most services answer OpenAI's chat completions, which is what the agent writes and reads. Anthropic answers its
//! own Messages API instead, so a request for it is written in that shape here, and its reply put back into the
//! chat completions shape the agent already reads ([`to_anthropic`], [`from_anthropic`]).

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

/// Which API a remote service speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ApiKind {
    /// OpenAI's chat completions, as DeepSeek, Gemini, Mistral, xAI, Groq, OpenRouter, Ollama and most others answer.
    #[default]
    OpenAi,
    /// Anthropic's Messages API.
    Anthropic,
}

impl ApiKind {
    /// How the kind is kept in the settings file.
    pub fn setting(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
        }
    }

    /// The kind for a saved setting and address. Anthropic's own host always speaks its Messages API; elsewhere
    /// the saved kind holds, and a settings file from before there was a choice is OpenAI-compatible.
    pub fn resolve(setting: &str, base_url: &str) -> Self {
        if host(base_url) == "api.anthropic.com" {
            return Self::Anthropic;
        }
        match setting {
            "anthropic" => Self::Anthropic,
            _ => Self::OpenAi,
        }
    }
}

/// A service Settings can fill in: its name, address, a fast and inexpensive model that answers tool calls
/// well, and the API it speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
    pub api: ApiKind,
}

/// The services Settings offers, DeepSeek first as before. Addresses and models as each service's documentation
/// gives them (December 2026): platform.openai.com → developers.openai.com/api/docs/models/gpt-6-luna,
/// aistudio.google.com/docs/openai and /docs/models, docs.mistral.ai/models/mistral-small-4-0-26-03,
/// docs.grok.com/docs/models, console.groq.com/docs/models, openrouter.ai/docs/api-reference/list-available-models,
/// platform.claude.com/docs/en/about-claude/models/overview. Anything else that speaks OpenAI's chat completions
/// (Ollama, LM Studio, vLLM, a company's gateway) is set up as a custom service.
pub const PRESETS: &[Preset] = &[
    Preset { name: "DeepSeek", base_url: "https://api.deepseek.com", model: "deepseek-flash", api: ApiKind::OpenAi },
    Preset { name: "OpenAI", base_url: "https://api.openai.com/v1", model: "gpt-6-luna", api: ApiKind::OpenAi },
    Preset { name: "Anthropic", base_url: "https://api.anthropic.com", model: "claude-haiku-5-5", api: ApiKind::Anthropic },
    Preset { name: "Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai/", model: "gemini-3.8-flash", api: ApiKind::OpenAi },
    Preset { name: "Mistral", base_url: "https://api.mistral.ai/v1", model: "mistral-small-latest", api: ApiKind::OpenAi },
    Preset { name: "xAI", base_url: "https://api.x.ai/v1", model: "grok-4.3", api: ApiKind::OpenAi },
    Preset { name: "Groq", base_url: "https://api.groq.com/openai/v1", model: "openai/gpt-oss-120b", api: ApiKind::OpenAi },
    Preset { name: "OpenRouter", base_url: "https://openrouter.ai/api/v1", model: "anthropic/claude-haiku-5.5", api: ApiKind::OpenAi },
];

/// An address's host, lowercased, however much of it was typed: `api.deepseek.com`, `https://api.deepseek.com/v1`.
pub fn host(url: &str) -> String {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Any login before the host, and the port after it, are not part of it.
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.split(':').next().unwrap_or_default().to_ascii_lowercase()
}

/// The preset an address is for, by its host.
pub fn preset_for(base_url: &str) -> Option<&'static Preset> {
    let wanted = host(base_url);
    (!wanted.is_empty()).then(|| PRESETS.iter().find(|p| host(p.base_url) == wanted)).flatten()
}

/// The service an address is for, to name it: the preset's name, or else the host. Empty for no address.
pub fn provider_name(base_url: &str) -> String {
    preset_for(base_url).map_or_else(|| host(base_url), |p| p.name.to_string())
}

/// The API version sent to Anthropic.
pub(crate) const ANTHROPIC_VERSION: &str = "2026-10-21";

/// Anthropic's root without the path, however the address was given: `https://api.anthropic.com`, `…/v1`, `…/v1/messages`.
fn anthropic_root(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    let base = base.strip_suffix("/messages").unwrap_or(base);
    base.strip_suffix("/v1").unwrap_or(base).to_string()
}

/// `<root>/v1/messages`.
pub(crate) fn messages_url(base: &str) -> String {
    format!("{}/v1/messages", anthropic_root(base))
}

/// Where a service lists its models: Anthropic's `/v1/models`, and for the others `<base>/models` beside
/// `<base>/chat/completions`, as OpenAI's `/v1/models` and Gemini's `/v1beta/openai/models` are.
pub fn models_url(base: &str, api: ApiKind) -> String {
    match api {
        ApiKind::Anthropic => format!("{}/v1/models", anthropic_root(base)),
        ApiKind::OpenAi => {
            let base = base.trim().trim_end_matches('/');
            let base = base.strip_suffix("/chat/completions").unwrap_or(base);
            format!("{base}/models")
        }
    }
}

/// The headers a request to the service carries with its key.
pub(crate) fn auth_headers(api: ApiKind, key: &str) -> Vec<(&'static str, String)> {
    match api {
        ApiKind::OpenAi => vec![("Authorization", format!("Bearer {key}"))],
        ApiKind::Anthropic => vec![("x-api-key", key.to_string()), ("anthropic-version", ANTHROPIC_VERSION.to_string())],
    }
}

/// The room a reply to Anthropic is given at least: its current models think before they answer, and the thinking
/// counts against the reply's room, so the agent's usual 4,096 tokens could cut the answer off.
const ANTHROPIC_MIN_TOKENS: u64 = 16_000;

/// A chat completions request written as a Messages request. The system messages become the top-level system
/// prompt, kept in the prompt cache; assistant tool calls become `tool_use` blocks and tool results `tool_result`
/// blocks in a user turn; turns of one role in a row are joined. Sampling settings are left out: current models
/// take none.
pub fn to_anthropic(body: &Value) -> Value {
    let mut system: Vec<String> = Vec::new();
    let mut turns: Vec<(String, Vec<Value>)> = Vec::new();
    for m in body["messages"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let (role, blocks) = match m["role"].as_str().unwrap_or_default() {
            "system" | "developer" => {
                system.push(text_of(&m["content"]));
                continue;
            }
            "assistant" => ("assistant", assistant_blocks(m)),
            "tool" => ("user", vec![json!({ "type": "tool_result", "tool_use_id": m["tool_call_id"], "content": text_of(&m["content"]) })]),
            _ => ("user", user_blocks(&m["content"])),
        };
        match turns.last_mut() {
            Some((last, so_far)) if last == role => so_far.extend(blocks),
            _ => turns.push((role.to_string(), blocks)),
        }
    }
    let max_tokens = body["max_tokens"].as_u64().unwrap_or(4096).max(ANTHROPIC_MIN_TOKENS);
    let mut out = json!({
        "model": body["model"],
        "max_tokens": max_tokens,
        "messages": turns.into_iter().map(|(role, content)| json!({ "role": role, "content": content })).collect::<Vec<_>>(),
    });
    let system = system.into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n\n");
    if !system.is_empty() {
        // The long fixed prompt (and the tools before it) read from the cache on every line after the first.
        out["system"] = json!([{ "type": "text", "text": system, "cache_control": { "type": "ephemeral" } }]);
    }
    if let Some(tools) = body["tools"].as_array() {
        out["tools"] = tools
            .iter()
            .map(|t| {
                let f = &t["function"];
                json!({ "name": f["name"], "description": f["description"].as_str().unwrap_or_default(), "input_schema": if f["parameters"].is_object() { f["parameters"].clone() } else { json!({ "type": "object", "properties": {} }) } })
            })
            .collect();
        out["tool_choice"] = match body["tool_choice"].as_str() {
            Some("none") => json!({ "type": "none" }),
            _ => json!({ "type": "auto" }),
        };
    }
    out
}

/// The words of a message's content, whether a string or a list of parts.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A text block, never empty: Anthropic turns an empty one away.
fn text_block(text: &str) -> Value {
    json!({ "type": "text", "text": if text.trim().is_empty() { "-" } else { text } })
}

fn user_blocks(content: &Value) -> Vec<Value> {
    let Value::Array(parts) = content else { return vec![text_block(&text_of(content))] };
    let blocks: Vec<Value> = parts
        .iter()
        .filter_map(|p| match p["type"].as_str() {
            Some("text") => Some(text_block(p["text"].as_str().unwrap_or_default())),
            Some("image_url") => {
                let url = p["image_url"]["url"].as_str()?;
                Some(match url.strip_prefix("data:").and_then(|rest| rest.split_once(";base64,")) {
                    Some((media_type, data)) => json!({ "type": "image", "source": { "type": "base64", "media_type": media_type, "data": data } }),
                    None => json!({ "type": "image", "source": { "type": "url", "url": url } }),
                })
            }
            _ => None,
        })
        .collect();
    if blocks.is_empty() { vec![text_block("")] } else { blocks }
}

fn assistant_blocks(m: &Value) -> Vec<Value> {
    // A reply from Anthropic going back as it came, thinking and all, as a turn with tools must.
    if let Some(blocks) = m["content_blocks"].as_array().filter(|b| !b.is_empty()) {
        return blocks.clone();
    }
    let mut blocks = Vec::new();
    let text = text_of(&m["content"]);
    let calls = m["tool_calls"].as_array().map(Vec::as_slice).unwrap_or_default();
    if !text.trim().is_empty() || calls.is_empty() {
        blocks.push(text_block(&text));
    }
    for call in calls {
        let f = &call["function"];
        let input = match &f["arguments"] {
            Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
            Value::Object(o) => Value::Object(o.clone()),
            _ => json!({}),
        };
        blocks.push(json!({ "type": "tool_use", "id": call["id"], "name": f["name"], "input": input }));
    }
    blocks
}

/// A Messages reply as the chat completions reply the agent reads: its text, its tool calls, why it stopped and
/// what it used, with the tokens read from the cache counted in the prompt's as OpenAI counts them. The reply's
/// own blocks go along as `content_blocks`, for [`to_anthropic`] to send back unchanged.
pub fn from_anthropic(reply: &Value) -> Value {
    let blocks = reply["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let text: String = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("");
    let calls: Vec<Value> = blocks
        .iter()
        .filter(|b| b["type"] == "tool_use")
        .map(|b| json!({ "id": b["id"], "type": "function", "function": { "name": b["name"], "arguments": b["input"].to_string() } }))
        .collect();
    let mut message = json!({ "role": "assistant", "content": text });
    if !calls.is_empty() {
        message["tool_calls"] = json!(calls);
        message["content_blocks"] = json!(blocks);
    }
    let finish = match reply["stop_reason"].as_str() {
        Some("end_turn" | "stop_sequence") => "stop",
        Some("max_tokens") => "length",
        Some("tool_use") => "tool_calls",
        Some("refusal") => "content_filter",
        Some(other) => other,
        None => "stop",
    };
    let usage = &reply["usage"];
    let n = |key: &str| usage[key].as_u64().unwrap_or(0);
    let (cached, written) = (n("cache_read_input_tokens"), n("cache_creation_input_tokens"));
    json!({
        "choices": [{ "message": message, "finish_reason": finish }],
        "usage": {
            "prompt_tokens": n("input_tokens") + cached + written,
            "completion_tokens": n("output_tokens"),
            "prompt_tokens_details": { "cached_tokens": cached },
        },
    })
}

/// How long listing a service's models may take: it is only a convenience beside a field that can be typed in.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(8);

/// The chat models a service lists, newest first where it says when each came out, else by name; models plainly
/// for something else (embeddings, speech, images, moderation) left out. Through the proxy chosen in Settings.
pub fn list_models(base_url: &str, key: &str, api: ApiKind) -> Result<Vec<String>> {
    let base_url = base_url.trim();
    if base_url.is_empty() {
        bail!("no address");
    }
    let url = models_url(base_url, api);
    let mut entries = Vec::new();
    let mut after: Option<String> = None;
    // Anthropic lists a page at a time; a few pages are more than it has.
    for _ in 0..5 {
        let page_url = match (api, &after) {
            (ApiKind::Anthropic, Some(id)) => format!("{url}?limit=1000&after_id={id}"),
            (ApiKind::Anthropic, None) => format!("{url}?limit=1000"),
            _ => url.clone(),
        };
        let mut call = crate::http(&page_url).get(&page_url).timeout(LIST_TIMEOUT);
        if !key.is_empty() {
            for (name, value) in auth_headers(api, key) {
                call = call.set(name, &value);
            }
        }
        let reply: Value = call.call().with_context(|| format!("listing models at {url}"))?.into_json().context("the model list is not JSON")?;
        entries.extend(model_entries(&reply));
        match (api, reply["has_more"].as_bool(), reply["last_id"].as_str()) {
            (ApiKind::Anthropic, Some(true), Some(last)) => after = Some(last.to_string()),
            _ => break,
        }
    }
    Ok(chat_models(entries))
}

/// The models to offer under the model field: those listed, or none and why not when the service could not be
/// asked (no key, a wrong address, offline, turned away). Never an error: the field can always be typed in.
pub fn offered_models(base_url: &str, key: &str, api: ApiKind) -> (Vec<String>, Option<String>) {
    match list_models(base_url, key, api) {
        Ok(models) => (models, None),
        Err(e) => (Vec::new(), Some(format!("{e:#}"))),
    }
}

/// One listed model: its id, and when it came out where the list says.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub created: Option<i64>,
}

/// The models in a list as services give it: OpenAI's `{"data": [{"id", "created"}]}`, Anthropic's
/// `{"data": [{"id", "created_at"}]}`, a bare array, or Ollama's `{"models": [{"name"}]}`. Gemini's ids come as
/// `models/…`, which its chat completions take without the prefix.
pub fn model_entries(reply: &Value) -> Vec<Listed> {
    let list = reply["data"].as_array().or_else(|| reply["models"].as_array()).or_else(|| reply.as_array());
    list.map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            let id = m.as_str().or_else(|| m["id"].as_str()).or_else(|| m["name"].as_str())?.trim();
            let id = id.strip_prefix("models/").unwrap_or(id);
            let created = m["created"].as_i64().or_else(|| m["created_at"].as_str().and_then(date_number));
            (!id.is_empty()).then(|| Listed { id: id.to_string(), created })
        })
        .collect()
}

/// `2025-02-19T00:00:00Z` as a number that orders as the dates do.
fn date_number(text: &str) -> Option<i64> {
    let digits: String = text.chars().take_while(|c| *c != 'T' && *c != ' ').filter(char::is_ascii_digit).collect();
    (digits.len() == 8).then(|| digits.parse().ok()).flatten()
}

/// Words in a model's id that say it is not for chat.
const NOT_CHAT: [&str; 22] = [
    "embed", "tts", "whisper", "transcribe", "speech", "audio", "realtime", "dall-e", "image", "imagen", "veo", "sora", "moderation", "rerank", "guard", "ocr", "lyria", "orpheus", "playai", "davinci", "babbage", "aqa",
];

/// Whether a model's id plainly says it is for something other than chat.
pub fn is_chat_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    !NOT_CHAT.iter().any(|word| id.contains(word))
}

/// The chat models among those listed, each once: newest first when every one says when it came out, by name otherwise.
pub fn chat_models(entries: Vec<Listed>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut chat: Vec<Listed> = entries.into_iter().filter(|m| is_chat_model(&m.id) && seen.insert(m.id.clone())).collect();
    if chat.iter().all(|m| m.created.is_some()) {
        chat.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id)));
    } else {
        chat.sort_by(|a, b| a.id.cmp(&b.id));
    }
    chat.into_iter().map(|m| m.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropics_host_speaks_messages_and_nothing_saved_is_openai_compatible() {
        assert_eq!(ApiKind::resolve("", "https://api.anthropic.com"), ApiKind::Anthropic);
        assert_eq!(ApiKind::resolve("openai", "https://api.anthropic.com/v1"), ApiKind::Anthropic);
        assert_eq!(ApiKind::resolve("", "https://api.deepseek.com"), ApiKind::OpenAi);
        assert_eq!(ApiKind::resolve("anthropic", "https://gateway.example.com/anthropic"), ApiKind::Anthropic);
        assert_eq!(ApiKind::resolve("nonsense", "http://localhost:11434/v1"), ApiKind::OpenAi);
    }

    #[test]
    fn every_preset_is_found_by_its_address_and_named() {
        for p in PRESETS {
            assert_eq!(preset_for(p.base_url), Some(p));
            assert_eq!(provider_name(p.base_url), p.name);
            assert_eq!(ApiKind::resolve(p.api.setting(), p.base_url), p.api);
            assert!(!p.model.is_empty() && is_chat_model(p.model), "{}", p.name);
        }
        assert_eq!(PRESETS[0].name, "DeepSeek");
        assert_eq!(provider_name("api.deepseek.com"), "DeepSeek");
        assert_eq!(provider_name("https://generativelanguage.googleapis.com/v1beta/openai"), "Gemini");
        assert_eq!(provider_name("http://localhost:11434/v1"), "localhost");
        assert_eq!(provider_name(""), "");
        assert_eq!(preset_for("https://llm.example.com/v1"), None);
    }

    #[test]
    fn each_service_lists_its_models_beside_its_chat() {
        assert_eq!(models_url("https://api.openai.com/v1", ApiKind::OpenAi), "https://api.openai.com/v1/models");
        assert_eq!(models_url("https://generativelanguage.googleapis.com/v1beta/openai/", ApiKind::OpenAi), "https://generativelanguage.googleapis.com/v1beta/openai/models");
        assert_eq!(models_url("http://localhost:11434/v1/chat/completions", ApiKind::OpenAi), "http://localhost:11434/v1/models");
        assert_eq!(models_url("https://api.anthropic.com", ApiKind::Anthropic), "https://api.anthropic.com/v1/models");
        assert_eq!(models_url("https://api.anthropic.com/v1/", ApiKind::Anthropic), "https://api.anthropic.com/v1/models");
        assert_eq!(messages_url("https://api.anthropic.com"), "https://api.anthropic.com/v1/messages");
        assert_eq!(messages_url("https://api.anthropic.com/v1/messages"), "https://api.anthropic.com/v1/messages");
    }

    #[test]
    fn a_chat_request_becomes_a_messages_request() {
        let body = json!({
            "model": "claude-haiku-5-5", "temperature": 0, "max_tokens": 4096, "stream": false, "tool_choice": "auto",
            "tools": [{ "type": "function", "function": { "name": "add", "description": "Add a node", "parameters": { "type": "object", "properties": { "label": { "type": "string" } }, "required": ["label"] } } }],
            "messages": [
                { "role": "system", "content": "Draw the board." },
                { "role": "user", "content": "We ship Friday." },
                { "role": "assistant", "content": "", "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "add", "arguments": "{\"label\":\"Ship Friday\"}" } }, { "id": "c2", "type": "function", "function": { "name": "add", "arguments": "{\"label\":\"QA\"}" } }] },
                { "role": "tool", "tool_call_id": "c1", "content": "ok" },
                { "role": "tool", "tool_call_id": "c2", "content": "ok" },
                { "role": "user", "content": "And QA first." },
            ],
        });
        let out = to_anthropic(&body);
        assert_eq!(out["model"], "claude-haiku-5-5");
        assert!(out.get("temperature").is_none() && out.get("stream").is_none());
        assert_eq!(out["max_tokens"], 16_000);
        assert_eq!(out["system"], json!([{ "type": "text", "text": "Draw the board.", "cache_control": { "type": "ephemeral" } }]));
        assert_eq!(out["tools"][0], json!({ "name": "add", "description": "Add a node", "input_schema": { "type": "object", "properties": { "label": { "type": "string" } }, "required": ["label"] } }));
        assert_eq!(out["tool_choice"], json!({ "type": "auto" }));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3, "the tool results and the next line are one user turn: {messages:?}");
        assert_eq!(messages[0], json!({ "role": "user", "content": [{ "type": "text", "text": "We ship Friday." }] }));
        assert_eq!(messages[1]["content"], json!([{ "type": "tool_use", "id": "c1", "name": "add", "input": { "label": "Ship Friday" } }, { "type": "tool_use", "id": "c2", "name": "add", "input": { "label": "QA" } }]));
        assert_eq!(messages[2]["content"], json!([{ "type": "tool_result", "tool_use_id": "c1", "content": "ok" }, { "type": "tool_result", "tool_use_id": "c2", "content": "ok" }, { "type": "text", "text": "And QA first." }]));
    }

    #[test]
    fn a_messages_reply_reads_as_a_chat_reply() {
        let reply = json!({
            "id": "msg_1", "type": "message", "role": "assistant", "stop_reason": "tool_use",
            "content": [{ "type": "thinking", "thinking": "", "signature": "s" }, { "type": "text", "text": "Drawing." }, { "type": "tool_use", "id": "toolu_1", "name": "add", "input": { "label": "Ship Friday" } }],
            "usage": { "input_tokens": 20, "cache_read_input_tokens": 3000, "cache_creation_input_tokens": 0, "output_tokens": 42 },
        });
        let out = from_anthropic(&reply);
        let message = &out["choices"][0]["message"];
        assert_eq!(message["content"], "Drawing.");
        assert_eq!(message["tool_calls"], json!([{ "id": "toolu_1", "type": "function", "function": { "name": "add", "arguments": "{\"label\":\"Ship Friday\"}" } }]));
        assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(out["usage"]["prompt_tokens"], 3020);
        assert_eq!(out["usage"]["completion_tokens"], 42);
        assert_eq!(out["usage"]["prompt_tokens_details"]["cached_tokens"], 3000);
        // Going back into the conversation, the turn is the reply's own blocks, thinking included.
        let echoed = crate::tools::echo(&out).unwrap();
        let again = to_anthropic(&json!({ "model": "m", "messages": [{ "role": "user", "content": "x" }, echoed] }));
        assert_eq!(again["messages"][1]["content"], reply["content"]);
        let plain = from_anthropic(&json!({ "content": [{ "type": "text", "text": "Hi" }], "stop_reason": "end_turn", "usage": { "input_tokens": 5, "output_tokens": 1 } }));
        assert_eq!(plain["choices"][0]["message"]["content"], "Hi");
        assert_eq!(plain["choices"][0]["finish_reason"], "stop");
        assert!(plain["choices"][0]["message"].get("tool_calls").is_none());
    }

    #[test]
    fn model_lists_of_either_shape_are_read() {
        let openai = json!({ "object": "list", "data": [
            { "id": "gpt-old", "object": "model", "created": 100 },
            { "id": "gpt-new", "object": "model", "created": 300 },
            { "id": "text-embedding-3-small", "object": "model", "created": 200 },
            { "id": "whisper-1", "object": "model", "created": 150 },
        ] });
        assert_eq!(chat_models(model_entries(&openai)), ["gpt-new", "gpt-old"]);
        let anthropic = json!({ "data": [
            { "type": "model", "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5", "created_at": "2026-09-01T00:00:00Z" },
            { "type": "model", "id": "claude-sonnet-5-5", "display_name": "Claude Sonnet 5.5", "created_at": "2026-10-01T00:00:00Z" },
            { "type": "model", "id": "claude-haiku-4-5", "display_name": "Claude Haiku 4.5", "created_at": "2025-10-01T00:00:00Z" },
        ], "has_more": false, "first_id": "claude-sonnet-5-5", "last_id": "claude-haiku-4-5" });
        assert_eq!(chat_models(model_entries(&anthropic)), ["claude-sonnet-5-5", "claude-haiku-5-5", "claude-haiku-4-5"]);
        let gemini = json!({ "object": "list", "data": [{ "id": "models/gemini-2.5-flash", "object": "model" }, { "id": "models/text-embedding-004" }, { "id": "models/gemini-2.5-pro" }] });
        assert_eq!(chat_models(model_entries(&gemini)), ["gemini-2.5-flash", "gemini-2.5-pro"], "by name, without the prefix");
        assert_eq!(chat_models(model_entries(&json!({ "models": [{ "name": "qwen3:4b" }, { "name": "qwen3:4b" }] }))), ["qwen3:4b"]);
        assert!(chat_models(model_entries(&json!({ "error": "nope" }))).is_empty());
    }

    #[test]
    fn models_plainly_for_something_else_are_left_out() {
        for id in ["text-embedding-3-large", "gpt-4o-mini-tts", "whisper-large-v3", "gpt-4o-transcribe", "dall-e-3", "gpt-image-1", "omni-moderation-latest", "gpt-realtime", "imagen-4.0-generate-001", "veo-3.0", "meta-llama/llama-guard-4-12b", "mistral-ocr-latest", "mistral-embed", "playai-tts"] {
            assert!(!is_chat_model(id), "{id}");
        }
        for id in ["gpt-6-luna", "claude-haiku-5-5", "gemini-3.8-flash", "mistral-small-latest", "grok-4.3", "openai/gpt-oss-120b", "deepseek-flash", "llama-3.3-70b-versatile"] {
            assert!(is_chat_model(id), "{id}");
        }
    }

    /// A server that answers every request with this status and body, and keeps each request: its line, headers and body.
    fn serve(status: &'static str, body: &'static str) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let keep = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut request = vec![0_u8; length];
                let _ = reader.read_exact(&mut request);
                keep.lock().unwrap().push(format!("{head}\r\n{}", String::from_utf8_lossy(&request)));
                let mut stream = stream;
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (base, asked)
    }

    #[test]
    fn anthropic_is_asked_on_its_own_terms_and_answers_as_a_chat_reply() {
        let reply = r#"{"id":"msg_1","type":"message","role":"assistant","model":"claude-haiku-5-5","stop_reason":"end_turn","content":[{"type":"text","text":"T 「Launch」"}],"usage":{"input_tokens":12,"cache_read_input_tokens":2048,"cache_creation_input_tokens":0,"output_tokens":7}}"#;
        let (base, asked) = serve("200 OK", reply);
        let provider = crate::Provider::remote(base, "test-key-not-real", "claude-haiku-5-5", "anthropic");
        let messages = [json!({ "role": "system", "content": "Draw." }), json!({ "role": "user", "content": "We launch." })];
        let whole = provider.chat_reply(&messages, 512).unwrap();
        assert_eq!(whole["choices"][0]["message"]["content"], "T 「Launch」");
        assert_eq!(whole["usage"]["prompt_tokens_details"]["cached_tokens"], 2048);
        assert_eq!(provider.chat(&messages, 512).unwrap(), "T 「Launch」");
        let request = asked.lock().unwrap()[0].clone();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let head = head.to_ascii_lowercase();
        assert!(head.starts_with("post /v1/messages "), "{head}");
        assert!(head.contains("x-api-key: test-key-not-real") && head.contains(&format!("anthropic-version: {ANTHROPIC_VERSION}")), "{head}");
        assert!(!head.contains("authorization:"), "the key goes in x-api-key alone");
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["system"][0]["text"], "Draw.");
        assert_eq!(body["messages"], json!([{ "role": "user", "content": [{ "type": "text", "text": "We launch." }] }]));
        assert!(body.get("temperature").is_none());

        // A turn with tools: the calls come back as the agent reads them.
        let reply = r#"{"stop_reason":"tool_use","content":[{"type":"tool_use","id":"toolu_1","name":"add","input":{"label":"Launch"}}],"usage":{"input_tokens":1,"output_tokens":1}}"#;
        let (base, asked) = serve("200 OK", reply);
        let provider = crate::Provider::remote(base, "k", "claude-haiku-5-5", "anthropic");
        let out = provider.call_tools(&[json!({ "role": "system", "content": "Draw." }), json!({ "role": "user", "content": "We launch." })]).unwrap();
        assert_eq!(crate::tools::calls(&out).len(), 1);
        let body: Value = serde_json::from_str(asked.lock().unwrap()[0].split_once("\r\n\r\n").unwrap().1).unwrap();
        assert!(body["tools"].as_array().is_some_and(|t| !t.is_empty() && t.iter().all(|t| t["input_schema"].is_object())));
        assert_eq!(body["tool_choice"], json!({ "type": "auto" }));
    }

    #[test]
    fn an_english_meeting_asks_anthropic_in_english_and_its_reply_keeps_to_the_meetings_script() {
        let reply = r#"{"stop_reason":"tool_use","content":[{"type":"tool_use","id":"toolu_1","name":"topic","input":{"title":"Return in下午"}}],"usage":{"input_tokens":1,"output_tokens":1}}"#;
        let (base, asked) = serve("200 OK", reply);
        let provider = crate::Provider::remote(base, "k", "claude-haiku-5-5", "anthropic");
        let line = alcyo_board::graph::Utterance { speaker: None, text: "We will come back later in the day".into(), pointing: vec![] };
        let drawn = crate::propose(&provider, &alcyo_board::graph::Graph::default(), &[], &line, provider.default_guidance(), None).unwrap();
        assert!(drawn.ops.contains("Return in") && !drawn.ops.contains("下午"), "the stray word is dropped: {}", drawn.ops);
        let body: Value = serde_json::from_str(asked.lock().unwrap()[0].split_once("\r\n\r\n").unwrap().1).unwrap();
        let system = body["system"][0]["text"].as_str().unwrap();
        assert!(system.starts_with("You keep the whiteboard"), "the English prompts: {}", &system[..80.min(system.len())]);
    }

    #[test]
    fn models_are_listed_from_either_service() {
        let (base, asked) = serve("200 OK", r#"{"object":"list","data":[{"id":"gpt-b","created":2},{"id":"gpt-a","created":1},{"id":"text-embedding-3-small","created":3}]}"#);
        assert_eq!(offered_models(&format!("{base}/v1"), "k", ApiKind::OpenAi), (vec!["gpt-b".to_string(), "gpt-a".to_string()], None));
        let head = asked.lock().unwrap()[0].to_ascii_lowercase();
        assert!(head.starts_with("get /v1/models ") && head.contains("authorization: bearer k"), "{head}");
        let (base, asked) = serve("200 OK", r#"{"data":[{"type":"model","id":"claude-haiku-5-5","created_at":"2026-09-01T00:00:00Z"}],"has_more":false,"last_id":"claude-haiku-5-5"}"#);
        assert_eq!(offered_models(&base, "k", ApiKind::Anthropic).0, ["claude-haiku-5-5"]);
        let head = asked.lock().unwrap()[0].to_ascii_lowercase();
        assert!(head.starts_with("get /v1/models?limit=1000 ") && head.contains("x-api-key: k") && head.contains("anthropic-version:"), "{head}");
    }

    #[test]
    fn a_service_that_cannot_be_asked_offers_no_models() {
        let (base, _) = serve("401 Unauthorized", r#"{"error":{"message":"Incorrect API key provided"}}"#);
        let (models, why) = offered_models(&format!("{base}/v1"), "wrong", ApiKind::OpenAi);
        assert!(models.is_empty() && why.is_some());
        let (models, why) = offered_models("", "k", ApiKind::OpenAi);
        assert!(models.is_empty() && why.is_some());
        // Nothing listens here.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (models, why) = offered_models(&format!("http://{closed}/v1"), "k", ApiKind::OpenAi);
        assert!(models.is_empty() && why.is_some());
        let (base, _) = serve("200 OK", "not json");
        assert!(offered_models(&base, "k", ApiKind::OpenAi).0.is_empty());
    }
}
