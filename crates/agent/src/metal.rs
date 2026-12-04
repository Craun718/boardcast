//! A local model whose graphics could not start because the system's Metal compiler refused llama.cpp's shaders,
//! started again without bfloat.
//!
//! llama.cpp's Mac builds carry their shaders as source, which the system compiles when the model starts, so an
//! older macOS can refuse what a newer one takes: llama.cpp b11954's bfloat `unary` shaders do not compile on macOS
//! 14 and 15 (ggml-org/llama.cpp#31272, fixed by #31360), and the server exits. ggml leaves bfloat out when
//! [`BF16_OFF`] is set, so the desktop's server, a program of its own, is started once more with it when its log
//! shows that. The iPad's server runs inside the app, where ggml reads the setting only once per process: it is
//! checked before ggml starts instead (alcyo_llama::metal).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The variable ggml reads to leave bfloat out of its Metal shaders.
pub const BF16_OFF: &str = "GGML_METAL_BF16_DISABLE";

/// What ggml logs when Metal could not compile its shaders: a kind of shader that failed, or the library as a whole.
const COMPILE_FAILED: [&str; 4] = [
    "ggml_metal_library_compile_all: failed to build",
    "failed to initialize the Metal library",
    "ggml_metal_device_init: error: failed to create library",
    "MTLLibraryErrorDomain",
];

/// Whether a server's log says Metal could not compile its shaders.
pub fn compile_failed(log: &str) -> bool {
    COMPILE_FAILED.iter().any(|sign| log.contains(sign))
}

/// Whether to start a server that did not come up once more with bfloat off: it ended by itself while starting,
/// its log says Metal could not compile its shaders, and bfloat was not off already (then it would fail the same
/// way again).
pub fn retry_without_bf16(exited_early: bool, log: &str, already_off: bool) -> bool {
    exited_early && !already_off && compile_failed(log)
}

/// Lines kept from a server's log: what it says when it fails to start is in its last few.
const TAIL_LINES: usize = 200;

/// The last lines a child wrote, read on a thread of its own for as long as it writes, so it never blocks on a
/// full pipe and nothing piles up.
pub struct Tail {
    lines: Arc<Mutex<VecDeque<String>>>,
    reader: Option<JoinHandle<()>>,
}

impl Tail {
    pub fn follow(from: impl Read + Send + 'static) -> Self {
        let lines = Arc::new(Mutex::new(VecDeque::with_capacity(TAIL_LINES)));
        let kept = lines.clone();
        let reader = std::thread::Builder::new()
            .name("llama-log".into())
            .spawn(move || {
                let mut from = BufReader::new(from);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match from.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(_) => {
                            let mut kept = kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            if kept.len() == TAIL_LINES {
                                kept.pop_front();
                            }
                            kept.push_back(String::from_utf8_lossy(&buf).trim_end().to_string());
                        }
                    }
                }
            })
            .ok();
        Self { lines, reader }
    }

    /// What it has said, once it has stopped writing, waiting at most `limit` for that: a server that has exited
    /// may still have lines in the pipe.
    pub fn finished(mut self, limit: Duration) -> String {
        let started = Instant::now();
        if let Some(reader) = self.reader.take() {
            while !reader.is_finished() && started.elapsed() < limit {
                std::thread::sleep(Duration::from_millis(20));
            }
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
        let lines = self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        lines.iter().map(String::as_str).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As llama-server logs it on macOS 15 with llama.cpp b11954 (ggml-org/llama.cpp#31272).
    const REFUSED: &str = r#"0.00.549.982 E ggml_metal_library_compile_all: failed to build 'unary' library: Error Domain=MTLLibraryErrorDomain Code=3 "program_source:1570:26: error: constexpr function never produces a constant expression [-Winvalid-constexpr]
inline constexpr bfloat4 ggml_metal_unary_cast<bfloat4, float4>(float4 x) {
                         ^
" UserInfo={NSLocalizedDescription=program_source:1570:26: error: constexpr function never produces a constant expression [-Winvalid-constexpr]}
0.00.550.758 E ggml_metal_device_init: error: failed to create library
0.01.341.408 E ggml_metal_init: error: failed to initialize the Metal library
0.01.341.420 E ggml_backend_metal_device_init_backend: error: failed to allocate context
0.01.341.583 E llama_init_from_model: failed to initialize the context: failed to initialize MTL0 backend
0.15.098.991 E srv  server_run_i: exiting due to model loading error"#;

    #[test]
    fn a_shader_the_compiler_refused_is_seen_in_the_log() {
        assert!(compile_failed(REFUSED));
        // Each sign alone, as another version may log only some of them.
        assert!(compile_failed("E ggml_metal_init: error: failed to initialize the Metal library"));
        assert!(compile_failed("E ggml_metal_library_compile_all: failed to build 'mul_mm' library: ..."));
    }

    #[test]
    fn other_failures_are_not_taken_for_one() {
        for log in [
            "",
            "E llama_model_load: error loading model: tensor 'blk.0.attn_q.weight' data is not within the file bounds",
            "E srv  load_model: failed to load model, '/models/x.gguf'\nE srv  server_run_i: exiting due to model loading error",
            "E ggml_backend_metal_buffer_type_alloc_buffer: error: failed to allocate buffer, size = 2048.00 MiB",
            "I ggml_metal_library_init: using embedded metal library\nI ggml_metal_library_compile_all: loaded 36 libraries from embedded data in 0.512 sec",
        ] {
            assert!(!compile_failed(log), "{log}");
        }
    }

    #[test]
    fn it_is_started_again_once_without_bfloat_only_for_that() {
        assert!(retry_without_bf16(true, REFUSED, false));
        // Already without bfloat: it would fail the same way, so the CPU is next, as before.
        assert!(!retry_without_bf16(true, REFUSED, true));
        // Still running when given up on (it timed out): not a shader that failed to compile.
        assert!(!retry_without_bf16(false, REFUSED, false));
        assert!(!retry_without_bf16(true, "E srv  load_model: failed to load model", false));
    }

    #[test]
    fn the_tail_keeps_the_last_lines_once_the_writer_is_done() {
        let text: String = (0..TAIL_LINES + 50).map(|i| format!("line {i}\n")).collect();
        let tail = Tail::follow(std::io::Cursor::new(text.into_bytes()));
        let kept = tail.finished(Duration::from_secs(5));
        let lines: Vec<&str> = kept.lines().collect();
        assert_eq!(lines.len(), TAIL_LINES);
        assert_eq!(lines.first(), Some(&"line 50"));
        assert_eq!(lines.last(), Some(&format!("line {}", TAIL_LINES + 49).as_str()));
    }
}
