use std::ffi::c_char;

#[no_mangle]
pub extern "C" fn mg_plugin_api_version() -> u32 {
    1
}

/// The app opens this page in its own browser window; the DLL never sees credentials.
#[no_mangle]
pub extern "C" fn mg_login_url() -> *const c_char {
    c"https://www.moddb.com/members/login".as_ptr()
}
