//! MCP result models.
//!
//! 所有类型都保留原生 `raw` JSON（扩展字段不丢失），并暴露常用字段的只读投影。
//! 解析失败返回 `EgmcError { code: "parse" }`，由调用方补上 phase。

use serde_json::{Map, Value};

use crate::error::EgmcError;

fn as_object<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, EgmcError> {
    v.as_object()
        .ok_or_else(|| EgmcError::new("parse", format!("{what} 不是 JSON 对象")))
}

fn opt_string(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_string)
}

fn array_or_empty(obj: &Map<String, Value>, key: &str) -> Vec<Value> {
    obj.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// `initialize` 返回的 serverInfo + 协商后的协议版本 / instructions。
#[derive(Debug, Clone)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub title: Option<String>,
    pub protocol_version: Option<String>,
    pub instructions: Option<String>,
    pub raw: Value,
}

impl ServerInfo {
    pub fn from_initialize(
        server_info: &Value,
        protocol_version: &str,
        instructions: Option<&str>,
    ) -> Result<Self, EgmcError> {
        let obj = as_object(server_info, "serverInfo")?;
        let name = opt_string(obj, "name").unwrap_or_default();
        let version = opt_string(obj, "version").unwrap_or_default();
        Ok(Self {
            name,
            version,
            title: opt_string(obj, "title"),
            protocol_version: Some(protocol_version.to_string()),
            instructions: instructions.map(str::to_string),
            raw: server_info.clone(),
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `initialize` 返回的 capabilities（保留原始 JSON）。
#[derive(Debug, Clone, Default)]
pub struct ServerCapabilities {
    pub raw: Value,
}

impl ServerCapabilities {
    pub fn from_value(value: Value) -> Self {
        Self { raw: value }
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }

    fn has(&self, key: &str) -> bool {
        self.raw.get(key).map(|v| !v.is_null()).unwrap_or(false)
    }

    pub fn tools(&self) -> bool {
        self.has("tools")
    }

    pub fn resources(&self) -> bool {
        self.has("resources")
    }

    pub fn prompts(&self) -> bool {
        self.has("prompts")
    }

    pub fn logging(&self) -> bool {
        self.has("logging")
    }

    pub fn completions(&self) -> bool {
        self.has("completions")
    }
}

/// `tools/list` 中的一个工具描述。
#[derive(Debug, Clone)]
pub struct Tool {
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub input_schema: Value,
    pub output_schema: Option<Value>,
    pub annotations: Option<Value>,
    pub raw: Value,
}

impl Tool {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "tool")?;
        let name = opt_string(obj, "name")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| EgmcError::new("parse", "tool 缺少 name"))?;
        Ok(Self {
            name,
            title: opt_string(obj, "title"),
            description: opt_string(obj, "description"),
            input_schema: obj.get("inputSchema").cloned().unwrap_or(Value::Null),
            output_schema: obj.get("outputSchema").cloned().filter(|v| !v.is_null()),
            annotations: obj.get("annotations").cloned().filter(|v| !v.is_null()),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `tools/call` 的原生结果。`is_error=true` 表示工具业务错误，不是协议错误。
#[derive(Debug, Clone)]
pub struct CallToolResult {
    pub content: Vec<Value>,
    pub structured_content: Option<Value>,
    pub is_error: bool,
    pub raw: Value,
}

impl CallToolResult {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "callToolResult")?;
        Ok(Self {
            content: array_or_empty(obj, "content"),
            structured_content: obj
                .get("structuredContent")
                .cloned()
                .filter(|v| !v.is_null()),
            is_error: obj.get("isError").and_then(Value::as_bool).unwrap_or(false),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `resources/list` 中的一个资源。
#[derive(Debug, Clone)]
pub struct Resource {
    pub uri: String,
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub mime_type: Option<String>,
    pub raw: Value,
}

impl Resource {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "resource")?;
        let uri =
            opt_string(obj, "uri").ok_or_else(|| EgmcError::new("parse", "resource 缺少 uri"))?;
        let name = opt_string(obj, "name").unwrap_or_default();
        Ok(Self {
            uri,
            name,
            title: opt_string(obj, "title"),
            description: opt_string(obj, "description"),
            mime_type: opt_string(obj, "mimeType"),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `resources/templates/list` 中的一个资源模板。
#[derive(Debug, Clone)]
pub struct ResourceTemplate {
    pub uri_template: String,
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub mime_type: Option<String>,
    pub raw: Value,
}

impl ResourceTemplate {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "resourceTemplate")?;
        let uri_template = opt_string(obj, "uriTemplate")
            .ok_or_else(|| EgmcError::new("parse", "resourceTemplate 缺少 uriTemplate"))?;
        let name = opt_string(obj, "name").unwrap_or_default();
        Ok(Self {
            uri_template,
            name,
            title: opt_string(obj, "title"),
            description: opt_string(obj, "description"),
            mime_type: opt_string(obj, "mimeType"),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `resources/read` 结果（原生 contents 数组 + raw）。
#[derive(Debug, Clone)]
pub struct ReadResourceResult {
    pub contents: Vec<Value>,
    pub raw: Value,
}

impl ReadResourceResult {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "readResourceResult")?;
        Ok(Self {
            contents: array_or_empty(obj, "contents"),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `prompts/list` 中的一个提示模板。
#[derive(Debug, Clone)]
pub struct Prompt {
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub arguments: Vec<Value>,
    pub raw: Value,
}

impl Prompt {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "prompt")?;
        let name = opt_string(obj, "name")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| EgmcError::new("parse", "prompt 缺少 name"))?;
        Ok(Self {
            name,
            title: opt_string(obj, "title"),
            description: opt_string(obj, "description"),
            arguments: array_or_empty(obj, "arguments"),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `prompts/get` 结果。
#[derive(Debug, Clone)]
pub struct GetPromptResult {
    pub description: Option<String>,
    pub messages: Vec<Value>,
    pub raw: Value,
}

impl GetPromptResult {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "getPromptResult")?;
        Ok(Self {
            description: opt_string(obj, "description"),
            messages: array_or_empty(obj, "messages"),
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

/// `completion/complete` 结果。
#[derive(Debug, Clone)]
pub struct CompleteResult {
    pub completion: Value,
    pub raw: Value,
}

impl CompleteResult {
    pub fn from_value(value: Value) -> Result<Self, EgmcError> {
        let obj = as_object(&value, "completeResult")?;
        let completion = obj.get("completion").cloned().unwrap_or(Value::Null);
        Ok(Self {
            completion,
            raw: value,
        })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}
