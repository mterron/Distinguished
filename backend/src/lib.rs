//! C interface used by the SwiftUI application. The TUI uses the Rust modules directly.
//!
//! Ownership contract:
//! * Every `*mut c_char` returned by this library is a JSON document allocated here.
//!   The caller must release it exactly once with `dl_free`.
//! * A failed call returns `{"error": "<message>"}`; no function returns null.
//! * String arguments are borrowed for the duration of the call only.

pub mod attribute_decode;
pub mod entry;
pub mod ldap;
pub mod profiles;
pub mod schema;

use serde_json::{Map, Value, json};
use std::{
    any::Any,
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
};

/// # Safety
/// `ptr` must be null or point to a NUL-terminated string valid for the duration of the call.
unsafe fn arg(ptr: *const c_char) -> Result<String, String> {
    if ptr.is_null() {
        return Err("Null argument".into());
    }
    // SAFETY: guaranteed by the caller as documented above.
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| "Invalid UTF-8 argument".into())
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic")
}

fn into_c(value: Value) -> *mut c_char {
    CString::new(value.to_string())
        .unwrap_or_else(|_| c"{\"error\":\"Invalid backend response\"}".to_owned())
        .into_raw()
}

fn respond(work: impl FnOnce() -> Result<Value, String>) -> *mut c_char {
    into_c(match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => json!({"error": error}),
        Err(payload) => {
            json!({"error": format!("Backend panic: {}", panic_message(payload.as_ref()))})
        }
    })
}

fn entries_json(entries: &[entry::Entry]) -> Value {
    Value::Array(entries.iter().map(entry::Entry::to_json).collect())
}

fn page_json(page: ldap::Page) -> Value {
    json!({"entries": entries_json(&page.entries), "session": page.session, "hasMore": page.more, "truncated": page.truncated})
}

/// # Safety
/// The three pointers must satisfy the contract of [`arg`].
unsafe fn credentials(
    server: *const c_char,
    user: *const c_char,
    password: *const c_char,
) -> Result<ldap::Credentials, String> {
    // SAFETY: forwarded from the caller's contract.
    unsafe {
        Ok(ldap::Credentials {
            server: arg(server)?,
            username: arg(user)?,
            password: arg(password)?,
        })
    }
}

/// # Safety
/// All string pointers must satisfy the contract of [`arg`]. Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_query(
    server: *const c_char,
    user: *const c_char,
    password: *const c_char,
    base: *const c_char,
    filter: *const c_char,
    scope: i32,
    page_size: i32,
    max_entries: i32,
) -> *mut c_char {
    respond(|| {
        // SAFETY: forwarded from the caller's contract.
        let (credentials, base, filter) = unsafe {
            (
                credentials(server, user, password)?,
                arg(base)?,
                arg(filter)?,
            )
        };
        let result = ldap::query(&credentials, &base, scope, &filter, page_size, max_entries)?;
        Ok(json!({"entries": entries_json(&result.entries), "truncated": result.truncated}))
    })
}

/// # Safety
/// All string pointers must satisfy the contract of [`arg`]. Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_read_entry(
    server: *const c_char,
    user: *const c_char,
    password: *const c_char,
    dn: *const c_char,
) -> *mut c_char {
    respond(|| {
        // SAFETY: forwarded from the caller's contract.
        let (credentials, dn) = unsafe { (credentials(server, user, password)?, arg(dn)?) };
        Ok(ldap::read_entry(&credentials, &dn)?.to_json())
    })
}

/// # Safety
/// Both pointers must satisfy the contract of [`arg`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_disconnect(server: *const c_char, user: *const c_char) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: forwarded from the caller's contract.
        if let (Ok(server), Ok(user)) = unsafe { (arg(server), arg(user)) } {
            ldap::disconnect(&server, &user);
        }
    }));
}

/// # Safety
/// All string pointers must satisfy the contract of [`arg`]. Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_page_start(
    server: *const c_char,
    user: *const c_char,
    password: *const c_char,
    base: *const c_char,
    size: i32,
) -> *mut c_char {
    respond(|| {
        // SAFETY: forwarded from the caller's contract.
        let (credentials, base) = unsafe { (credentials(server, user, password)?, arg(base)?) };
        Ok(page_json(ldap::page_start(&credentials, &base, size)?))
    })
}

/// Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub extern "C" fn dl_page_next(session: u64) -> *mut c_char {
    respond(|| Ok(page_json(ldap::page_next(session)?)))
}

#[unsafe(no_mangle)]
pub extern "C" fn dl_page_close(session: u64) {
    let _ = catch_unwind(|| ldap::page_close(session));
}

/// # Safety
/// Both pointers must satisfy the contract of [`arg`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_set_tls_exception(
    server: *const c_char,
    user: *const c_char,
    enabled: bool,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: forwarded from the caller's contract.
        if let (Ok(server), Ok(user)) = unsafe { (arg(server), arg(user)) } {
            ldap::set_tls_exception(&server, &user, enabled);
        }
    }));
}

/// # Safety
/// `name` and `value` must satisfy the contract of [`arg`]; `syntax` may be null.
/// Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_decode_attribute(
    name: *const c_char,
    value: *const c_char,
    syntax: *const c_char,
) -> *mut c_char {
    respond(|| {
        // SAFETY: forwarded from the caller's contract.
        let (name, value) = unsafe { (arg(name)?, arg(value)?) };
        let oid = if syntax.is_null() {
            None
        } else {
            Some(unsafe { arg(syntax)? })
        };
        Ok(attribute_decode::decode(&name, &value, oid.as_deref()))
    })
}

/// # Safety
/// All string pointers must satisfy the contract of [`arg`]. Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_load_schema(
    server: *const c_char,
    user: *const c_char,
    password: *const c_char,
) -> *mut c_char {
    respond(|| {
        // SAFETY: forwarded from the caller's contract.
        let credentials = unsafe { credentials(server, user, password)? };
        let attributes: Map<String, Value> = ldap::load_schema(&credentials)?.into_iter()
            .map(|(name, syntax)| (name, json!({"oid": syntax.oid, "omSyntax": syntax.om_syntax, "singleValued": syntax.single_valued})))
            .collect();
        Ok(json!({"attributes": attributes}))
    })
}

/// Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub extern "C" fn dl_profiles_load() -> *mut c_char {
    respond(|| {
        Ok(
            json!({"profiles": profiles::load()?.iter().map(profiles::Profile::to_json).collect::<Vec<_>>()}),
        )
    })
}

/// # Safety
/// `json` must satisfy the contract of [`arg`] and contain a JSON array of profiles.
/// Free the result with `dl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_profiles_save(json: *const c_char) -> *mut c_char {
    respond(|| {
        // SAFETY: forwarded from the caller's contract.
        let text = unsafe { arg(json)? };
        let rows: Vec<Value> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let parsed: Vec<profiles::Profile> = rows
            .iter()
            .map(|row| {
                let field = |key: &str| {
                    row.get(key)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .ok_or(format!("Profile is missing {key}"))
                };
                Ok(profiles::Profile {
                    id: field("id")?,
                    name: field("name")?,
                    server: field("server")?,
                    username: field("username")?,
                    page_size: row
                        .get("pageSize")
                        .and_then(Value::as_i64)
                        .map(|v| v.clamp(1, 1000) as i32),
                })
            })
            .collect::<Result<_, String>>()?;
        profiles::save(&parsed)?;
        Ok(json!({}))
    })
}

/// # Safety
/// `ptr` must be null or a pointer returned by this library that has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dl_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: the pointer came from CString::into_raw in `into_c`, per the caller's contract.
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(ptr: *mut c_char) -> Value {
        assert!(!ptr.is_null());
        let value = serde_json::from_slice(unsafe { CStr::from_ptr(ptr) }.to_bytes()).unwrap();
        unsafe { dl_free(ptr) };
        value
    }

    #[test]
    fn null_arguments_return_errors_instead_of_crashing() {
        let response = read(unsafe {
            dl_query(
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                1,
                0,
            )
        });
        assert_eq!(response["error"], "Null argument");
        let response = read(unsafe {
            dl_decode_attribute(std::ptr::null(), std::ptr::null(), std::ptr::null())
        });
        assert_eq!(response["error"], "Null argument");
        let response = read(unsafe { dl_profiles_save(std::ptr::null()) });
        assert_eq!(response["error"], "Null argument");
        let response =
            read(unsafe { dl_load_schema(std::ptr::null(), std::ptr::null(), std::ptr::null()) });
        assert_eq!(response["error"], "Null argument");
        let response = read(unsafe {
            dl_read_entry(
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            )
        });
        assert_eq!(response["error"], "Null argument");
        unsafe { dl_disconnect(std::ptr::null(), std::ptr::null()) };
        unsafe { dl_set_tls_exception(std::ptr::null(), std::ptr::null(), true) };
    }

    #[test]
    fn decode_round_trips_through_c_strings() {
        let response = read(unsafe {
            dl_decode_attribute(c"flag".as_ptr(), c"TRUE".as_ptr(), c"2.5.5.8".as_ptr())
        });
        assert_eq!(response["summary"], "Yes");
        assert_eq!(response["raw"], "TRUE");
    }

    #[test]
    fn non_ldaps_url_is_rejected_through_the_c_interface() {
        let response = read(unsafe {
            dl_page_start(
                c"ldap://dc".as_ptr(),
                c"u".as_ptr(),
                c"p".as_ptr(),
                c"DC=x".as_ptr(),
                10,
            )
        });
        assert!(response["error"].as_str().unwrap().contains("ldaps://"));
    }

    #[test]
    fn unknown_paging_session_and_free_null_are_safe() {
        assert_eq!(
            read(dl_page_next(42_424_242))["error"],
            "Paging session expired"
        );
        dl_page_close(42_424_242);
        unsafe { dl_free(std::ptr::null_mut()) };
    }

    #[test]
    fn malformed_profile_json_is_rejected() {
        assert!(
            read(unsafe { dl_profiles_save(c"[{\"name\":\"x\"}]".as_ptr()) })["error"]
                .as_str()
                .unwrap()
                .contains("id")
        );
        assert!(read(unsafe { dl_profiles_save(c"not json".as_ptr()) })["error"].is_string());
    }
}
