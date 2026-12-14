//! Production commands available in both desktop and Android chat.
use super::PhaseCommand;
use auris_i18n::Key;

/// One completion keeps the model's provider route in its replacement text.
pub(crate) struct SlashMatch {
    pub(crate) fill: String,
    pub(crate) label: String,
    pub(crate) description: Key,
}

/// What a production command says it does, beside its name.
fn phase_key(command: PhaseCommand) -> Key {
    match command {
        PhaseCommand::Compose => Key::AgentSlashCompose,
        PhaseCommand::Draft => Key::AgentSlashDraft,
        PhaseCommand::Mix => Key::AgentSlashMix,
        PhaseCommand::Review => Key::AgentSlashReview,
        PhaseCommand::Sfx => Key::AgentSlashSfx,
    }
}

pub(crate) fn catalogue() -> impl Iterator<Item = (&'static str, bool, Key)> {
    PhaseCommand::ALL.into_iter().map(|command| {
        (
            command.name(),
            command.needs_instruction(),
            phase_key(command),
        )
    })
}

pub(crate) fn completion((name, takes_argument, description): (&str, bool, Key)) -> SlashMatch {
    SlashMatch {
        fill: format!("{name}{}", if takes_argument { " " } else { "" }),
        label: name.to_owned(),
        description,
    }
}
