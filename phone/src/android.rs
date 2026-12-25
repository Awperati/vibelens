//! The door between the Android app and the rest: start once, then ask.

use crate::{Local, PAGE, Reach};
use jni::objects::{JClass, JObject, JString};
use jni::{EnvUnowned, errors::ThrowRuntimeExAndDefault};
use std::path::Path;
use std::sync::OnceLock;

static LOCAL: OnceLock<Result<Local, String>> = OnceLock::new();

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_awperati_vibelens_Link_start<'a>(
    mut env: EnvUnowned<'a>,
    _: JClass<'a>,
    context: JObject<'a>,
    folder: JString<'a>,
) {
    env.with_env(|env| -> Result<(), jni::errors::Error> {
        let folder = folder.to_string();
        let vm = env.get_java_vm()?.get_raw();
        LOCAL.get_or_init(|| {
            let context = env.new_global_ref(&context).map_err(|e| e.to_string())?;
            // SAFETY: both pointers come from the running app, and the reference is never given back.
            unsafe { iroh::dns::install_android_jni_context(vm.cast(), context.as_raw().cast()) };
            std::mem::forget(context);
            Local::new(Path::new(&folder), Reach::Anywhere)
        });
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_awperati_vibelens_Link_ask<'a>(
    mut env: EnvUnowned<'a>,
    _: JClass<'a>,
    question: JString<'a>,
) -> JString<'a> {
    env.with_env(|env| {
        let answer = match LOCAL.get() {
            Some(Ok(l)) => l.ask(&question.to_string()),
            Some(Err(e)) => serde_json::json!({ "problem": "other", "why": e }).to_string(),
            None => serde_json::json!({ "problem": "other", "why": "not started" }).to_string(),
        };
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_awperati_vibelens_Link_page<'a>(
    mut env: EnvUnowned<'a>,
    _: JClass<'a>,
) -> JString<'a> {
    env.with_env(|env| JString::from_str(env, PAGE)).resolve::<ThrowRuntimeExAndDefault>()
}
