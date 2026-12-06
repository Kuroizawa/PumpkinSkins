//! Pure YAML tree migrations matching `ConfigMigratorService` (spec04 §12).

use yaml_rust2::Yaml;
use yaml_rust2::yaml::Hash;

/// Expected YAML value kind when checking whether an old property is "valid in resource".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueKind {
    Bool,
    Int,
    String,
    StringList,
}

/// Output of [`migrate_yaml`]: whether any migration ran, log messages in order, and any
/// legacy MySQL table names extracted for downstream storage migration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub migrated: bool,
    pub logs: Vec<String>,
    pub legacy_skin_table: Option<String>,
    pub legacy_player_table: Option<String>,
}

/// Apply all SkinsRestorer config migrations (v14 layout, database type, legacy MySQL table
/// names, and new GUI layout) in place on a parsed YAML document tree.
pub fn migrate_yaml(root: &mut Yaml) -> MigrationReport {
    let mut report = MigrationReport::default();
    if !matches!(root, Yaml::Hash(_)) {
        return report;
    }

    // Non-short-circuiting: both v14 and new GUI layout run (spec04 §12.1).
    let m1 = migrate_v14_layout(root, &mut report);
    let m2 = migrate_new_gui_layout(root, &mut report);
    report.migrated = m1 || m2;
    report
}

fn migrate_v14_layout(root: &mut Yaml, report: &mut MigrationReport) -> bool {
    let mut m = false;

    // Entries 1..=7 (spec04 §12.3)
    m |= move_property(root, "Debug", "dev.debug", ValueKind::Bool, report);
    m |= move_property(root, "MySQL.Host", "database.host", ValueKind::String, report);
    m |= move_property(root, "MySQL.Port", "database.port", ValueKind::Int, report);
    m |= move_property(
        root,
        "MySQL.Database",
        "database.database",
        ValueKind::String,
        report,
    );
    m |= move_property(
        root,
        "MySQL.Username",
        "database.username",
        ValueKind::String,
        report,
    );
    m |= move_property(
        root,
        "MySQL.Password",
        "database.password",
        ValueKind::String,
        report,
    );
    m |= move_property(
        root,
        "MySQL.ConnectionOptions",
        "database.connectionOptions",
        ValueKind::String,
        report,
    );

    // Entry 8: database type migration (§12.4)
    let mut migrated_db_type = migrate_database_type(root, "database.enabled");
    if !migrated_db_type {
        migrated_db_type = migrate_database_type(root, "MySQL.Enabled");
    }
    m |= migrated_db_type;

    // Entries 9..=39 (spec04 §12.3)
    m |= move_property(
        root,
        "SkinWithoutPerm",
        "commands.forceDefaultPermissions",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "SkinChangeCooldown",
        "commands.skinChangeCooldown",
        ValueKind::Int,
        report,
    );
    m |= move_property(
        root,
        "SkinErrorCooldown",
        "commands.skinErrorCooldown",
        ValueKind::Int,
        report,
    );
    m |= move_property(
        root,
        "EnableCustomHelp",
        "commands.customHelp.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DisablePrefix",
        "messages.disablePrefix",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DefaultSkins.Enabled",
        "storage.defaultSkins.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DefaultSkins.ApplyForPremium",
        "storage.defaultSkins.applyForPremium",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DefaultSkins.Names",
        "storage.defaultSkins.list",
        ValueKind::StringList,
        report,
    );
    m |= move_property(
        root,
        "DisabledSkins.Enabled",
        "commands.disabledSkins.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DisabledSkins.Names",
        "commands.disabledSkins.list",
        ValueKind::StringList,
        report,
    );
    m |= move_property(
        root,
        "NotAllowedCommandServers.Enabled",
        "proxy.notAllowedCommandServers.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "NotAllowedCommandServers.AllowList",
        "proxy.notAllowedCommandServers.allowList",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "NotAllowedCommandServers.IfNoServerBlockCommand",
        "proxy.notAllowedCommandServers.ifNoServerBlockCommand",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "NotAllowedCommandServers.List",
        "proxy.notAllowedCommandServers.list",
        ValueKind::StringList,
        report,
    );
    m |= move_property(
        root,
        "CustomGUI.Enabled",
        "gui.custom.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "CustomGUI.ShowOnlyCustomGUI",
        "gui.custom.onlyShowList",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "CustomGUI.Names",
        "gui.custom.list",
        ValueKind::StringList,
        report,
    );
    m |= move_property(
        root,
        "PerSkinPermissions",
        "commands.perSkinPermissions",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "SkinExpiresAfter",
        "storage.skinExpiresAfter",
        ValueKind::Int,
        report,
    );
    m |= move_property(
        root,
        "NoSkinIfLoginCanceled",
        "login.noSkinIfLoginCanceled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "AlwaysApplyPremium",
        "login.alwaysApplyPremium",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "RestrictSkinUrls.Enabled",
        "commands.restrictSkinUrls.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "RestrictSkinUrls.List",
        "commands.restrictSkinUrls.list",
        ValueKind::StringList,
        report,
    );
    m |= move_property(
        root,
        "MineskinAPIKey",
        "api.mineskinAPIKey",
        ValueKind::String,
        report,
    );
    m |= move_property(
        root,
        "ResourcePackFix",
        "server.resourcePackFix",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DismountPlayerOnSkinUpdate",
        "server.dismountPlayerOnSkinUpdate",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "RemountPlayerOnSkinUpdate",
        "server.remountPlayerOnSkinUpdate",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DismountPassengersOnSkinUpdate",
        "server.dismountPassengersOnSkinUpdate",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DisableOnJoinSkins",
        "advanced.disableOnJoinSkins",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "DisallowAutoUpdateSkin",
        "storage.disallowAutoUpdateSkin",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "EnablePaperJoinListener",
        "advanced.enablePaperJoinListener",
        ValueKind::Bool,
        report,
    );

    // Legacy MySQL table names side-effect (does NOT set `migrated`, spec04 §12.3).
    let is_mysql = get_path(root, "database.type")
        .and_then(Yaml::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("MYSQL"));
    if is_mysql {
        if let Some(skin_table) = get_path(root, "MySQL.SkinTable").and_then(Yaml::as_str) {
            report.legacy_skin_table = Some(skin_table.to_string());
        }
        if let Some(player_table) = get_path(root, "MySQL.PlayerTable").and_then(Yaml::as_str) {
            report.legacy_player_table = Some(player_table.to_string());
        }
    }

    m
}

fn migrate_new_gui_layout(root: &mut Yaml, report: &mut MigrationReport) -> bool {
    let mut m = false;
    m |= move_property(
        root,
        "customGUI.enabled",
        "gui.custom.enabled",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "customGUI.showOnlyCustomGUI",
        "gui.custom.onlyShowList",
        ValueKind::Bool,
        report,
    );
    m |= move_property(
        root,
        "customGUI.list",
        "gui.custom.list",
        ValueKind::StringList,
        report,
    );
    m
}

/// Unconditionally overwrites `database.type` if `old_path` holds a valid boolean (spec04 §12.4).
fn migrate_database_type(root: &mut Yaml, old_path: &str) -> bool {
    let Some(val) = get_path(root, old_path).and_then(Yaml::as_bool) else {
        return false;
    };
    let db_type = if val { "MYSQL" } else { "FILE" };
    set_path(root, "database.type", Yaml::String(db_type.to_string()));
    remove_path(root, old_path);
    true
}

fn move_property(
    root: &mut Yaml,
    old_path: &str,
    new_path: &str,
    kind: ValueKind,
    report: &mut MigrationReport,
) -> bool {
    let Some(old_val) = get_path(root, old_path).cloned() else {
        return false;
    };
    if !matches_kind(&old_val, kind) {
        return false;
    }

    if get_path(root, new_path).is_some() {
        report
            .logs
            .push(format!("Detected deprecated property {old_path}"));
    } else {
        report
            .logs
            .push(format!("Renaming {old_path} to {new_path}"));
        set_path(root, new_path, old_val);
    }
    remove_path(root, old_path);
    true
}

fn matches_kind(val: &Yaml, kind: ValueKind) -> bool {
    match kind {
        ValueKind::Bool => matches!(val, Yaml::Boolean(_)),
        ValueKind::Int => match val {
            Yaml::Integer(_) => true,
            Yaml::Real(s) => s.parse::<f64>().is_ok_and(|f| f.is_finite()),
            _ => false,
        },
        ValueKind::String => matches!(val, Yaml::String(_)),
        ValueKind::StringList => match val {
            Yaml::Array(arr) => arr.iter().all(|item| {
                matches!(
                    item,
                    Yaml::String(_) | Yaml::Integer(_) | Yaml::Real(_) | Yaml::Boolean(_)
                )
            }),
            _ => false,
        },
    }
}

pub(crate) fn get_path<'a>(root: &'a Yaml, path: &str) -> Option<&'a Yaml> {
    let mut cur = root;
    for seg in path.split('.') {
        let Yaml::Hash(map) = cur else {
            return None;
        };
        cur = map.get(&Yaml::String(seg.to_string()))?;
    }
    Some(cur)
}

fn set_path(root: &mut Yaml, path: &str, value: Yaml) {
    let segments: Vec<&str> = path.split('.').collect();
    let Some((&last, parents)) = segments.split_last() else {
        return;
    };

    let mut cur = root;
    for &seg in parents {
        if !matches!(cur, Yaml::Hash(_)) {
            *cur = Yaml::Hash(Hash::new());
        }
        if let Yaml::Hash(map) = cur {
            let key = Yaml::String(seg.to_string());
            if !map.contains_key(&key) || !matches!(map.get(&key), Some(Yaml::Hash(_))) {
                map.insert(key.clone(), Yaml::Hash(Hash::new()));
            }
            if let Some(next) = map.get_mut(&key) {
                cur = next;
            } else {
                return;
            }
        }
    }

    if !matches!(cur, Yaml::Hash(_)) {
        *cur = Yaml::Hash(Hash::new());
    }
    if let Yaml::Hash(map) = cur {
        map.insert(Yaml::String(last.to_string()), value);
    }
}

fn remove_path(root: &mut Yaml, path: &str) {
    let segments: Vec<&str> = path.split('.').collect();
    let Some((&last, parents)) = segments.split_last() else {
        return;
    };
    let mut cur = root;
    for &seg in parents {
        let Yaml::Hash(map) = cur else {
            return;
        };
        let key = Yaml::String(seg.to_string());
        let Some(next) = map.get_mut(&key) else {
            return;
        };
        cur = next;
    }
    if let Yaml::Hash(map) = cur {
        map.remove(&Yaml::String(last.to_string()));
    }
}
