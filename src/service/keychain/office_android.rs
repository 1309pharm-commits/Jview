//! Only the office has a vault. Do not accidentally route webhook secrets into it.
use super::{Scope, SecretStoreError};
use jni::objects::{JObject, JString};
fn allowed(scope: Scope, account: &str) -> bool {
    !scope.shared_group
        && scope.service == "es.nico.degenview.office"
        && account == "access-client-secret-v1"
}
fn call(op: &str, payload: &str) -> Option<String> {
    let app = crate::paths::android_app()?;
    // SAFETY: the VM and global activity reference are owned by the live AndroidApp.
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        // SAFETY: AndroidApp holds the reference throughout this call.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let operation = env.new_string(op)?;
        let value = env.new_string(payload)?;
        let out = env
            .call_method(
                &activity,
                jni::jni_str!("officeSecret"),
                jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[jni::JValue::Object(&operation), jni::JValue::Object(&value)],
            )?
            .l()?;
        if out.is_null() {
            return Ok(None);
        }
        Ok(Some(JString::cast_local(env, out)?.try_to_string(env)?))
    })
    .ok()
    .flatten()
}
pub fn read(scope: Scope, account: &str) -> Option<String> {
    if !allowed(scope, account) {
        return None;
    }
    call("read", "").filter(|v| !v.is_empty())
}
pub fn exists(scope: Scope, account: &str) -> bool {
    read(scope, account).is_some()
}
fn failure() -> SecretStoreError {
    SecretStoreError("Android Keystore unavailable".into())
}
pub fn write(scope: Scope, account: &str, value: &str) -> Result<(), SecretStoreError> {
    if !allowed(scope, account) || value.is_empty() || call("write", value).as_deref() != Some("ok")
    {
        return Err(failure());
    }
    Ok(())
}
pub fn delete(scope: Scope, account: &str) -> Result<(), SecretStoreError> {
    if allowed(scope, account) && call("delete", "").as_deref() != Some("ok") {
        return Err(failure());
    }
    Ok(())
}
