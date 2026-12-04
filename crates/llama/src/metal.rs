//! Whether this system's Metal compiler takes llama.cpp's shaders with bfloat on, checked before ggml first starts,
//! and bfloat turned off for the process if it does not.
//!
//! The libraries carry the shaders as source (GGML_METAL_EMBED_LIBRARY), and the system's own compiler builds them
//! when the model starts, so an older iPadOS or macOS can refuse what a newer one takes. alcyo-b11954-3 is such a
//! case: its `unary` shaders have `constexpr` bfloat casts that the Metal compilers of iPadOS/macOS 14 and 15 reject
//! ("constexpr function never produces a constant expression", ggml-org/llama.cpp#31272, fixed by #31360), so the
//! graphics never start and the server exits. ggml leaves bfloat out when [`BF16_OFF`] is set, but reads it only
//! once per process, when it makes its Metal device: a server inside the app cannot be started again with it the
//! way the desktop's program is (crates/agent). So the shaders that failed are compiled here first, the way ggml
//! compiles them, and bfloat is turned off before ggml ever looks if they do not compile.
//!
//! Only `unary` is compiled, the one known to fail: the others are compiled by ggml as usual.

use std::sync::OnceLock;

/// The variable ggml reads, once per process, to leave bfloat out of its Metal shaders.
pub const BF16_OFF: &str = "GGML_METAL_BF16_DISABLE";

/// What compiling the shaders with bfloat on came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    Compiled,
    /// The system's compiler refused them, saying this.
    Refused(String),
    /// Nothing to compile with or to compile: no Metal device, or no libraries in this build.
    Unavailable,
}

/// What was done about it, once per process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// bfloat stays as ggml decides.
    Kept,
    /// [`BF16_OFF`] was set already, so nothing was compiled.
    AlreadyOff,
    /// The shaders did not compile with bfloat, so [`BF16_OFF`] is set now; the compiler's message.
    TurnedOff(String),
}

/// What to do given whether bfloat is off already and, if not, what compiling with it came to.
pub fn decide(already_off: bool, probe: impl FnOnce() -> Probe) -> Check {
    if already_off {
        return Check::AlreadyOff;
    }
    match probe() {
        Probe::Refused(error) => Check::TurnedOff(error),
        Probe::Compiled | Probe::Unavailable => Check::Kept,
    }
}

/// Check once per process, before ggml's first use, and turn bfloat off if the shaders need it. Every later call
/// gives the first one's result. Started servers and the search model call it themselves.
pub fn prepare() -> &'static Check {
    static CHECK: OnceLock<Check> = OnceLock::new();
    CHECK.get_or_init(|| {
        let check = decide(std::env::var_os(BF16_OFF).is_some(), probe);
        if let Check::TurnedOff(error) = &check {
            // Before ggml makes its Metal device, the only time it reads this.
            std::env::set_var(BF16_OFF, "1");
            eprintln!("local model: this system's Metal compiler refuses llama.cpp's bfloat shaders, so they are left out ({BF16_OFF}=1): {}", error.lines().next().unwrap_or_default());
        }
        check
    })
}

/// Compile the `unary` shaders the libraries carry, with bfloat on.
#[cfg(all(not(llama_missing), any(target_os = "ios", target_os = "macos")))]
fn probe() -> Probe {
    use std::ffi::{c_char, c_int, CStr};

    extern "C" {
        // The source ggml embeds (ggml/src/ggml-metal/CMakeLists.txt): one start and end symbol per kind.
        static ggml_metallib_unary_start: c_char;
        static ggml_metallib_unary_end: c_char;
        // src/metal_probe.m
        fn alcyo_metal_compiles(source: *const c_char, length: usize, bf16: c_int, error: *mut c_char, error_len: usize) -> c_int;
    }
    // SAFETY: the two symbols bound the source, which lives for the whole program; only their addresses are taken.
    let (start, end) = unsafe { (std::ptr::addr_of!(ggml_metallib_unary_start), std::ptr::addr_of!(ggml_metallib_unary_end)) };
    let length = (end as usize).saturating_sub(start as usize);
    if length == 0 {
        return Probe::Unavailable;
    }
    let mut error = vec![0 as c_char; 4096];
    // SAFETY: the source is `length` bytes from `start`; the error buffer is as long as said and ends in a NUL.
    let compiled = unsafe { alcyo_metal_compiles(start, length, 1, error.as_mut_ptr(), error.len()) };
    match compiled {
        1 => Probe::Compiled,
        // SAFETY: the probe wrote a NUL-terminated string within the buffer.
        0 => Probe::Refused(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()),
        _ => Probe::Unavailable,
    }
}

#[cfg(not(all(not(llama_missing), any(target_os = "ios", target_os = "macos"))))]
fn probe() -> Probe {
    Probe::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bfloat_goes_only_when_the_compiler_refuses_it() {
        let refused = "program_source:1570:26: error: constexpr function never produces a constant expression [-Winvalid-constexpr]";
        assert_eq!(decide(false, || Probe::Refused(refused.into())), Check::TurnedOff(refused.into()));
        assert_eq!(decide(false, || Probe::Compiled), Check::Kept);
        // No device, as in a VM without graphics, or a build without the libraries: ggml decides as before.
        assert_eq!(decide(false, || Probe::Unavailable), Check::Kept);
    }

    #[test]
    fn nothing_is_compiled_when_bfloat_is_off_already() {
        assert_eq!(decide(true, || panic!("compiled although bfloat is off")), Check::AlreadyOff);
    }
}
