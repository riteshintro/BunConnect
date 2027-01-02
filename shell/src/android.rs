//! Bridge to the Kotlin app (`com.buneco.bunconnect.Bunc`): JSON strings both ways over JNI.
//! Kotlin -> Rust: `Bunc.invoke(id, cmd, args)` runs a command; its answer comes back as
//! `toAndroid({"op": "result", "id", "ok" | "err"})`. Core events come as
//! `toAndroid({"op": "event", "e": {...}})`. `Bunc.fromAndroid(json)` passes the share sheet,
//! notifications and tiles in. Rust -> Kotlin: `Bunc.toAndroid(json)` answers
//! `{"ok": ...}` or `{"err": "..."}`.

use bun_connect_core::{SendItem, Source};
use jni::objects::{GlobalRef, JClass, JString, JValue};
use jni::sys::jlong;
use jni::{JNIEnv, JavaVM};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Received files go to the shared Download folder (apps may create their own there).
const DOWNLOADS: &str = "/storage/emulated/0/Download/Bun Connect";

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

struct Phone;

impl crate::Host for Phone {
    fn emit(&self, v: Value) {
        let _ = call(&json!({"op": "event", "e": v}));
    }
}

/// The background service (or the first screen) starts the core; later calls do nothing.
#[no_mangle]
pub extern "system" fn Java_com_buneco_bunconnect_Bunc_startCore(mut env: JNIEnv, _: JClass, data_dir: JString) {
    let Ok(dir) = env.get_string(&data_dir).map(String::from) else { return };
    if let Err(e) = crate::start(dir.into(), DOWNLOADS.into(), Arc::new(Phone)) {
        eprintln!("Bun Connect could not start: {e}");
    }
}

/// Run a command (names and arguments as in api.ts); the answer comes back through toAndroid.
#[no_mangle]
pub extern "system" fn Java_com_buneco_bunconnect_Bunc_invoke(mut env: JNIEnv, _: JClass, id: jlong, cmd: JString, args: JString) {
    let (Ok(cmd), Ok(args)) = (env.get_string(&cmd).map(String::from), env.get_string(&args).map(String::from)) else { return };
    let args: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
    crate::runtime().spawn(async move {
        let r = crate::call(cmd, args).await;
        let v = match r {
            Ok(ok) => json!({"op": "result", "id": id, "ok": ok}),
            Err(err) => json!({"op": "result", "id": id, "err": err}),
        };
        // Off the runtime's threads: Kotlin may take a moment.
        let _ = tokio::task::spawn_blocking(move || call(&v)).await;
    });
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

/// Live video from a PC, straight to the screen that shows it (`Bunc.onVideo` only queues it).
pub fn video(peer: &str, d: &[u8]) {
    let Some((vm, class)) = BRIDGE.get() else { return };
    let Ok(mut env) = vm.attach_current_thread_permanently() else { return };
    let class: &JClass = class.as_obj().into();
    // This thread never returns to Java, so its local references go with this frame.
    let r = env.with_local_frame(4, |env| -> jni::errors::Result<()> {
        let (peer, d) = (env.new_string(peer)?, env.byte_array_from_slice(d)?);
        env.call_static_method(class, "onVideo", "(Ljava/lang/String;[B)V", &[JValue::Object(&peer), JValue::Object(&d)])?;
        Ok(())
    });
    if r.is_err() {
        let _ = env.exception_clear();
    }
}

/// Open an Android `content://` file (picker, share sheet, MediaStore) through Kotlin's
/// ContentResolver, which also knows its real name, even for cloud files. Works without a screen.
pub(crate) fn open_content_uri(uri: &str) -> Result<SendItem, String> {
    use std::os::fd::FromRawFd;
    let v = call(&json!({"op": "open_fd", "uri": uri})).map_err(|e| {
        if e.contains("no access") || e.contains("Permission") || e.contains("Security") {
            "Bun Connect can't read this file. Share it again from the app it's in.".to_string()
        } else {
            e
        }
    })?;
    let fd = v["fd"].as_i64().filter(|fd| *fd >= 0).ok_or("Can't open this file")? as i32;
    // SAFETY: Kotlin detached this descriptor for us; the File now owns and closes it.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let size = v["size"].as_u64().or_else(|| file.metadata().ok().map(|m| m.len())).unwrap_or(0);
    let name = v["name"].as_str().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| crate::name_from_uri(uri));
    Ok(SendItem { path: name, size, source: Source::File(file) })
}

/// While files move either way, keep the CPU awake and Wi-Fi out of power save (Kotlin `busy`).
/// Repeated every minute while busy: the locks let go by themselves 3 minutes after the last
/// call, in case an end is ever missed.
pub(crate) fn stay_awake(t: &bun_connect_core::TransferView) {
    use std::time::Instant;
    // (peer, job, incoming) of running transfers; when "on" was last sent (None = locks off).
    static BUSY: Mutex<(Vec<(String, u64, bool)>, Option<Instant>)> = Mutex::new((Vec::new(), None));
    let mut b = BUSY.lock().unwrap(); // held across the call so on/off can't arrive out of order
    let key = (t.peer.clone(), t.job, t.incoming);
    b.0.retain(|k| *k != key);
    if t.state == bun_connect_core::TState::Active {
        b.0.push(key);
    }
    let on = !b.0.is_empty();
    let due = match b.1 {
        None => on,
        Some(at) => !on || at.elapsed() >= Duration::from_secs(60),
    };
    if due {
        b.1 = on.then(Instant::now);
        let _ = call(&json!({"op": "busy", "on": on}));
    }
}
