//! Unified SkinsRestorer exception/error model (spec01 §3, spec05 §6).

use std::fmt;

use crate::messages::{Message, Placeholder};

/// Domain error type corresponding to SkinsRestorer's checked/translatable exceptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkinsError {
    /// Network failure, rate limit, provider error, or response JSON parse failure
    /// (`DataRequestException` / `DataRequestExceptionShared`).
    DataRequest(String),
    /// MineSkin API error carrying a localised [`Message`] key and placeholder arguments
    /// (`MineSkinException` / `MineSkinExceptionShared`).
    MineSkin {
        message: Message,
        args: Vec<Placeholder>,
    },
    /// Storage or startup initialisation failure (`InitializeException`).
    Initialize(String),
    /// Update check/download failure (`UpdateException`).
    Update(String),
    /// Arbitrary translatable error for command/argument handling (`TranslatableException` /
    /// `SRMessageException`).
    Translatable {
        message: Message,
        args: Vec<Placeholder>,
    },
}

impl SkinsError {
    /// Construct a `DataRequest` error.
    #[must_use]
    pub fn data_request(msg: impl Into<String>) -> Self {
        Self::DataRequest(msg.into())
    }

    /// Construct a `MineSkin` error with its locale message key and placeholder arguments.
    #[must_use]
    pub fn mine_skin(message: Message, args: Vec<Placeholder>) -> Self {
        Self::MineSkin { message, args }
    }

    /// Construct an `Initialize` error.
    #[must_use]
    pub fn initialize(msg: impl Into<String>) -> Self {
        Self::Initialize(msg.into())
    }

    /// Construct an `Update` error.
    #[must_use]
    pub fn update(msg: impl Into<String>) -> Self {
        Self::Update(msg.into())
    }

    /// Construct a generic translatable error.
    #[must_use]
    pub fn translatable(message: Message, args: Vec<Placeholder>) -> Self {
        Self::Translatable { message, args }
    }

    /// If this error carries its own locale key (`TranslatableException`), return it and its args.
    #[must_use]
    pub fn translatable_message(&self) -> Option<(Message, &[Placeholder])> {
        match self {
            Self::MineSkin { message, args } | Self::Translatable { message, args } => {
                Some((*message, args.as_slice()))
            }
            Self::DataRequest(_) | Self::Initialize(_) | Self::Update(_) => None,
        }
    }

    /// Convert any error into a `(Message, Vec<Placeholder>)` pair suitable for chat rendering,
    /// mirroring `ComponentHelper.sendException` (spec07 §4.4): translatable errors render with
    /// their own key, while other errors render via `ERROR_GENERIC` with unparsed `<message>`.
    #[must_use]
    pub fn to_message_and_args(&self) -> (Message, Vec<Placeholder>) {
        match self {
            Self::MineSkin { message, args } | Self::Translatable { message, args } => {
                (*message, args.clone())
            }
            Self::DataRequest(msg) | Self::Initialize(msg) | Self::Update(msg) => (
                Message::ErrorGeneric,
                vec![Placeholder::unparsed("message", msg.clone())],
            ),
        }
    }
}

impl fmt::Display for SkinsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DataRequest(msg) | Self::Initialize(msg) | Self::Update(msg) => {
                f.write_str(msg)
            }
            Self::MineSkin { message, .. } | Self::Translatable { message, .. } => {
                f.write_str(message.key())
            }
        }
    }
}

impl std::error::Error for SkinsError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mineskin_error_carries_message_and_args() {
        let err = SkinsError::mine_skin(Message::ErrorMsFull, vec![]);
        assert_eq!(
            err.translatable_message(),
            Some((Message::ErrorMsFull, [].as_slice()))
        );
        assert_eq!(err.to_message_and_args(), (Message::ErrorMsFull, vec![]));
    }

    #[test]
    fn data_request_error_falls_back_to_error_generic() {
        let err = SkinsError::data_request("connection timed out");
        assert!(err.translatable_message().is_none());
        let (msg, args) = err.to_message_and_args();
        assert_eq!(msg, Message::ErrorGeneric);
        assert_eq!(
            args,
            vec![Placeholder::unparsed("message", "connection timed out")]
        );
    }
}
