//! What passes between OpenCode's form of a chat request and the gateway's.
//! Everything that goes out is named here, so that nothing goes out unnoticed.

use std::fmt;

use serde_json::{Map, Value};

use super::super::client::{CloudError, MODEL};

/// The output limit of a request that names none, and the most one may name.
const DEFAULT_TOKENS: u32 = 8 * 1024;
const MOST_TOKENS: u32 = 32 * 1024;
/// Fields that are known and do no harm, but are not passed on.
const DROPPED: [&str; 11] = [
    // The client sets its own.
    "stream_options",
    "temperature",
    "top_p",
    "frequency_penalty",
    "presence_penalty",
    "seed",
    "stop",
    "store",
    "reasoning_effort",
    "prompt_cache_key",
    // Rook decides on each tool call, however many come at once.
    "parallel_tool_calls",
];

/// A request in the client's terms.
pub(super) struct Translated {
    pub messages: Vec<Value>,
    pub tools: Vec<Value>,
    pub max_tokens: u32,
    pub stream: bool,
    /// Whether OpenCode sent tools, even ones that none may call. Its title
    /// requests, which go beside an answer, send none.
    pub offers_tools: bool,
}

/// Why a request is not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    Request,
    Model,
    Media,
}

/// Reads OpenCode's request. A field that is not named is refused.
pub(super) fn request(body: &[u8]) -> Result<Translated, Unfit> {
    let Ok(Value::Object(fields)) = serde_json::from_slice(body) else {
        return Err(Unfit::Request);
    };
    // Looked at first, and never passed on: the client names its own.
    if fields.get("model").and_then(Value::as_str) != Some(MODEL) {
        return Err(Unfit::Model);
    }
    let mut request = Translated {
        messages: Vec::new(),
        tools: Vec::new(),
        max_tokens: DEFAULT_TOKENS,
        stream: false,
        offers_tools: false,
    };
    let mut limits = 0;
    let mut no_tools = false;
    for (name, value) in fields {
        match (name.as_str(), value) {
            ("model", _) => {}
            ("messages", Value::Array(messages)) => {
                let messages = messages.into_iter().map(message);
                request.messages = messages.collect::<Result<_, _>>()?;
            }
            // The client checks each tool.
            ("tools", Value::Array(tools)) => request.tools = tools,
            ("tool_choice", Value::String(choice)) if choice == "auto" => {}
            ("tool_choice", Value::String(choice)) if choice == "none" => no_tools = true,
            ("max_tokens" | "max_completion_tokens", Value::Null) => {}
            ("max_tokens" | "max_completion_tokens", value) => {
                request.max_tokens = token_limit(&value)?;
                limits += 1;
            }
            ("stream", Value::Bool(stream)) => request.stream = stream,
            (name, _) if DROPPED.contains(&name) => {}
            _ => return Err(Unfit::Request),
        }
    }
    request.offers_tools = !request.tools.is_empty();
    if no_tools {
        request.tools.clear();
    }
    if limits > 1 || request.messages.is_empty() {
        return Err(Unfit::Request);
    }
    Ok(request)
}

/// A positive whole number, lowered to the most that is allowed.
fn token_limit(value: &Value) -> Result<u32, Unfit> {
    let named = value.as_u64().filter(|tokens| *tokens > 0);
    let named = named.ok_or(Unfit::Request)?;
    Ok(named.min(u64::from(MOST_TOKENS)) as u32)
}

fn message(message: Value) -> Result<Value, Unfit> {
    let Value::Object(mut fields) = message else {
        return Err(Unfit::Request);
    };
    let role = fields.get("role").and_then(Value::as_str);
    let role = role.filter(|role| ["system", "user", "assistant", "tool"].contains(role));
    let assistant = role.ok_or(Unfit::Request)? == "assistant";
    let thought = take_thought(&mut fields)?;
    let calls_tools = match fields.get("tool_calls") {
        None => false,
        Some(Value::Null) => false,
        Some(Value::Array(calls)) if assistant && calls.iter().all(is_call) => !calls.is_empty(),
        Some(_) => return Err(Unfit::Request),
    };
    if !calls_tools {
        fields.remove("tool_calls");
    }
    for (name, value) in &fields {
        match name.as_str() {
            "role" | "tool_calls" => {}
            "name" | "tool_call_id" if value.is_string() => {}
            "content" => content(value)?,
            _ => return Err(Unfit::Request),
        }
    }
    // The model gets its thinking back only beside its own tool calls.
    if let Some(thought) = thought.filter(|_| calls_tools) {
        fields.insert("reasoning".into(), thought.into());
    }
    Ok(Value::Object(fields))
}

/// Takes the thinking out under either name that OpenCode may give it. Empty
/// thinking is none.
fn take_thought(fields: &mut Map<String, Value>) -> Result<Option<String>, Unfit> {
    let mut thought = None;
    for name in ["reasoning_content", "reasoning"] {
        match fields.remove(name) {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) if text.is_empty() => {}
            Some(Value::String(text)) if thought.is_none() => thought = Some(text),
            Some(_) => return Err(Unfit::Request),
        }
    }
    Ok(thought)
}

/// Text alone: a string, nothing, or parts of text.
fn content(content: &Value) -> Result<(), Unfit> {
    match content {
        Value::Null | Value::String(_) => Ok(()),
        Value::Array(parts) => parts.iter().try_for_each(text_part),
        _ => Err(Unfit::Request),
    }
}

fn text_part(part: &Value) -> Result<(), Unfit> {
    match part["type"].as_str() {
        Some("text") if part["text"].is_string() && has_only(part, &["type", "text"]) => Ok(()),
        Some("image_url" | "image" | "input_audio" | "file") => Err(Unfit::Media),
        _ => Err(Unfit::Request),
    }
}

fn is_call(call: &Value) -> bool {
    let function = &call["function"];
    has_only(call, &["id", "type", "function"])
        && call["id"].is_string()
        && call["type"] == "function"
        && has_only(function, &["name", "arguments"])
        && function["name"].is_string()
        && function["arguments"].is_string()
}

fn has_only(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|fields| fields.keys().all(|name| allowed.contains(&name.as_str())))
}

/// Gives the thinking of an answer, whole or a piece of one, the name OpenCode
/// reads first, and takes out the forms that it would send back in other fields.
pub(super) fn answer(object: &mut Value) {
    let Some(choices) = object.get_mut("choices").and_then(Value::as_array_mut) else {
        return;
    };
    for choice in choices {
        for part in ["delta", "message"] {
            if let Some(fields) = choice.get_mut(part).and_then(Value::as_object_mut) {
                rename_thought(fields);
            }
        }
    }
}

fn rename_thought(fields: &mut Map<String, Value>) {
    fields.remove("reasoning_details");
    fields.remove("reasoning_opaque");
    if let Some(thought) = fields.remove("reasoning")
        && !thought.is_null()
    {
        fields.insert("reasoning_content".into(), thought);
    }
}

impl fmt::Display for Unfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unfit::Request => CloudError::BadRequest.fmt(f),
            Unfit::Model => f.write_str("Rook asks the cloud for one model only, not this one."),
            Unfit::Media => {
                f.write_str("Rook can't send pictures or files to the cloud model yet.")
            }
        }
    }
}
