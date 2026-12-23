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

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// Attach the current thread for one JNI operation and clear any pending Java
/// exception on failure so subsequent bridge calls start from a clean JVM state.
fn jni_call<T>(
    vm: &JavaVM,
    op: impl for<'local> FnOnce(&mut Env<'local>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    vm.attach_current_thread(|env| {
        let result = op(env);
        if result.is_err() && env.exception_check() {
            env.exception_describe();
            env.exception_clear();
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
    })
}

/// A string extra from the Activity's launch intent, e.g.
/// `am start ... --es index-url http://host/list.m3u`. `None` when absent.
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

/// The device's current UTC offset in seconds, from java.util.TimeZone.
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
