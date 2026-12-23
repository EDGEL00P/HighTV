//! The JNI bridge to the NativeActivity.
//!
//! Slint's Android backend runs the app inside `android_main`, which hands us
//! the android-activity `AndroidApp` handle. Before `slint::android::init`
//! consumes it we take the JavaVM and the Activity object, keep a global ref,
//! and from then on call Android APIs straight from Rust: package queries and
//! app launches are fat, rare calls, so they cross the bridge; nothing per
//! frame ever does.
//!
//! Every call here is best-effort: a launcher that cannot list apps must still
//! show its UI, so failures are logged and answered with an empty result.

use std::ffi::c_void;
use std::sync::OnceLock;

use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::sys::jobject;
use jni::{jni_sig, jni_str, Env, JavaVM};

struct Bridge {
    vm: JavaVM,
    activity: Global<JObject<'static>>,
}

/// Upper bound on a single asset read (the CA bundle is ~190 KB, the license
/// texts ~40 KB; this guards against an APK asset running the loop wild).
const MAX_ASSET_BYTES: usize = 32 * 1024 * 1024;

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// Attach the current thread for one JNI operation and clear any pending Java
/// exception on failure so subsequent bridge calls start from a clean JVM state.
fn jni_call<T>(
    vm: &JavaVM,
    op: impl for<'local> FnOnce(&mut Env<'local>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    vm.attach_current_thread(|env| {
        let result = op(env);
        // Void JNI calls (close(), addFlags(), setBounds(), ...) return Ok
        // even when the Java method threw; a pending exception left behind
        // poisons the next bridge call on this thread, and ART can abort a
        // thread that detaches with one pending. Always drain it; if the op
        // itself reported Ok, surface the swallowed failure as Err so
        // callers log it like every other bridge failure.
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
            if result.is_ok() {
                return Err(jni::errors::Error::JavaException);
            }
        }
        result
    })
}

/// Keep the VM and Activity for the process lifetime. Called on the
/// `android_main` thread, which is the one the Activity object belongs to.
pub fn init(vm: *mut c_void, activity: *mut c_void) {
    // jni 0.22 from_raw is infallible (singleton JavaVM).
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    let result = vm.attach_current_thread(|env| {
        let obj = unsafe { JObject::from_raw(env, activity as jobject) };
        env.new_global_ref(obj)
    });
    match result {
        Ok(activity) => {
            let _ = BRIDGE.set(Bridge { vm, activity });
        }
        Err(error) => log::warn!("jni: cannot hold the activity: {error}"),
    }
}

/// Installed apps that declare a Leanback (TV) launcher entry, as
/// (package, label) sorted by label. `Err` when the bridge is unavailable or
/// the query itself fails, so the UI can tell an error from an empty TV.
pub fn launcher_apps() -> Result<Vec<(String, String)>, String> {
    let bridge = BRIDGE.get().ok_or("the JNI bridge is unavailable")?;
    query_launcher_apps(bridge).map_err(|error| error.to_string())
}

fn query_launcher_apps(bridge: &Bridge) -> jni::errors::Result<Vec<(String, String)>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        // The walk holds ~10 local refs per listed app; app-dense TVs would
        // blow the per-thread table (ART aborts past 8192), so everything
        // runs inside one scoped frame. The returned strings are owned.
        env.with_local_frame(64, |env| query_apps_in_frame(env, activity))
    })
}

/// The PackageManager walk itself; only ever called inside a local frame.
fn query_apps_in_frame(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
) -> jni::errors::Result<Vec<(String, String)>> {
    {
        let manager = env.call_method(
            activity,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?;
        let manager = manager.l()?;

        let main = JObject::from(env.new_string("android.intent.action.MAIN")?);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&main)],
        )?;
        let leanback = JObject::from(
            env.new_string("android.intent.category.LEANBACK_LAUNCHER")?,
        );
        env.call_method(
            &intent,
            jni_str!("addCategory"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&leanback)],
        )?;

        let list = env.call_method(
            &manager,
            jni_str!("queryIntentActivities"),
            jni_sig!("(Landroid/content/Intent;I)Ljava/util/List;"),
            &[JValue::Object(&intent), JValue::Int(0)],
        )?;
        let list = list.l()?;
        let size = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;

        let mut apps = Vec::with_capacity(size as usize);
        for index in 0..size {
            let info = env.call_method(
                &list,
                jni_str!("get"),
                jni_sig!("(I)Ljava/lang/Object;"),
                &[JValue::Int(index)],
            )?;
            let info = info.l()?;
            let activity_info = env.get_field(
                &info,
                jni_str!("activityInfo"),
                jni_sig!("Landroid/content/pm/ActivityInfo;"),
            )?;
            let activity_info = activity_info.l()?;
            let package = env.get_field(
                &activity_info,
                jni_str!("packageName"),
                jni_sig!("Ljava/lang/String;"),
            )?;
            let package = JString::cast_local(env, package.l()?)?;
            let package = package.try_to_string(env)?;
            // ResolveInfo.loadLabel is what the TV's own launcher shows.
            let label = env.call_method(
                &info,
                jni_str!("loadLabel"),
                jni_sig!("(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;"),
                &[JValue::Object(&manager)],
            )?;
            let label = label.l()?;
            let label = env.call_method(
                &label,
                jni_str!("toString"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?;
            let label = JString::cast_local(env, label.l()?)?;
            let label = label.try_to_string(env)?;
            apps.push((package, label));
        }
        apps.sort();
        apps.dedup();
        apps.sort_by_key(|(_, label)| label.to_lowercase());
        Ok(apps)
    }
}

/// A string extra from the Activity's launch intent, e.g.
/// `am start ... --es index-url http://host/list.m3u`. `None` when absent.
/// Read at startup only: a warm relaunch (`am start` on the existing task)
/// brings the task forward without delivering new extras — `getIntent()`
/// still returns the original — so config extras need a cold start
/// (`adb shell am force-stop dev.hightv.tv` first).
pub fn intent_extra(key: &str) -> Option<String> {
    let bridge = BRIDGE.get()?;
    match try_intent_extra(bridge, key) {
        Ok(value) => value,
        Err(error) => {
            log::warn!("jni: intent extra {key} failed: {error}");
            None
        }
    }
}

fn try_intent_extra(bridge: &Bridge, key: &str) -> jni::errors::Result<Option<String>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let intent = env
            .call_method(
                activity,
                jni_str!("getIntent"),
                jni_sig!("()Landroid/content/Intent;"),
                &[],
            )?
            .l()?;
        if intent.is_null() {
            return Ok(None);
        }
        let key = JObject::from(env.new_string(key)?);
        let value = env
            .call_method(
                &intent,
                jni_str!("getStringExtra"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&key)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        let value = JString::cast_local(env, value)?;
        Ok(Some(value.try_to_string(env)?))
    })
}

/// The app's private files directory (writable, owned by this app).
pub fn files_dir() -> Option<String> {
    let bridge = BRIDGE.get()?;
    match try_files_dir(bridge) {
        Ok(path) => Some(path),
        Err(error) => {
            log::warn!("jni: files dir failed: {error}");
            None
        }
    }
}

fn try_files_dir(bridge: &Bridge) -> jni::errors::Result<String> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let dir = env
            .call_method(
                activity,
                jni_str!("getFilesDir"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let path = JString::cast_local(env, path)?;
        path.try_to_string(env)
    })
}

/// The app's external files directory (`getExternalFilesDir(null)`), which
/// the user can reach over USB or adb. `None` without shared storage.
pub fn external_files_dir() -> Option<String> {
    let bridge = BRIDGE.get()?;
    match try_external_files_dir(bridge) {
        Ok(path) => path,
        Err(error) => {
            log::warn!("jni: external files dir failed: {error}");
            None
        }
    }
}

fn try_external_files_dir(bridge: &Bridge) -> jni::errors::Result<Option<String>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let dir = env
            .call_method(
                activity,
                jni_str!("getExternalFilesDir"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                &[JValue::Object(&JObject::null())],
            )?
            .l()?;
        if dir.is_null() {
            return Ok(None);
        }
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let path = JString::cast_local(env, path)?;
        path.try_to_string(env).map(Some)
    })
}

/// Resolve an app class through the Activity's ClassLoader. `FindClass` on a
/// native-attached thread only sees the bootstrap loader, so app classes
/// (`dev.hightv.tv.PlaybackService`) must be loaded from the app's loader.
fn app_class<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'_>,
    name: &str,
) -> jni::errors::Result<JClass<'local>> {
    // Context.getClassLoader() is the app's PathClassLoader; the Activity
    // instance's own class is the framework NativeActivity (boot loader), so
    // `activity.getClass().getClassLoader()` would be the bootstrap loader.
    let loader = env
        .call_method(
            activity,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    let class_name = JObject::from(env.new_string(name)?);
    let class = env
        .call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&class_name)],
        )?
        .l()?;
    env.cast_local::<JClass>(class)
}

/// Push title + play state to the framework MediaSession service, which owns
/// the Now Playing notification. Best-effort: `false` when the bridge or the
/// service call fails (logged, never fatal to playback).
pub fn playback_update(title: &str, playing: bool) -> bool {
    let Some(bridge) = BRIDGE.get() else {
        return false;
    };
    match try_playback_update(bridge, title, playing) {
        Ok(()) => true,
        Err(error) => {
            log::warn!("jni: playback update failed: {error}");
            false
        }
    }
}

fn try_playback_update(bridge: &Bridge, title: &str, playing: bool) -> jni::errors::Result<()> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let class = app_class(env, activity, "dev.hightv.tv.PlaybackService")?;
        let title = JObject::from(env.new_string(title)?);
        env.call_static_method(
            &class,
            jni_str!("update"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;Z)V"),
            &[
                JValue::Object(activity),
                JValue::Object(&title),
                JValue::Bool(playing),
            ],
        )?;
        Ok(())
    })
}

/// Remove the Now Playing notification and release the MediaSession.
pub fn playback_stop() {
    let Some(bridge) = BRIDGE.get() else {
        return;
    };
    if let Err(error) = try_playback_stop(bridge) {
        log::warn!("jni: playback stop failed: {error}");
    }
}

fn try_playback_stop(bridge: &Bridge) -> jni::errors::Result<()> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let class = app_class(env, activity, "dev.hightv.tv.PlaybackService")?;
        env.call_static_method(
            &class,
            jni_str!("stop"),
            jni_sig!("(Landroid/content/Context;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    })
}

/// The device's UTC offset in seconds, from java.util.TimeZone.
pub fn utc_offset_seconds() -> i64 {
    let Some(bridge) = BRIDGE.get() else {
        return 0;
    };
    match try_utc_offset(bridge) {
        Ok(offset) => offset,
        Err(error) => {
            log::warn!("jni: utc offset failed: {error}");
            0
        }
    }
}

fn try_utc_offset(bridge: &Bridge) -> jni::errors::Result<i64> {
    jni_call(&bridge.vm, |env| {
        let zone = env
            .call_static_method(
                jni_str!("java/util/TimeZone"),
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/TimeZone;"),
                &[],
            )?
            .l()?;
        let millis = env
            .call_static_method(
                jni_str!("java/lang/System"),
                jni_str!("currentTimeMillis"),
                jni_sig!("()J"),
                &[],
            )?
            .j()?;
        // getOffset returns milliseconds east of UTC for that instant (DST aware).
        let offset = env
            .call_method(&zone, jni_str!("getOffset"), jni_sig!("(J)I"), &[
                JValue::Long(millis),
            ])?
            .i()?;
        Ok((offset / 1000) as i64)
    })
}

/// (usable, total) bytes of the volume holding the app's files dir.
pub fn storage_info() -> Option<(u64, u64)> {
    let bridge = BRIDGE.get()?;
    match try_storage_info(bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: storage info failed: {error}");
            None
        }
    }
}

fn try_storage_info(bridge: &Bridge) -> jni::errors::Result<(u64, u64)> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let dir = env
                .call_method(
                    activity,
                    jni_str!("getFilesDir"),
                    jni_sig!("()Ljava/io/File;"),
                    &[],
                )?
                .l()?;
            let free = env
                .call_method(&dir, jni_str!("getUsableSpace"), jni_sig!("()J"), &[])?
                .j()?;
            let total = env
                .call_method(&dir, jni_str!("getTotalSpace"), jni_sig!("()J"), &[])?
                .j()?;
            Ok((free.max(0) as u64, total.max(0) as u64))
        })
    })
}

/// (available, total) RAM in bytes (ActivityManager.MemoryInfo).
pub fn ram_info() -> Option<(u64, u64)> {
    let bridge = BRIDGE.get()?;
    match try_ram_info(bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: ram info failed: {error}");
            None
        }
    }
}

fn try_ram_info(bridge: &Bridge) -> jni::errors::Result<(u64, u64)> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let service = env.new_string("activity")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service)],
                )?
                .l()?;
            let info = env.new_object(
                jni_str!("android/app/ActivityManager$MemoryInfo"),
                jni_sig!("()V"),
                &[],
            )?;
            env.call_method(
                &manager,
                jni_str!("getMemoryInfo"),
                jni_sig!("(Landroid/app/ActivityManager$MemoryInfo;)V"),
                &[JValue::Object(&info)],
            )?;
            let free = env
                .get_field(&info, jni_str!("availMem"), jni_sig!("J"))?
                .j()?;
            let total = env
                .get_field(&info, jni_str!("totalMem"), jni_sig!("J"))?
                .j()?;
            Ok((free.max(0) as u64, total.max(0) as u64))
        })
    })
}

/// The device's Java heap budget in MB (ActivityManager.getMemoryClass).
/// `None` when the bridge or the call fails; callers keep their defaults.
/// Config uses this to scale the playlist/guide limits to the device.
pub fn memory_class_mb() -> Option<i32> {
    let bridge = BRIDGE.get()?;
    match try_memory_class(bridge) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: memory class failed: {error}");
            None
        }
    }
}

fn try_memory_class(bridge: &Bridge) -> jni::errors::Result<i32> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        // Hoisted: new_string borrows env mutably, so it cannot sit inside
        // the call_method argument list.
        let service = env.new_string("activity")?;
        let manager = env
            .call_method(
                activity,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&service)],
            )?
            .l()?;
        env.call_method(&manager, jni_str!("getMemoryClass"), jni_sig!("()I"), &[])?
            .i()
    })
}

/// Open the system Settings app through the standard ACTION_SETTINGS intent.
/// Works on every OEM build, unlike the `com.android.tv.settings` package
/// name (absent on Fire TV and some Google TV boxes). `false` on failure.
pub fn launch_system_settings() -> bool {
    start_settings("android.settings.SETTINGS")
}

/// Open Settings → Accessibility, where the takeover service is switched.
pub fn launch_accessibility_settings() -> bool {
    start_settings("android.settings.ACCESSIBILITY_SETTINGS")
}

fn start_settings(action: &str) -> bool {
    let Some(bridge) = BRIDGE.get() else {
        return false;
    };
    match try_start_settings(bridge, action) {
        Ok(started) => started,
        Err(error) => {
            log::warn!("jni: {action} failed: {error}");
            false
        }
    }
}

fn try_start_settings(bridge: &Bridge, action: &str) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let action = JObject::from(env.new_string(action)?);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&action)],
        )?;
        // Starting an activity from a NativeActivity context needs NEW_TASK.
        let flag = env
            .get_static_field(
                jni_str!("android/content/Intent"),
                jni_str!("FLAG_ACTIVITY_NEW_TASK"),
                jni_sig!("I"),
            )?
            .i()?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(flag)],
        )?;
        env.call_method(
            activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        Ok(true)
    })
}

/// Store one boolean in the `hightv_flags` SharedPreferences, which the
/// takeover service and boot receiver read.
pub fn set_flag(name: &str, value: bool) {
    let Some(bridge) = BRIDGE.get() else {
        return;
    };
    if let Err(error) = try_set_flag(bridge, name, value) {
        log::warn!("jni: flag {name} failed: {error}");
    }
}

fn try_set_flag(bridge: &Bridge, name: &str, value: bool) -> jni::errors::Result<()> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        env.with_local_frame(8, |env| {
            let file = JObject::from(env.new_string("hightv_flags")?);
            let prefs = env
                .call_method(
                    activity,
                    jni_str!("getSharedPreferences"),
                    jni_sig!("(Ljava/lang/String;I)Landroid/content/SharedPreferences;"),
                    // Context.MODE_PRIVATE
                    &[JValue::Object(&file), JValue::Int(0)],
                )?
                .l()?;
            let editor = env
                .call_method(
                    &prefs,
                    jni_str!("edit"),
                    jni_sig!("()Landroid/content/SharedPreferences$Editor;"),
                    &[],
                )?
                .l()?;
            let name = JObject::from(env.new_string(name)?);
            env.call_method(
                &editor,
                jni_str!("putBoolean"),
                jni_sig!("(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;"),
                &[JValue::Object(&name), JValue::Bool(value)],
            )?;
            env.call_method(&editor, jni_str!("apply"), jni_sig!("()V"), &[])?;
            Ok(())
        })
    })
}

/// Read a bundled asset (APK `assets/`) as a UTF-8 string. `None` when the
/// bridge or the read fails — callers fall back to their other sources.
pub fn read_asset(name: &str) -> Option<String> {
    let bridge = BRIDGE.get()?;
    match try_read_asset(bridge, name) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("jni: asset {name} read failed: {error}");
            None
        }
    }
}

fn try_read_asset(bridge: &Bridge, name: &str) -> jni::errors::Result<String> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let assets = env
            .call_method(
                activity,
                jni_str!("getAssets"),
                jni_sig!("()Landroid/content/res/AssetManager;"),
                &[],
            )?
            .l()?;
        let name_string = env.new_string(name)?;
        let stream = env
            .call_method(
                &assets,
                jni_str!("open"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/InputStream;"),
                &[JValue::Object(&name_string)],
            )?
            .l()?;
        // Read([B) returns -1 at EOF. Accumulate raw bytes and decode once
        // in Rust: decoding each chunk as UTF-8 corrupts a multi-byte
        // character that straddles a chunk boundary (Java's String ctor
        // silently replaces it), and per-chunk Strings churn the GC for no
        // gain. The total stays capped like every other download in the app.
        let size = env
            .call_method(&stream, jni_str!("available"), jni_sig!("()I"), &[])?
            .i()?;
        let buffer = env.new_byte_array(size.clamp(1, 64 * 1024) as usize)?;
        let mut bytes = Vec::new();
        loop {
            let read = env
                .call_method(
                    &stream,
                    jni_str!("read"),
                    jni_sig!("([B)I"),
                    &[JValue::Object(&buffer)],
                )?
                .i()?;
            if read <= 0 {
                break;
            }
            // read is > 0 here: <= 0 broke out of the loop above.
            let read = read as usize;
            if bytes.len() + read > MAX_ASSET_BYTES {
                log::warn!("jni: asset read exceeds the {MAX_ASSET_BYTES}-byte cap");
                return Err(jni::errors::Error::JavaException);
            }
            let mut chunk = vec![0 as jni::sys::jbyte; read];
            buffer.get_region(env, 0, &mut chunk)?;
            bytes.extend(chunk.into_iter().map(|byte| byte as u8));
        }
        // Close is best-effort: a throwing close() must not discard the
        // bytes already read (the wrapper drains the pending exception).
        let _ = env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[]);
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
}

/// The launcher icon for `package` as PNG bytes: PackageManager returns a
/// Drawable (adaptive on API 26+), which is drawn into a 128px ARGB bitmap
/// and compressed to PNG in Java. `None` when the bridge, the package, or
/// the draw/compress path fails (the UI keeps its text tile).
pub fn app_icon_png(package: &str) -> Option<Vec<u8>> {
    let bridge = BRIDGE.get()?;
    match try_app_icon(bridge, package) {
        Ok(value) => value,
        Err(error) => {
            log::warn!("jni: icon {package} failed: {error}");
            None
        }
    }
}

fn try_app_icon(bridge: &Bridge, package: &str) -> jni::errors::Result<Option<Vec<u8>>> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        // One icon allocates ~15 local references (bitmap, canvas, stream...);
        // the frame keeps the worker's local-ref table bounded across runs.
        env.with_local_frame(24, |env| {
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getPackageManager"),
                    jni_sig!("()Landroid/content/pm/PackageManager;"),
                    &[],
                )?
                .l()?;
            let package = env.new_string(package)?;
            let drawable = env
                .call_method(
                    &manager,
                    jni_str!("getApplicationIcon"),
                    jni_sig!("(Ljava/lang/String;)Landroid/graphics/drawable/Drawable;"),
                    &[JValue::Object(&package)],
                )?
                .l()?;
            // Bitmap.createBitmap(128, 128, ARGB_8888).
            let config = env
                .get_static_field(
                    jni_str!("android/graphics/Bitmap$Config"),
                    jni_str!("ARGB_8888"),
                    jni_sig!("Landroid/graphics/Bitmap$Config;"),
                )?
                .l()?;
            let bitmap = env
                .call_static_method(
                    jni_str!("android/graphics/Bitmap"),
                    jni_str!("createBitmap"),
                    jni_sig!("(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;"),
                    &[JValue::Int(128), JValue::Int(128), JValue::Object(&config)],
                )?
                .l()?;
            let canvas = env.new_object(
                jni_str!("android/graphics/Canvas"),
                jni_sig!("(Landroid/graphics/Bitmap;)V"),
                &[JValue::Object(&bitmap)],
            )?;
            // Adaptive icons draw their layers into whatever bounds are set.
            env.call_method(
                &drawable,
                jni_str!("setBounds"),
                jni_sig!("(IIII)V"),
                &[
                    JValue::Int(0),
                    JValue::Int(0),
                    JValue::Int(128),
                    JValue::Int(128),
                ],
            )?;
            env.call_method(
                &drawable,
                jni_str!("draw"),
                jni_sig!("(Landroid/graphics/Canvas;)V"),
                &[JValue::Object(&canvas)],
            )?;
            // Bitmap.compress(PNG, 90, ByteArrayOutputStream).
            let stream = env.new_object(
                jni_str!("java/io/ByteArrayOutputStream"),
                jni_sig!("()V"),
                &[],
            )?;
            let format = env
                .get_static_field(
                    jni_str!("android/graphics/Bitmap$CompressFormat"),
                    jni_str!("PNG"),
                    jni_sig!("Landroid/graphics/Bitmap$CompressFormat;"),
                )?
                .l()?;
            env.call_method(
                &bitmap,
                jni_str!("compress"),
                jni_sig!(
                    "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z"
                ),
                &[
                    JValue::Object(&format),
                    JValue::Int(90),
                    JValue::Object(&stream),
                ],
            )?;
            let bytes = env
                .call_method(&stream, jni_str!("toByteArray"), jni_sig!("()[B"), &[])?
                .l()?;
            let array = jni::objects::JByteArray::cast_local(env, bytes)?;
            Ok(Some(env.convert_byte_array(array)?))
        })
    })
}

/// Start an app by package name. `false` when it is not installed or has no
/// launcher intent; errors are logged, never thrown into the UI.
pub fn launch(package: &str) -> bool {
    let Some(bridge) = BRIDGE.get() else {
        return false;
    };
    match try_launch(bridge, package) {
        Ok(started) => started,
        Err(error) => {
            log::warn!("jni: launching {package} failed: {error}");
            false
        }
    }
}

fn try_launch(bridge: &Bridge, package: &str) -> jni::errors::Result<bool> {
    let activity = bridge.activity.as_obj();
    jni_call(&bridge.vm, |env| {
        let manager = env.call_method(
            activity,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?;
        let manager = manager.l()?;

        // Resolve the TV launcher intent for the package. getLaunchIntentForPackage
        // is the phone path and returns null for many TV-only apps (verified:
        // Android TV Settings has no phone launch intent).
        let main = JObject::from(env.new_string("android.intent.action.MAIN")?);
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&main)],
        )?;
        let leanback = JObject::from(
            env.new_string("android.intent.category.LEANBACK_LAUNCHER")?,
        );
        env.call_method(
            &intent,
            jni_str!("addCategory"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&leanback)],
        )?;
        let name = JObject::from(env.new_string(package)?);
        env.call_method(
            &intent,
            jni_str!("setPackage"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&name)],
        )?;

        let resolved = env.call_method(
            &manager,
            jni_str!("resolveActivity"),
            jni_sig!("(Landroid/content/Intent;I)Landroid/content/pm/ResolveInfo;"),
            &[JValue::Object(&intent), JValue::Int(0)],
        )?;
        let resolved = resolved.l()?;
        if resolved.is_null() {
            return Ok(false);
        }
        let info = env.get_field(
            &resolved,
            jni_str!("activityInfo"),
            jni_sig!("Landroid/content/pm/ActivityInfo;"),
        )?;
        let info = info.l()?;
        let package_name = env.get_field(
            &info,
            jni_str!("packageName"),
            jni_sig!("Ljava/lang/String;"),
        )?;
        let class_name = env.get_field(&info, jni_str!("name"), jni_sig!("Ljava/lang/String;"))?;
        let component = env.new_object(
            jni_str!("android/content/ComponentName"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Object(&package_name.l()?),
                JValue::Object(&class_name.l()?),
            ],
        )?;

        let launch = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        env.call_method(
            &launch,
            jni_str!("setComponent"),
            jni_sig!("(Landroid/content/ComponentName;)Landroid/content/Intent;"),
            &[JValue::Object(&component)],
        )?;
        env.call_method(
            activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&launch)],
        )?;
        Ok(true)
    })
}
