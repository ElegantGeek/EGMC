//! EGMC JNI 桥（Android / host JVM 共用）。
//!
//! 契约：
//! - 跨边界只传 UTF-8 JSON 字符串 + 不透明 jlong 句柄；不向 Java 抛异常、不泄漏引用。
//! - 所有返回统一信封：`{"ok":true,"data":...}` 或 `{"ok":false,"error":{code,message,httpStatus,rpcCode,phase,data}}`。
//! - 17 个导出符号：`Java_com_elegantgeek_egmc_EgmcNative_native{New,Connect,Close,Destroy,IsConnected,ServerInfo,Capabilities,SessionId,ListTools,CallTool,ListResources,ReadResource,ListResourceTemplates,ListPrompts,GetPrompt,CallRaw,Ping}`。
//! - `connect/close/网络调用` 均为阻塞调用，由 Kotlin 侧要求调用方在后台线程执行。
//! - 所有 FFI 入口 `catch_unwind`；句柄表防 double-destroy / 野句柄。

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use egmc_core::{EgmcClient, EgmcClientConfig, EgmcError};
use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jlong, jstring};
use serde_json::{Value, json};

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

static LIVE: LazyLock<Mutex<HashMap<jlong, Arc<Instance>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct InstanceInner {
    config: Option<EgmcClientConfig>,
    client: Option<Arc<EgmcClient>>,
}

struct Instance {
    runtime: tokio::runtime::Runtime,
    inner: Mutex<InstanceInner>,
}

fn inst_from_handle(handle: jlong) -> Result<Arc<Instance>, String> {
    if handle <= 0 {
        return Err("invalid handle".to_string());
    }
    let live = LIVE
        .lock()
        .map_err(|_| "live-set lock poisoned".to_string())?;
    live.get(&handle)
        .cloned()
        .ok_or_else(|| "unknown handle".to_string())
}

fn ok_envelope(data: Value) -> String {
    json!({ "ok": true, "data": data }).to_string()
}

fn err_envelope(err: &EgmcError) -> String {
    json!({ "ok": false, "error": err.to_json() }).to_string()
}

fn err_msg(code: &'static str, message: impl Into<String>) -> String {
    err_envelope(&EgmcError::new(code, message))
}

fn jstring_or_null(env: &mut JNIEnv, value: &str) -> jstring {
    match env.new_string(value) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn read_jstring(env: &mut JNIEnv, value: &JString) -> Result<String, String> {
    env.get_string(value)
        .map(String::from)
        .map_err(|e| format!("读取 JVM 字符串失败: {e}"))
}

fn with_handle<F>(handle: jlong, f: F) -> String
where
    F: FnOnce(&Arc<Instance>) -> Result<Value, EgmcError>,
{
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let inst = inst_from_handle(handle).map_err(|m| EgmcError::new("internal", m))?;
        f(&inst)
    }));
    match outcome {
        Ok(Ok(data)) => ok_envelope(data),
        Ok(Err(err)) => err_envelope(&err),
        Err(_) => err_msg("internal", "native panic captured at JNI boundary"),
    }
}

fn lock_inner<'a>(
    inst: &'a Arc<Instance>,
) -> Result<std::sync::MutexGuard<'a, InstanceInner>, EgmcError> {
    inst.inner
        .lock()
        .map_err(|_| EgmcError::internal("instance lock poisoned"))
}

fn with_client<F>(inst: &Arc<Instance>, f: F) -> Result<Value, EgmcError>
where
    F: FnOnce(Arc<EgmcClient>, &tokio::runtime::Runtime) -> Result<Value, EgmcError>,
{
    // Clone the client handle under the lock, then release it before any blocking network call
    // so read-only getters are never blocked behind an in-flight request.
    let client = {
        let inner = lock_inner(inst)?;
        inner
            .client
            .as_ref()
            .cloned()
            .ok_or_else(|| EgmcError::not_connected("客户端尚未 connect（或已 close）"))?
    };
    f(client, &inst.runtime)
}

fn server_info_json(client: &EgmcClient) -> Value {
    match client.server_info() {
        None => Value::Null,
        Some(info) => json!({
            "name": info.name,
            "version": info.version,
            "title": info.title,
            "protocolVersion": info.protocol_version,
            "instructions": info.instructions,
            "raw": info.raw,
        }),
    }
}

// ---------------------------------------------------------------------------
// JNI exports
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeNew(
    mut env: JNIEnv,
    _class: JClass,
    config_json: JString,
) -> jstring {
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Value, EgmcError> {
        let raw = read_jstring(&mut env, &config_json).map_err(EgmcError::config)?;
        let config = EgmcClientConfig::from_json_str(&raw)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| EgmcError::internal(format!("创建 tokio runtime 失败: {e}")))?;
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
        let inst = Arc::new(Instance {
            runtime,
            inner: Mutex::new(InstanceInner {
                config: Some(config),
                client: None,
            }),
        });
        let mut live = LIVE
            .lock()
            .map_err(|_| EgmcError::internal("live-set lock poisoned"))?;
        live.insert(handle, inst);
        Ok(json!({ "handle": handle }))
    }));
    let text = match outcome {
        Ok(Ok(v)) => ok_envelope(v),
        Ok(Err(e)) => err_envelope(&e),
        Err(_) => err_msg("internal", "native panic captured at JNI boundary"),
    };
    jstring_or_null(&mut env, &text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeConnect(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let text = with_handle(handle, |inst| {
        let config = {
            let inner = lock_inner(inst)?;
            if let Some(client) = inner.client.as_ref()
                && client.is_connected()
            {
                return Ok(Value::Null); // idempotent
            }
            inner
                .config
                .clone()
                .ok_or_else(|| EgmcError::internal("实例缺少配置"))?
        };
        let client = inst.runtime.block_on(EgmcClient::connect(config))?;
        let mut inner = lock_inner(inst)?;
        if inner.client.is_some() {
            drop(inner);
            let _ = inst.runtime.block_on(client.close());
            return Ok(Value::Null);
        }
        inner.client = Some(Arc::new(client));
        Ok(Value::Null)
    });
    jstring_or_null(&mut env, &text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeClose(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let text = with_handle(handle, |inst| {
        let client = {
            let mut inner = lock_inner(inst)?;
            inner.client.take()
        };
        let Some(client) = client else {
            return Ok(Value::Null);
        };
        let result = inst.runtime.block_on(client.close());
        match result {
            Ok(()) => Ok(Value::Null),
            Err(e) => Err(e),
        }
    });
    jstring_or_null(&mut env, &text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeDestroy(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let inst = match LIVE.lock() {
            Ok(mut live) => live.remove(&handle),
            Err(_) => None,
        };
        if let Some(inst) = inst {
            let client = inst.inner.lock().ok().and_then(|mut g| g.client.take());
            if let Some(client) = client {
                let _ = inst.runtime.block_on(client.close());
            }
        }
    }));
    let _ = &mut env;
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeIsConnected(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jboolean {
    let connected = catch_unwind(AssertUnwindSafe(|| {
        let inst = inst_from_handle(handle).ok()?;
        let inner = inst.inner.lock().ok()?;
        let c = inner
            .client
            .as_ref()
            .map(|c| c.is_connected())
            .unwrap_or(false);
        Some(c)
    }))
    .ok()
    .flatten()
    .unwrap_or(false);
    if connected { 1 } else { 0 }
}

macro_rules! simple_string_getter {
    ($fn_name:ident, $body:expr) => {
        #[unsafe(no_mangle)]
        pub extern "system" fn $fn_name(mut env: JNIEnv, _class: JClass, handle: jlong) -> jstring {
            let text = with_handle(handle, |inst| $body(inst));
            jstring_or_null(&mut env, &text)
        }
    };
}

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeServerInfo,
    |inst| { with_client(inst, |client, _rt| Ok(server_info_json(&client))) }
);

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeCapabilities,
    |inst| {
        with_client(inst, |client, _rt| {
            Ok(client.capabilities().map(|c| c.raw).unwrap_or(Value::Null))
        })
    }
);

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeSessionId,
    |inst| {
        with_client(inst, |client, _rt| {
            Ok(client
                .session_id()
                .map(Value::String)
                .unwrap_or(Value::Null))
        })
    }
);

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeListTools,
    |inst| {
        with_client(inst, |client, rt| {
            let tools = rt.block_on(client.list_tools())?;
            Ok(Value::Array(tools.into_iter().map(|t| t.raw).collect()))
        })
    }
);

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeListResources,
    |inst| {
        with_client(inst, |client, rt| {
            let items = rt.block_on(client.list_resources())?;
            Ok(Value::Array(items.into_iter().map(|r| r.raw).collect()))
        })
    }
);

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeListResourceTemplates,
    |inst| {
        with_client(inst, |client, rt| {
            let items = rt.block_on(client.list_resource_templates())?;
            Ok(Value::Array(items.into_iter().map(|t| t.raw).collect()))
        })
    }
);

simple_string_getter!(
    Java_com_elegantgeek_egmc_EgmcNative_nativeListPrompts,
    |inst| {
        with_client(inst, |client, rt| {
            let items = rt.block_on(client.list_prompts())?;
            Ok(Value::Array(items.into_iter().map(|p| p.raw).collect()))
        })
    }
);

simple_string_getter!(Java_com_elegantgeek_egmc_EgmcNative_nativePing, |inst| {
    with_client(inst, |client, rt| {
        rt.block_on(client.ping())?;
        Ok(Value::Null)
    })
});

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeCallTool(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    name: JString,
    arguments_json: JString,
) -> jstring {
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Value, EgmcError> {
        let name = read_jstring(&mut env, &name).map_err(EgmcError::invalid_argument)?;
        let args = if arguments_json.is_null() {
            Value::Null
        } else {
            let raw =
                read_jstring(&mut env, &arguments_json).map_err(EgmcError::invalid_argument)?;
            if raw.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&raw).map_err(|e| {
                    EgmcError::invalid_argument(format!("arguments 不是合法 JSON: {e}"))
                })?
            }
        };
        let inst = inst_from_handle(handle).map_err(|m| EgmcError::new("internal", m))?;
        with_client(&inst, move |client, rt| {
            let result = rt.block_on(client.call_tool(&name, args))?;
            Ok(result.raw)
        })
    }));
    let text = match outcome {
        Ok(Ok(v)) => ok_envelope(v),
        Ok(Err(e)) => err_envelope(&e),
        Err(_) => err_msg("internal", "native panic captured at JNI boundary"),
    };
    jstring_or_null(&mut env, &text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeReadResource(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    uri: JString,
) -> jstring {
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Value, EgmcError> {
        let uri = read_jstring(&mut env, &uri).map_err(EgmcError::invalid_argument)?;
        let inst = inst_from_handle(handle).map_err(|m| EgmcError::new("internal", m))?;
        with_client(&inst, |client, rt| {
            let result = rt.block_on(client.read_resource(&uri))?;
            Ok(result.raw)
        })
    }));
    let text = match outcome {
        Ok(Ok(v)) => ok_envelope(v),
        Ok(Err(e)) => err_envelope(&e),
        Err(_) => err_msg("internal", "native panic captured at JNI boundary"),
    };
    jstring_or_null(&mut env, &text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeGetPrompt(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    name: JString,
    arguments_json: JString,
) -> jstring {
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Value, EgmcError> {
        let name = read_jstring(&mut env, &name).map_err(EgmcError::invalid_argument)?;
        let args = if arguments_json.is_null() {
            Value::Null
        } else {
            let raw =
                read_jstring(&mut env, &arguments_json).map_err(EgmcError::invalid_argument)?;
            if raw.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&raw).map_err(|e| {
                    EgmcError::invalid_argument(format!("arguments 不是合法 JSON: {e}"))
                })?
            }
        };
        let inst = inst_from_handle(handle).map_err(|m| EgmcError::new("internal", m))?;
        with_client(&inst, |client, rt| {
            let result = rt.block_on(client.get_prompt(&name, args))?;
            Ok(result.raw)
        })
    }));
    let text = match outcome {
        Ok(Ok(v)) => ok_envelope(v),
        Ok(Err(e)) => err_envelope(&e),
        Err(_) => err_msg("internal", "native panic captured at JNI boundary"),
    };
    jstring_or_null(&mut env, &text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_elegantgeek_egmc_EgmcNative_nativeCallRaw(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    method: JString,
    params_json: JString,
) -> jstring {
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Value, EgmcError> {
        let method = read_jstring(&mut env, &method).map_err(EgmcError::invalid_argument)?;
        let params = if params_json.is_null() {
            Value::Null
        } else {
            let raw = read_jstring(&mut env, &params_json).map_err(EgmcError::invalid_argument)?;
            if raw.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&raw).map_err(|e| {
                    EgmcError::invalid_argument(format!("params 不是合法 JSON: {e}"))
                })?
            }
        };
        let inst = inst_from_handle(handle).map_err(|m| EgmcError::new("internal", m))?;
        with_client(&inst, |client, rt| {
            rt.block_on(client.call_raw(&method, params))
        })
    }));
    let text = match outcome {
        Ok(Ok(v)) => ok_envelope(v),
        Ok(Err(e)) => err_envelope(&e),
        Err(_) => err_msg("internal", "native panic captured at JNI boundary"),
    };
    jstring_or_null(&mut env, &text)
}
