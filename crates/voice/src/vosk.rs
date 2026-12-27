//! The C interface of VOSK 0.3.45 (vosk_api.h), found when it runs.
use crate::files::{self, Language};
use libloading::Library;
use medalcraft_core::{Error, Result, voice::Word};
use std::{
    ffi::{CStr, CString, c_char, c_float, c_int, c_short, c_void},
    path::Path,
    ptr::NonNull,
    sync::{Arc, OnceLock},
};

type Handle = *mut c_void;

struct Api {
    model_new: unsafe extern "C" fn(*const c_char) -> Handle,
    model_free: unsafe extern "C" fn(Handle),
    #[cfg(test)]
    model_find_word: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    recognizer_new_grm: unsafe extern "C" fn(Handle, c_float, *const c_char) -> Handle,
    recognizer_set_words: unsafe extern "C" fn(Handle, c_int),
    recognizer_accept_waveform_s: unsafe extern "C" fn(Handle, *const c_short, c_int) -> c_int,
    recognizer_result: unsafe extern "C" fn(Handle) -> *const c_char,
    recognizer_partial_result: unsafe extern "C" fn(Handle) -> *const c_char,
    recognizer_final_result: unsafe extern "C" fn(Handle) -> *const c_char,
    recognizer_free: unsafe extern "C" fn(Handle),
}

fn failed(what: &str) -> Error {
    Error::backend(format!("speech recognition: {what}"))
}

impl Api {
    /// The library stays until the program ends: its threads would not survive being unloaded.
    fn get(folder: &Path) -> Result<&'static Self> {
        static API: OnceLock<Api> = OnceLock::new();
        if let Some(api) = API.get() {
            return Ok(api);
        }
        let library = open(&files::library(folder)).map_err(|_| failed("it does not start"))?;
        let library: &'static Library = Box::leak(Box::new(library));
        let api = Self::of(library).map_err(|_| failed("it is another version"))?;
        Ok(API.get_or_init(|| api))
    }

    fn of(library: &'static Library) -> std::result::Result<Self, libloading::Error> {
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: the types above are those of vosk_api.h of this version, whose file
                // was checked against its sum, and the library is never unloaded.
                *unsafe { library.get(concat!("vosk_", $name, "\0").as_bytes()) }?
            };
        }
        let quiet: unsafe extern "C" fn(c_int) = function!("set_log_level");
        // SAFETY: only sets a number. Its messages have the recognised words.
        unsafe { quiet(-1) };
        Ok(Self {
            model_new: function!("model_new"),
            model_free: function!("model_free"),
            #[cfg(test)]
            model_find_word: function!("model_find_word"),
            recognizer_new_grm: function!("recognizer_new_grm"),
            recognizer_set_words: function!("recognizer_set_words"),
            recognizer_accept_waveform_s: function!("recognizer_accept_waveform_s"),
            recognizer_result: function!("recognizer_result"),
            recognizer_partial_result: function!("recognizer_partial_result"),
            recognizer_final_result: function!("recognizer_final_result"),
            recognizer_free: function!("recognizer_free"),
        })
    }
}

#[cfg(windows)]
fn open(path: &Path) -> std::result::Result<Library, libloading::Error> {
    use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as Native};
    // The search goes through the folder only when the path is whole, with backslashes.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    // Its OpenBLAS reserves memory for every thread of the processor, and one is enough here.
    // SAFETY: always sound on Windows.
    unsafe { std::env::set_var("OPENBLAS_NUM_THREADS", "1") };
    // SAFETY: the start of this library, checked against its sum, has no requirements. The
    // flag finds the libraries next to it.
    unsafe { Native::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(Into::into)
}

#[cfg(not(windows))]
fn open(path: &Path) -> std::result::Result<Library, libloading::Error> {
    // SAFETY: the start of this library, checked against its sum, has no requirements.
    unsafe { Library::new(path) }
}

/// The path as the C library opens files: on Windows not every name has such a form.
#[cfg(windows)]
fn native(path: &Path) -> Option<CString> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{Win32::Storage::FileSystem::GetShortPathNameW, core::PCWSTR};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WideCharToMultiByte(
            page: u32,
            flags: u32,
            wide: *const u16,
            wide_length: i32,
            out: *mut u8,
            out_length: i32,
            other: *const u8,
            other_used: *mut i32,
        ) -> i32;
    }
    let narrow = |wide: &[u16]| {
        let (mut out, mut lost) = (vec![0; wide.len() * 4], 0);
        // SAFETY: both buffers are as long as told. 0 and 0x400: the page of the system,
        // without similar letters.
        let length = unsafe {
            WideCharToMultiByte(
                0,
                0x400,
                wide.as_ptr(),
                wide.len() as i32,
                out.as_mut_ptr(),
                out.len() as i32,
                std::ptr::null(),
                &mut lost,
            )
        };
        out.truncate(usize::try_from(length).ok()?);
        (lost == 0 && !out.is_empty()).then_some(out)
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let bytes = narrow(&wide).or_else(|| {
        let whole: Vec<u16> = wide.iter().copied().chain([0]).collect();
        let mut short = [0; 1024];
        // SAFETY: the name ends with a zero and lives through the call.
        let length = unsafe { GetShortPathNameW(PCWSTR(whole.as_ptr()), Some(&mut short)) };
        narrow(short.get(..length as usize)?)
    });
    CString::new(bytes?).ok()
}

#[cfg(not(windows))]
fn native(path: &Path) -> Option<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).ok()
}

/// About 150 MB while it exists.
pub struct Model {
    api: &'static Api,
    handle: NonNull<c_void>,
    language: Language,
}

// SAFETY: VOSK counts the users of a model with atomic operations and only reads it.
unsafe impl Send for Model {}
// SAFETY: as above.
unsafe impl Sync for Model {}

impl Model {
    pub fn load(folder: &Path, language: Language) -> Result<Self> {
        let api = Api::get(folder)?;
        let path = native(&files::model(folder, language));
        let path = path.ok_or_else(|| failed("it cannot open this folder"))?;
        // SAFETY: the text ends with a zero and lives through the call.
        let handle = NonNull::new(unsafe { (api.model_new)(path.as_ptr()) });
        let handle = handle.ok_or_else(|| failed("the model does not load"))?;
        Ok(Self {
            api,
            handle,
            language,
        })
    }

    #[cfg(test)]
    pub fn knows(&self, word: &str) -> bool {
        let Ok(word) = CString::new(word) else {
            return false;
        };
        // SAFETY: the model lives, and the text through the call.
        unsafe { (self.api.model_find_word)(self.handle.as_ptr(), word.as_ptr()) >= 0 }
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: nobody uses the handle after this.
        unsafe { (self.api.model_free)(self.handle.as_ptr()) };
    }
}

/// Short words that surround the phrases in ordinary sentences. Without them the recogniser
/// makes them a part of the phrase: "the metal clip on that" became "medal clip that".
fn around(language: Language) -> &'static str {
    match language {
        Language::English => "the a on in of to and is you i we he was for this what",
        Language::Polish => {
            "a i o w z na do to jest nie tak się co no ja ty on my za po ale jak że"
        }
    }
}

/// Hears only the given phrases and tells other speech from them.
pub struct Recognizer {
    model: Arc<Model>,
    handle: NonNull<c_void>,
}

// SAFETY: it may be used from any thread, one at a time.
unsafe impl Send for Recognizer {}

impl Recognizer {
    /// `phrases` of known words. Another rate than 16 kHz is converted inside.
    pub fn new(model: Arc<Model>, rate: u32, phrases: &[String]) -> Result<Self> {
        let around = around(model.language).split(' ').chain(["[unk]"]);
        let phrases: Vec<&str> = phrases.iter().map(String::as_str).chain(around).collect();
        let grammar = serde_json::json!(phrases).to_string();
        let grammar = CString::new(grammar).map_err(|_| failed("a wrong phrase"))?;
        let (api, own) = (model.api, model.handle.as_ptr());
        // SAFETY: the model lives as long as the recogniser, and the text through the call.
        let handle = unsafe { (api.recognizer_new_grm)(own, rate as c_float, grammar.as_ptr()) };
        let handle = NonNull::new(handle).ok_or_else(|| failed("no recogniser"))?;
        // SAFETY: the handle is new and valid.
        unsafe { (api.recognizer_set_words)(handle.as_ptr(), 1) };
        Ok(Self { model, handle })
    }

    /// True at the end of what somebody said; `result` has it then.
    pub fn accept(&mut self, samples: &[i16]) -> bool {
        let length = c_int::try_from(samples.len()).unwrap_or(0);
        // SAFETY: the samples live through the call and there are as many as told.
        unsafe {
            (self.model.api.recognizer_accept_waveform_s)(
                self.handle.as_ptr(),
                samples.as_ptr(),
                length,
            ) > 0
        }
    }

    fn json(&mut self, get: unsafe extern "C" fn(Handle) -> *const c_char) -> serde_json::Value {
        // SAFETY: the handle is valid; the text belongs to it until the next call.
        let text = unsafe { get(self.handle.as_ptr()) };
        if text.is_null() {
            return serde_json::Value::Null;
        }
        // SAFETY: not null and ended with a zero.
        let text = unsafe { CStr::from_ptr(text) };
        serde_json::from_slice(text.to_bytes()).unwrap_or_default()
    }

    /// What it hears now, which may still change.
    pub fn partial(&mut self) -> String {
        let said = self.json(self.model.api.recognizer_partial_result);
        said["partial"].as_str().unwrap_or_default().to_owned()
    }

    pub fn result(&mut self) -> Vec<Word> {
        let said = self.json(self.model.api.recognizer_result);
        read_words(&said)
    }

    /// The same without waiting for the end. The next sound begins something new.
    pub fn finish(&mut self) -> Vec<Word> {
        let said = self.json(self.model.api.recognizer_final_result);
        read_words(&said)
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        // SAFETY: nobody uses the handle after this; the model is still there.
        unsafe { (self.model.api.recognizer_free)(self.handle.as_ptr()) };
    }
}

fn read_words(said: &serde_json::Value) -> Vec<Word> {
    let words = said["result"].as_array().into_iter().flatten();
    words
        .map(|w| Word {
            text: w["word"].as_str().unwrap_or_default().into(),
            sure: w["conf"].as_f64().unwrap_or(0.0) as f32,
        })
        .collect()
}
