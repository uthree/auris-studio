//! Provider-specific effort levels and translated labels for both agent panels.
use auris_i18n::Key;
use auris_session::ReasoningEffort;

pub(crate) fn effort_key(effort: ReasoningEffort) -> Key {
    match effort {
        ReasoningEffort::Default => Key::AgentEffortDefault,
        ReasoningEffort::None => Key::AgentEffortNone,
        ReasoningEffort::Minimal => Key::AgentEffortMinimal,
        ReasoningEffort::Low => Key::AgentEffortLow,
        ReasoningEffort::Medium => Key::AgentEffortMedium,
        ReasoningEffort::High => Key::AgentEffortHigh,
        ReasoningEffort::Xhigh => Key::AgentEffortXhigh,
        ReasoningEffort::Max => Key::AgentEffortMax,
    }
}

pub(crate) fn effort_choices(openai: bool) -> &'static [ReasoningEffort] {
    if openai {
        &[
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Minimal,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
        ]
    } else {
        &[
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Max,
        ]
    }
}

pub(crate) fn short_key(effort: ReasoningEffort) -> Key {
    match effort {
        ReasoningEffort::Default => Key::AgentEffortDefaultShort,
        ReasoningEffort::Minimal => Key::AgentEffortMinimalShort,
        ReasoningEffort::Medium => Key::AgentEffortMediumShort,
        ReasoningEffort::Xhigh => Key::AgentEffortXhighShort,
        ReasoningEffort::Max => Key::AgentEffortMaxShort,
        effort => effort_key(effort),
    }
}

/// Keep provider order while always offering a distinct provider-default position.
pub(crate) fn normalized_choices(choices: &[ReasoningEffort]) -> Vec<ReasoningEffort> {
    let mut result = vec![ReasoningEffort::Default];
    for effort in choices {
        if !result.contains(effort) {
            result.push(*effort);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_levels_preserve_order_with_one_auto_choice() {
        use ReasoningEffort::*;
        assert_eq!(
            normalized_choices(&[Low, High, Default, High]),
            [Default, Low, High]
        );
        assert_eq!(normalized_choices(&[]), [Default]);
    }
}
