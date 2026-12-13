//! Bridge to the Kotlin side (`Bunc.kt`): JSON strings both ways over JNI.
//! Kotlin -> Rust: `Bunc.fromAndroid(json)`. Rust -> Kotlin: `Bunc.toAndroid(json)` answers
//! `{"ok": ...}` or `{"err": "..."}`.

use jni::objects::{GlobalRef, JClass, JString, JValue};
use jni::{JNIEnv, JavaVM};
use serde_json::Value;
use std::sync::OnceLock;

/// Set by `Bunc`'s static init. Holding the class avoids FindClass, which can't see app classes
/// from native threads.
static BRIDGE: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

#[no_mangle]
pub extern "system" fn Java_com_buneco_bunconnect_Bunc_init(env: JNIEnv, class: JClass) {
    if let (Ok(vm), Ok(c)) = (env.get_java_vm(), env.new_global_ref(&class)) {
        let _ = BRIDGE.set((vm, c));
    }
}

#[no_mangle]
pub extern "system" fn Java_com_buneco_bunconnect_Bunc_fromAndroid(mut env: JNIEnv, _: JClass, json: JString) {
    let Ok(s) = env.get_string(&json).map(String::from) else { return };
    if let Ok(v) = serde_json::from_str(&s) {
        crate::features::from_android(v);
    }
}

pub fn call(v: &Value) -> Result<Value, String> {
    let (vm, class) = BRIDGE.get().ok_or("The Android side isn't ready yet")?;
    let mut env = vm.attach_current_thread_permanently().map_err(|e| e.to_string())?;
    let class: &JClass = class.as_obj().into();
    let out = (|| -> jni::errors::Result<String> {
        let arg = env.new_string(v.to_string())?;
        let sig = "(Ljava/lang/String;)Ljava/lang/String;";
        let r = env.call_static_method(class, "toAndroid", sig, &[JValue::Object(&arg)])?.l()?;
        Ok(env.get_string(&JString::from(r))?.into())
    })();
    let out = match out {
        Ok(s) => s,
        Err(e) => {
            let _ = env.exception_clear(); // toAndroid catches everything; this is belt and braces
            return Err(format!("Android call failed: {e}"));
        }
    };
    let mut r: Value = serde_json::from_str(&out).map_err(|e| e.to_string())?;
    match r["err"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(r["ok"].take()),
    }
}

/// The background service starts the core without any screen: after the phone restarts, or when
/// Android brings the service back after killing the app.
#[no_mangle]
pub extern "system" fn Java_com_buneco_bunconnect_Bunc_startCore(mut env: JNIEnv, _: JClass, data_dir: JString) {
    let Ok(dir) = env.get_string(&data_dir).map(String::from) else { return };
    if let Err(e) = crate::start_core(dir.into(), crate::ANDROID_DOWNLOADS.into()) {
        eprintln!("Bun Connect could not start: {e}");
    }
}
