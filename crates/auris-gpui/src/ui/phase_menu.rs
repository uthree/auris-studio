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

pub(crate) const SLASH_COMMANDS: &[(&str, bool, Key)] = &[
    ("/mode", true, Key::AgentSlashMode),
    ("/model", true, Key::AgentSlashModel),
    ("/effort", true, Key::AgentSlashEffort),
    ("/permissions", false, Key::AgentSlashPermissions),
    ("/allow", true, Key::AgentSlashAllow),
    ("/deny", true, Key::AgentSlashDeny),
    ("/default", true, Key::AgentSlashDefault),
    ("/compact", false, Key::AgentSlashCompact),
    ("/help", false, Key::AgentSlashHelp),
    ("/read-only", false, Key::AgentSlashMode),
    ("/edit", false, Key::AgentSlashMode),
    ("/plan", false, Key::AgentSlashMode),
    ("/auto-review", false, Key::AgentSlashMode),
    ("/bypass", false, Key::AgentSlashMode),
];

/// Complete local settings without querying a provider.
pub(crate) fn arguments(command: &str, argument: &str) -> Vec<SlashMatch> {
    use auris_session::agent_policy::OPERATIONS;
    let (values, description): (Vec<&str>, Key) = match command {
        "/mode" => (
            vec!["read-only", "edit", "plan", "auto_review", "bypass"],
            Key::AgentSlashMode,
        ),
        "/effort" => (
            vec![
                "default", "none", "minimal", "low", "medium", "high", "xhigh", "max",
            ],
            Key::AgentSlashEffort,
        ),
        "/allow" => (
            std::iter::once("*")
                .chain(std::iter::once("edit_project.*"))
                .chain(OPERATIONS.iter().copied())
                .collect(),
            Key::AgentSlashAllow,
        ),
        "/deny" => (
            std::iter::once("*")
                .chain(std::iter::once("edit_project.*"))
                .chain(OPERATIONS.iter().copied())
                .collect(),
            Key::AgentSlashDeny,
        ),
        "/default" => (
            std::iter::once("*")
                .chain(std::iter::once("edit_project.*"))
                .chain(OPERATIONS.iter().copied())
                .collect(),
            Key::AgentSlashDefault,
        ),
        _ => return Vec::new(),
    };
    values
        .into_iter()
        .filter(|candidate| candidate.starts_with(argument))
        .map(|candidate| SlashMatch {
            fill: format!("{command} {candidate}"),
            label: candidate.to_string(),
            description,
        })
        .collect()
}

/// The conversation whose local commands are being offered.
#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Agent,
    Workshop,
}

impl Scope {
    pub(crate) fn supports(self, command: &str) -> bool {
        matches!(self, Self::Agent) || matches!(command, "/model" | "/effort" | "/help")
    }
}

/// Every command a scope offers: the local controls, then the composition commands, which go
/// to the model as an assignment and so exist only where a model is driven from this panel.
pub(crate) fn commands(scope: Scope) -> impl Iterator<Item = (&'static str, bool, Key)> {
    let phases = catalogue().filter(move |_| matches!(scope, Scope::Agent));
    SLASH_COMMANDS
        .iter()
        .copied()
        .filter(move |(name, _, _)| scope.supports(name))
        .chain(phases)
}
