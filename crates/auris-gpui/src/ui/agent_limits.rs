//! Ollama request limits shared by desktop settings and Android agent chat.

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

#[cfg(test)]
mod tests {
    use super::*;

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
