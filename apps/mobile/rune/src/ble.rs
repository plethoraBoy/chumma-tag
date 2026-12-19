//! Bridge to the Android BLE host.
//!
//! The Kotlin `BleBridge` scans for anonymous rotating tokens and advertises
//! ours; encounters land in a queue drained from the UI poll. Everything is a
//! no-op on desktop builds, so the app compiles and tests everywhere.

use std::collections::VecDeque;
use std::sync::Mutex;

static ENCOUNTERS: Mutex<VecDeque<(String, i32)>> = Mutex::new(VecDeque::new());
static ADVERTISE_TOKEN: Mutex<Option<String>> = Mutex::new(None);

/// Tokens observed by the BLE scanner since the last drain.
pub fn drain_encounters() -> Vec<(String, i32)> {
    let mut queue = ENCOUNTERS.lock().expect("ble queue poisoned");
    queue.drain(..).collect()
}

/// The token the host should advertise, or None when discovery is stopped.
pub fn set_advertise_token(token: Option<String>) {
    *ADVERTISE_TOKEN.lock().expect("ble token poisoned") = token;
}

pub fn advertise_token() -> Option<String> {
    ADVERTISE_TOKEN.lock().expect("ble token poisoned").clone()
}

#[cfg(target_os = "android")]
mod jni_bridge {
    //! JNI entry points called by `dev.chummatag.app.BleBridge`. The safety
    //! boundary is the JNI ABI itself: the runtime passes valid references.
    #![allow(unsafe_code)]

    use jni::objects::{JClass, JString};
    use jni::sys::{jint, jstring};
    use jni::JNIEnv;

    use super::{advertise_token, ENCOUNTERS};

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_chummatag_app_BleBridge_nativeOnEncounter(
        mut env: JNIEnv,
        _class: JClass,
        token: JString,
        rssi: jint,
    ) {
        let Ok(token) = env.get_string(&token) else {
            return;
        };
        let token: String = token.into();
        if !token.is_empty() && token.len() <= 128 {
            ENCOUNTERS
                .lock()
                .expect("ble queue poisoned")
                .push_back((token, rssi as i32));
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_chummatag_app_BleBridge_nativeAdvertiseToken<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass,
    ) -> jstring {
        let token: String = advertise_token().unwrap_or_default();
        match env.new_string(token) {
            Ok(value) => value.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }
}
