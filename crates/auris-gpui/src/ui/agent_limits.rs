//! Agent tool and Ollama request limits shared by desktop settings and Android agent chat.

/// Page size of the visible transcript, independent of the model context limit.
pub(crate) const CHAT_CAPACITY: usize = 500;

/// A reader normally sees the latest page. Once they ask for earlier messages,
/// hold the first visible row steady even while the worker appends new turns.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TranscriptWindow {
    pinned: Option<usize>,
}

impl TranscriptWindow {
    pub(crate) fn start(self, count: usize) -> usize {
        let latest = count.saturating_sub(CHAT_CAPACITY);
        self.pinned.map_or(latest, |row| row.min(latest))
    }

    pub(crate) fn earlier(&mut self, count: usize) {
        self.pinned = Some(self.start(count).saturating_sub(CHAT_CAPACITY));
    }

    pub(crate) fn reading_earlier(self) -> bool {
        self.pinned.is_some()
    }

    pub(crate) fn latest(&mut self) {
        self.pinned = None;
    }
}

pub(crate) const CONTEXT: [u32; 4] = [32768, 65536, 131072, 262144];
pub(crate) const OUTPUT: [u32; 5] = [4096, 8192, 16384, 32768, 65536];

pub(crate) fn select_context(value: u32, output: Option<u32>) -> (Option<u32>, Option<u32>) {
    (Some(value), Some(output.unwrap_or(4096).min(value / 4)))
}

pub(crate) fn select_output(value: u32, context: Option<u32>) -> (Option<u32>, Option<u32>) {
    let next = if value >= context.unwrap_or(32768) / 2 {
        Some(value * 4)
    } else {
        context
    };
    (next, Some(value))
}

/// Include non-preset values restored from an existing profile.
pub(crate) fn tool_calls(current: usize) -> Vec<usize> {
    let mut choices = vec![100, 250, 500, 1000, 2000, 5000, 10000];
    if let Err(index) = choices.binary_search(&current) {
        choices.insert(index, current);
    }
    choices
}

pub(crate) fn tool_failures() -> std::ops::RangeInclusive<usize> {
    1..=20
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_window_pages_without_moving_the_reader_or_the_preview() {
        let mut live = TranscriptWindow::default();
        assert_eq!(live.start(0), 0);
        assert_eq!(live.start(CHAT_CAPACITY), 0);
        let count = 2 * CHAT_CAPACITY + 7;
        assert_eq!(live.start(count), CHAT_CAPACITY + 7);
        let mut preview = live;
        live.earlier(count);
        assert_eq!(live.start(count + 3), 7);
        assert!(live.reading_earlier());
        assert_eq!(preview.start(count + 3), CHAT_CAPACITY + 10);
        preview.earlier(count + 3);
        live.earlier(count + 3);
        assert_eq!(live.start(count + 3), 0);
        live.latest();
        assert!(!live.reading_earlier());
        assert_eq!(live.start(count + 3), CHAT_CAPACITY + 10);
        assert_eq!(preview.start(count + 3), 10);
        assert_eq!(preview.start(2), 0);
    }

    #[test]
    fn tool_limit_choices_preserve_custom_values_and_defaults() {
        let prefs = auris_session::AgentPreferences::default();
        assert_eq!(
            tool_calls(prefs.tool_call_limit()),
            [100, 250, 500, 1000, 2000, 5000, 10000]
        );
        assert_eq!(tool_calls(350)[2], 350);
        assert!(tool_failures().contains(&prefs.tool_failure_limit()));
        assert_eq!(tool_failures().count(), 20);
    }

    #[test]
    fn ollama_limits_keep_room_for_input_when_either_control_changes() {
        assert_eq!(
            select_context(CONTEXT[0], Some(OUTPUT[4])),
            (Some(32768), Some(8192))
        );
        assert_eq!(
            select_output(OUTPUT[3], Some(CONTEXT[1])),
            (Some(131072), Some(32768))
        );
        assert_eq!(select_output(OUTPUT[0], None), (None, Some(4096)));
    }
}
