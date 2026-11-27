//! Fixed choices shared by the config validation, the settings window and the engines (single source of truth).

#[derive(Debug, Clone, Copy)]
pub struct Choice {
    pub id: &'static str,
    pub label: &'static str,
}

const fn c(id: &'static str, label: &'static str) -> Choice {
    Choice { id, label }
}

pub const STT_ENGINES: &[Choice] =
    &[c("whisper", "Whisper (whisper.cpp)"), c("qwen", "Qwen3-ASR (llama.cpp)"), c("parakeet", "Parakeet (sherpa-onnx)")];

/// Short advantages and disadvantages of a speech engine, shown under the engine choice.
pub struct EngineNote {
    pub plus: &'static str,
    pub minus: &'static str,
}

pub fn stt_engine_note(id: &str) -> EngineNote {
    match id {
        "qwen" => EngineNote {
            plus: "Best with names and technical terms: it gets your known phrases as context.",
            minus: "Slowest: about 4 to 5 s for one sentence on a CPU. Largest (1 to 2.5 GB, 2.5 to 4 GB RAM), runs an own server process.",
        },
        "parakeet" => EngineNote {
            plus: "Fastest: about 0.5 s for one sentence on a CPU. Good Czech and English.",
            minus: "Can get a word ending wrong. Writes numbers as digits. Does not use your known phrases. The language cannot be \
                    set: with unclear speech it can take Czech for a similar language.",
        },
        _ => EngineNote {
            plus: "Balanced and well tested. Many model sizes, from 78 MB to 1.6 GB. Uses your known phrases as a hint.",
            minus: "Slower than Parakeet. Small models make more errors in Czech, large models are slow on a CPU.",
        },
    }
}

impl EngineNote {
    /// Two lines: advantages, then disadvantages.
    pub fn text(&self) -> String {
        format!("+ {}\n\u{2212} {}", self.plus, self.minus)
    }
}
pub const DEVICES: &[Choice] = &[c("cpu", "CPU"), c("vulkan", "GPU - Vulkan (experimental)")];
pub const PASTE_KEYS: &[Choice] = &[c("ctrl+v", "Ctrl+V"), c("ctrl+shift+v", "Ctrl+Shift+V (terminals)")];
pub const REWRITE_ENGINES: &[Choice] = &[
    c("none", "Off - raw transcript"),
    c("claude", "Claude CLI"),
    c("codex", "Codex CLI (exec)"),
    c("codex-app", "Codex app-server"),
    c("openai", "OpenAI-compatible API"),
];

pub struct Language {
    pub choice: Choice,
    /// Name Qwen3-ASR expects when the language is forced (None = automatic detection)
    pub qwen_name: Option<&'static str>,
}

pub const LANGUAGES: &[Language] = &[
    Language { choice: c("auto", "Auto (cs / en)"), qwen_name: None },
    Language { choice: c("cs", "Czech"), qwen_name: Some("Czech") },
    Language { choice: c("en", "English"), qwen_name: Some("English") },
];

pub fn contains(list: &[Choice], id: &str) -> bool {
    list.iter().any(|x| x.id == id)
}

pub fn index_of(list: &[Choice], id: &str) -> usize {
    list.iter().position(|x| x.id == id).unwrap_or(0)
}

pub fn language(id: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.choice.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups() {
        assert!(contains(STT_ENGINES, "qwen") && contains(STT_ENGINES, "parakeet") && !contains(STT_ENGINES, "x"));
        for engine in STT_ENGINES {
            let note = stt_engine_note(engine.id);
            assert!(!note.plus.is_empty() && !note.minus.is_empty(), "{}: advantages and disadvantages", engine.id);
            assert_eq!(note.text().lines().count(), 2);
        }
        assert_ne!(stt_engine_note("parakeet").plus, stt_engine_note("whisper").plus);
        assert_ne!(stt_engine_note("qwen").plus, stt_engine_note("whisper").plus);
        assert_eq!(index_of(REWRITE_ENGINES, "codex-app"), 3);
        assert_eq!(index_of(REWRITE_ENGINES, "unknown"), 0);
        assert_eq!(language("cs").unwrap().qwen_name, Some("Czech"));
        assert!(language("auto").unwrap().qwen_name.is_none());
    }
}
