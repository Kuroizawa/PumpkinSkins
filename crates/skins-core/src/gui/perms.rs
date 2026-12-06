//! Permission checkers for page assembly. The plugin may not call the host while the core is
//! locked, so a page is assembled twice: once with [`RecordingPerms`] (which allows everything
//! and notes which identifiers were asked about), then, after the plugin resolved the nodes
//! without a lock, with [`SnapshotPerms`].

use std::cell::RefCell;

use crate::commands::perm::{PermSet, can_set_skin};
use crate::config::Config;
use crate::storage::GUIPermissionChecker;

/// First pass: everything is allowed, the asked identifiers are recorded.
pub struct RecordingPerms {
    undo: bool,
    favourite: bool,
    asked: RefCell<Vec<String>>,
}

impl RecordingPerms {
    #[must_use]
    pub fn new(undo: bool, favourite: bool) -> Self {
        Self { undo, favourite, asked: RefCell::new(Vec::new()) }
    }

    /// The distinct identifiers asked about, in first-asked order.
    #[must_use]
    pub fn asked(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for id in self.asked.borrow().iter() {
            if !seen.contains(id) {
                seen.push(id.clone());
            }
        }
        seen
    }
}

impl GUIPermissionChecker for RecordingPerms {
    fn can_set_skin(&self, skin_identifier: &str) -> bool {
        self.asked.borrow_mut().push(skin_identifier.to_string());
        true
    }

    fn has_skin_undo(&self) -> bool {
        self.undo
    }

    fn has_skin_favourite(&self) -> bool {
        self.favourite
    }
}

/// Second pass: `canSetSkin(player, identifier).isEmpty()` over resolved nodes.
pub struct SnapshotPerms<'a> {
    pub cfg: &'a Config,
    pub sender_name: Option<&'a str>,
    pub perms: &'a PermSet,
    pub undo: bool,
    pub favourite: bool,
}

impl GUIPermissionChecker for SnapshotPerms<'_> {
    fn can_set_skin(&self, skin_identifier: &str) -> bool {
        can_set_skin(self.cfg, self.sender_name, self.perms, skin_identifier).is_none()
    }

    fn has_skin_undo(&self) -> bool {
        self.undo
    }

    fn has_skin_favourite(&self) -> bool {
        self.favourite
    }
}
