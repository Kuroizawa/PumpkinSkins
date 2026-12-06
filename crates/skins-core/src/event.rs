//! Plain-data event model (`SkinApplyEvent`, spec01 §6).

use uuid::Uuid;

use crate::model::SkinProperty;

/// Event fired right before a skin property is applied to a player's game profile.
///
/// Listeners may inspect or replace `property` and may set `cancelled = true` to abort applying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinApplyEvent<P = Uuid> {
    pub player: Option<P>,
    pub property: SkinProperty,
    pub cancelled: bool,
}

impl<P> SkinApplyEvent<P> {
    /// Construct an uncancelled `SkinApplyEvent`.
    #[must_use]
    pub fn new(player: Option<P>, property: SkinProperty) -> Self {
        Self {
            player,
            property,
            cancelled: false,
        }
    }

    #[must_use]
    pub fn player(&self) -> Option<&P> {
        self.player.as_ref()
    }

    #[must_use]
    pub fn property(&self) -> &SkinProperty {
        &self.property
    }

    pub fn set_property(&mut self, property: SkinProperty) {
        self.property = property;
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn skin_apply_event_mutates_property_and_cancellation() {
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let orig = SkinProperty::of("val1", "sig1");
        let mut event = SkinApplyEvent::new(Some(uuid), orig.clone());
        assert_eq!(event.player(), Some(&uuid));
        assert_eq!(event.property(), &orig);
        assert!(!event.is_cancelled());

        let replaced = SkinProperty::of("val2", "sig2");
        event.set_property(replaced.clone());
        event.set_cancelled(true);
        assert_eq!(event.property(), &replaced);
        assert!(event.is_cancelled());
    }
}
