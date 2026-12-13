//! Spanish when Windows' UI language is Spanish, English otherwise.

use std::sync::OnceLock;

pub fn spanish() -> bool {
    static ES: OnceLock<bool> = OnceLock::new();
    *ES.get_or_init(|| {
        let lang = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        lang & 0x3ff == 0x0a // LANG_SPANISH, any region
    })
}

pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    if spanish() {
        es
    } else {
        en
    }
}
