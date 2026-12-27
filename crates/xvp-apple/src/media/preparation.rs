//! The application can change each request of the reader, for example to sign it.
use super::Result;
use std::{
    collections::BTreeMap,
    ffi::{CString, c_char, c_void},
};
use url::Url;

const MAX_BYTES: usize = 64 * 1024;

/// What a request is for, by the names that Swift knows.
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Purpose {
    Manifest,
    Media,
}

#[derive(serde::Serialize)]
struct Question<'a> {
    url: &'a str,
    headers: &'a BTreeMap<String, String>,
    purpose: Purpose,
}

#[derive(serde::Deserialize)]
pub(super) struct Prepared {
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

/// The host answers in the buffer, and returns how much of it that took.
#[repr(C)]
pub struct Preparation {
    context: *mut c_void,
    prepare: Option<extern "C" fn(*mut c_void, *const c_char, *mut u8, i32) -> i32>,
    release: Option<extern "C" fn(*mut c_void)>,
}

// SAFETY: the context is one retained Swift Sendable object. The last owner releases it once.
#[allow(unsafe_code)]
unsafe impl Send for Preparation {}
// SAFETY: for the same reason, any thread that sends a request may call it.
#[allow(unsafe_code)]
unsafe impl Sync for Preparation {}

impl Drop for Preparation {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            release(self.context);
        }
    }
}

impl Preparation {
    pub(super) const NONE: Self = Self {
        context: std::ptr::null_mut(),
        prepare: None,
        release: None,
    };

    pub(super) fn exists(&self) -> bool {
        self.prepare.is_some()
    }

    /// Wait for the application. It may ask another server first.
    pub(super) fn ask(
        &self,
        url: &Url,
        headers: &BTreeMap<String, String>,
        purpose: Purpose,
    ) -> Result<Prepared> {
        let prepare = self.prepare.ok_or(-1)?;
        let url = url.as_str();
        let question = Question {
            url,
            headers,
            purpose,
        };
        let question = serde_json::to_string(&question).map_err(|_| -1)?;
        let question = CString::new(question).map_err(|_| -1)?;
        let mut answer = vec![0; MAX_BYTES];
        let size = prepare(
            self.context,
            question.as_ptr(),
            answer.as_mut_ptr(),
            MAX_BYTES as i32,
        );
        let answer = usize::try_from(size).ok().and_then(|n| answer.get(..n));
        serde_json::from_slice(answer.ok_or(-1)?).map_err(|_| -1)
    }
}
