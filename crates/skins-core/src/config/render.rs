//! Commented `config.yml` renderer.
//!
//! Writes only the options that have an effect on Pumpkin (the audit is in
//! `docs/port/config-audit.md`), under SkinsRestorer's key names so its documentation still
//! matches, plus the PumpkinSkins `pumpkin:` section. All values are quoted safely so that
//! `Config::parse(&cfg.render())` round-trips losslessly.

use std::fmt::Write as _;

use super::Config;

impl Config {
    /// Render this configuration to a fully commented `config.yml` string.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(8 * 1024);
        let o = &mut out;

        // Header
        push_banner(o, "##############################");
        push_banner(o, "#   PumpkinSkins config.yml  #");
        push_banner(o, "##############################");
        o.push('\n');
        push_comments(o, 0, &[
            "PumpkinSkins is a skin plugin for the Pumpkin Minecraft server, ported from SkinsRestorer.",
            "This file holds only the options that work on Pumpkin. They keep the SkinsRestorer key names,",
            "so a SkinsRestorer guide that names an option still describes it.",
            "SkinsRestorer settings that only work on Java servers are not read here. A file that still",
            "has them is rewritten once, and the old file is kept next to it as config.yml.backup-<time>.",
            "",
            "/sr reload reloads this file. Options marked \"restart\" need a server restart.",
            "Source, releases and issues: https://github.com/Kuroizawa/PumpkinSkins",
        ]);

        // messages
        o.push('\n');
        push_section(o, "Messages");
        push_comments(o, 0, &[
            "Message language and formatting. The translations are built in;",
            "put your own changes into locales/custom/ in this plugin's data folder.",
        ]);
        o.push_str("messages:\n");
        push_comments(o, 4, &[
            "The language for players. Use an underscore between language and country, e.g. en_US.",
        ]);
        push_str_kv(o, 4, "locale", &self.messages.locale.to_string());
        push_comments(o, 4, &["The language for the server console."]);
        push_str_kv(o, 4, "consoleLocale", &self.messages.console_locale.to_string());
        push_comments(o, 4, &["Removes the plugin prefix from messages."]);
        push_bool_kv(o, 4, "disablePrefix", self.messages.disable_prefix);
        push_comments(o, 4, &[
            "Uses each player's client language when a translation exists.",
            "When false, every player gets messages.locale.",
        ]);
        push_bool_kv(o, 4, "perIssuerLocale", self.messages.per_issuer_locale);
        push_comments(o, 4, &[
            "The date format in messages and the /skins GUI (UTC). Supported letters:",
            "yyyy yy MMMM MMM MM M dd d HH H mm m ss s; text in 'single quotes' is printed as is.",
        ]);
        push_str_kv(o, 4, "dateFormat", &self.messages.date_format);

        // commands
        o.push('\n');
        push_section(o, "Commands");
        push_comments(o, 0, &[
            "Command behaviour. Permissions are named PumpkinSkins:<node>, see the README.",
        ]);
        o.push_str("commands:\n");
        push_comments(o, 4, &[
            "Seconds between two skin changes of a player (0 = no cooldown).",
            "The PumpkinSkins:bypasscooldown permission skips it.",
        ]);
        push_int_kv(o, 4, "skinChangeCooldown", self.commands.skin_change_cooldown);
        push_comments(o, 4, &["Seconds between two /skull requests of a player (0 = no cooldown)."]);
        push_int_kv(o, 4, "skullGetCooldown", self.commands.skull_get_cooldown);
        push_comments(o, 4, &["Cooldown in seconds after a skin or skull request failed."]);
        push_int_kv(o, 4, "skinErrorCooldown", self.commands.skin_error_cooldown);
        push_int_kv(o, 4, "skullErrorCooldown", self.commands.skull_error_cooldown);
        push_comments(o, 4, &[
            "When enabled, /skin url accepts only image URLs that start with an entry of the list.",
        ]);
        o.push_str("    restrictSkinUrls:\n");
        push_bool_kv(o, 8, "enabled", self.commands.restrict_skin_urls.enabled);
        push_list_kv(o, 8, "list", &self.commands.restrict_skin_urls.list);
        push_comments(o, 4, &[
            "When enabled, players cannot use the skins in the list.",
            "The PumpkinSkins:bypassdisabled permission skips the check.",
        ]);
        o.push_str("    disabledSkins:\n");
        push_bool_kv(o, 8, "enabled", self.commands.disabled_skins.enabled);
        push_list_kv(o, 8, "list", &self.commands.disabled_skins.list);
        push_comments(o, 4, &[
            "To use per-skin permissions you must accept these rules:",
            "- Players must not pay to use their own skin.",
            "- Do not replace player skins with Steve to require payment.",
            "- You can charge for custom skins that you provide.",
            "If you accept them, set this value to: 'I will follow the rules'",
        ]);
        push_str_kv(o, 4, "perSkinPermissionsConsent", &self.commands.per_skin_permissions_consent);
        push_comments(o, 4, &[
            "Requires the permission PumpkinSkins:skin.<name> for each skin (e.g. PumpkinSkins:skin.notch).",
            "PumpkinSkins:ownskin lets players use /skin set <their own name>.",
            "Needs commands.perSkinPermissionsConsent.",
        ]);
        push_bool_kv(o, 4, "perSkinPermissions", self.commands.per_skin_permissions);
        push_comments(o, 4, &[
            "How many skins each player's history keeps (used by /skin undo). 0 disables the history.",
        ]);
        push_int_kv(o, 4, "maxHistoryLength", self.commands.max_history_length);
        push_comments(o, 4, &[
            "How many favourite skins each player can keep (/skin favourite). 0 disables favourites.",
        ]);
        push_int_kv(o, 4, "maxFavouriteLength", self.commands.max_favourite_length);
        o.push_str("    customHelp:\n");
        push_comments(o, 8, &[
            "Replaces the help that /skin without arguments shows with the message below.",
        ]);
        push_bool_kv(o, 8, "enabled", self.commands.custom_help.enabled);
        push_comments(o, 8, &["MiniMessage format."]);
        push_list_kv(o, 8, "message", &self.commands.custom_help.message);
        push_comments(o, 4, &[
            "Do not register /skin, /skull or /skins (for example when another plugin provides them).",
            "Restart the server after changing these.",
        ]);
        push_bool_kv(o, 4, "disableSkinCommand", self.commands.disable_skin_command);
        push_bool_kv(o, 4, "disableSkullCommand", self.commands.disable_skull_command);
        push_bool_kv(o, 4, "disableGUICommand", self.commands.disable_gui_command);

        // gui
        o.push('\n');
        push_comments(o, 0, &["The skins shown in the /skins GUI."]);
        o.push_str("gui:\n");
        push_comments(o, 4, &[
            "Texture hash of the head shown for skins a player may not use",
            "(the last part of the texture URL; /sr info skin <name> shows it).",
        ]);
        push_str_kv(o, 4, "notUnlockedSkin", &self.gui.not_unlocked_skin);
        render_gui_section(o, "custom", "custom skins (created with /sr createcustom)", &self.gui.custom);
        render_gui_section(o, "players", "player skins", &self.gui.players);
        render_gui_section(o, "recommendations", "recommended skins", &self.gui.recommendations);

        // storage
        o.push('\n');
        push_section(o, "Storage");
        push_comments(o, 0, &[
            "Skins and player data are stored as files in this plugin's data folder.",
            "",
            "Default skins are given to players who have not chosen a skin. With applyForPremium: false,",
            "players with a Mojang account keep their own skin. Several entries: one is picked at",
            "random; \"<random>\" picks a random recommended skin.",
        ]);
        o.push_str("storage:\n");
        o.push_str("    defaultSkins:\n");
        push_bool_kv(o, 8, "enabled", self.storage.default_skins.enabled);
        push_bool_kv(o, 8, "applyForPremium", self.storage.default_skins.apply_for_premium);
        push_list_kv(o, 8, "list", &self.storage.default_skins.list);
        push_comments(o, 4, &[
            "When true, stored skins are never refreshed from Mojang; players run /skin update.",
        ]);
        push_bool_kv(o, 4, "disallowAutoUpdateSkin", self.storage.disallow_auto_update_skin);
        push_comments(o, 4, &[
            "Minutes a player skin stays cached (0 = ask Mojang every time).",
            "Low values mean more requests and can hit Mojang's rate limits.",
        ]);
        push_int_kv(o, 4, "skinExpiresAfter", self.storage.skin_expires_after);
        push_comments(o, 4, &["Minutes a name -> UUID lookup stays cached (0 = ask every time)."]);
        push_int_kv(o, 4, "uuidExpiresAfter", self.storage.uuid_expires_after);

        // server
        o.push('\n');
        push_section(o, "Server");
        o.push_str("server:\n");
        push_comments(o, 4, &[
            "Takes a riding player off their mount before the skin refresh (avoids desync).",
        ]);
        push_bool_kv(o, 4, "dismountPlayerOnSkinUpdate", self.server.dismount_player_on_skin_update);
        push_comments(o, 4, &[
            "Puts the player back on the mount afterwards. Needs dismountPlayerOnSkinUpdate.",
        ]);
        push_bool_kv(o, 4, "remountPlayerOnSkinUpdate", self.server.remount_player_on_skin_update);
        push_comments(o, 4, &["Takes passengers off the player before the skin refresh."]);
        push_bool_kv(
            o,
            4,
            "dismountPassengersOnSkinUpdate",
            self.server.dismount_passengers_on_skin_update,
        );
        o.push_str("    sound:\n");
        push_comments(o, 8, &["Plays a sound to the player when /skin changed their skin."]);
        push_bool_kv(o, 8, "enabled", self.server.sound.enabled);
        push_comments(o, 8, &[
            "Format: SOUND_NAME, volume, pitch. A Bukkit-style name (ENTITY_PLAYER_TELEPORT) or a",
            "Minecraft sound id (minecraft:entity.player.teleport) both work.",
        ]);
        push_str_kv(o, 8, "value", &self.server.sound.value);
        o.push_str("    proxyMode:\n");
        push_comments(o, 8, &[
            "Backend mode for a Velocity or BungeeCord network that runs SkinsRestorer on the proxy:",
            "the proxy sets the skins and this server only applies them (no /skin commands here).",
            "ENABLED or DISABLED. AUTO cannot ask Pumpkin whether it runs behind a proxy, so it means",
            "DISABLED unless the file enableProxyMode.txt exists in the data folder. Restart after changing.",
        ]);
        push_str_kv(o, 8, "detection", self.server.proxy_mode.detection.as_str());

        // login
        o.push('\n');
        o.push_str("login:\n");
        push_comments(o, 4, &[
            "Skips the skin of a player whose login another plugin (e.g. an anti-bot) cancelled.",
        ]);
        push_bool_kv(o, 4, "noSkinIfLoginCanceled", self.login.no_skin_if_login_canceled);
        push_comments(o, 4, &[
            "On an online-mode server, applies a stored skin to players with a paid account too.",
        ]);
        push_bool_kv(o, 4, "alwaysApplyPremium", self.login.always_apply_premium);
        o.push_str("    offlineModeWarning:\n");
        push_comments(o, 8, &[
            "On an offline-mode server, tells each player once that some launchers replace skins",
            "on their side. Players hide it with /skin notification ignore-cracked-client.",
        ]);
        push_bool_kv(o, 8, "enabled", self.login.offline_mode_warning_enabled);

        // api
        o.push('\n');
        o.push_str("api:\n");
        push_comments(o, 4, &[
            "MineSkin turns image URLs (/skin url) into signed skins. An API key is optional and gives",
            "faster requests; get one at https://mineskin.org/apikey. Never share it.",
        ]);
        push_str_kv(o, 4, "mineskinAPIKey", &self.api.mineskin_api_key);
        push_comments(o, 4, &["Keeps skins generated through MineSkin out of its public gallery."]);
        push_bool_kv(o, 4, "mineskinSecretSkins", self.api.mineskin_secret_skins);
        push_comments(o, 4, &[
            "Downloads the list of recommended skins (/skin random, the /skins GUI).",
            "When false, /skin random does not work.",
        ]);
        push_bool_kv(o, 4, "fetchRecommendedSkins", self.api.fetch_recommended_skins);
        push_comments(o, 4, &[
            "Mojang name lookups are sent in batches of up to 10; a batch waits at most this many seconds.",
        ]);
        push_int_kv(o, 4, "mojangBatchWindowSeconds", self.api.mojang_batch_window_seconds);
        push_comments(o, 4, &[
            "Takes player skins from Ely.by instead of Mojang. Only for servers that use Ely.by accounts.",
        ]);
        push_bool_kv(o, 4, "elyByEnabled", self.api.ely_by_enabled);

        // advanced
        o.push('\n');
        push_section(o, "Advanced");
        push_comments(o, 0, &["Change these only to solve a specific problem."]);
        o.push_str("advanced:\n");
        push_comments(o, 4, &[
            "When true, no skin is applied when players join (another plugin runs /skin apply).",
        ]);
        push_bool_kv(o, 4, "disableOnJoinSkins", self.advanced.disable_on_join_skins);
        push_comments(o, 4, &[
            "When true, the plugin makes no network connections at all (Mojang, MineSkin, Ely.by,",
            "recommended skins, update check); only skins already stored can be used.",
        ]);
        push_bool_kv(o, 4, "noConnections", self.advanced.no_connections);
        push_comments(o, 4, &[
            "Shows the skin's head in chat messages (<skin_head>). Clients before Minecraft 26.1,",
            "admitted by a version plugin, see the word player_sprite there instead.",
        ]);
        push_bool_kv(o, 4, "playerHeadChatObjects", self.advanced.player_head_chat_objects);

        // dev
        o.push('\n');
        o.push_str("dev:\n");
        push_comments(o, 4, &[
            "/sr status also lists the checks that succeeded, not only the failed ones.",
        ]);
        push_bool_kv(o, 4, "debug", self.dev.debug);

        // pumpkin
        o.push('\n');
        push_section(o, "Pumpkin");
        push_comments(o, 0, &["Options of PumpkinSkins itself (SkinsRestorer has no such section)."]);
        o.push_str("pumpkin:\n");
        push_comments(o, 4, &[
            "A player sees their own new skin only after reconnecting.",
            "TRANSFER reconnects them automatically (needs accepts_transfers = true in pumpkin.toml);",
            "NOTICE only tells them to rejoin. Without a usable host TRANSFER falls back to NOTICE.",
            "RESPAWN (experimental) replaces their own tab entry during the world round trip, so",
            "they see the new skin without reconnecting; a client not on Minecraft 26.4 gets NOTICE.",
        ]);
        push_str_kv(o, 4, "selfRefresh", self.pumpkin.self_refresh.as_str());
        push_comments(o, 4, &[
            "Host for TRANSFER. Empty: the address the player connected with.",
        ]);
        push_str_kv(o, 4, "transferHost", &self.pumpkin.transfer_host);
        push_comments(o, 4, &[
            "Port for TRANSFER. 0: the port this server listens on. Set it (1-65535) only when",
            "players reach the server on another port (port forwarding, a proxy in front).",
        ]);
        push_int_kv(o, 4, "transferPort", self.pumpkin.transfer_port);
        push_comments(o, 4, &[
            "The empty world the plugin creates for refreshing a skin for the other players",
            "(the player is moved there and straight back). Restart after changing.",
        ]);
        push_str_kv(o, 4, "limboWorld", &self.pumpkin.limbo_world);
        out
    }
}

fn render_gui_section(out: &mut String, key: &str, what: &str, s: &super::GuiSectionConfig) {
    let _ = writeln!(out, "    {key}:");
    push_comments(out, 8, &[&format!("Shows {what} in the /skins GUI.")]);
    push_bool_kv(out, 8, "enabled", s.enabled);
    push_comments(out, 8, &["Position of this group relative to the other groups."]);
    push_int_kv(out, 8, "index", s.index);
    push_comments(out, 8, &["When true, only the entries of the list below are shown."]);
    push_bool_kv(out, 8, "onlyShowList", s.only_show_list);
    push_list_kv(out, 8, "list", &s.list);
}

fn push_section(out: &mut String, title: &str) {
    let bar = "#".repeat(title.len().saturating_add(4));
    push_banner(out, &bar);
    let _ = writeln!(out, "# {title} #");
    push_banner(out, &bar);
    out.push('\n');
}

fn push_comments(out: &mut String, indent: usize, lines: &[&str]) {
    for line in lines {
        push_comment(out, indent, line);
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

fn push_banner(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

fn push_comment(out: &mut String, indent: usize, text: &str) {
    push_indent(out, indent);
    if text.is_empty() {
        out.push_str("#\n");
    } else {
        out.push_str("# ");
        out.push_str(text);
        out.push('\n');
    }
}

fn push_bool_kv(out: &mut String, indent: usize, key: &str, value: bool) {
    push_indent(out, indent);
    let _ = writeln!(out, "{key}: {value}");
}

fn push_int_kv(out: &mut String, indent: usize, key: &str, value: i32) {
    push_indent(out, indent);
    let _ = writeln!(out, "{key}: {value}");
}

fn push_str_kv(out: &mut String, indent: usize, key: &str, value: &str) {
    push_indent(out, indent);
    let _ = writeln!(out, "{key}: {}", format_yaml_string(value));
}

fn push_list_kv(out: &mut String, indent: usize, key: &str, values: &[String]) {
    push_indent(out, indent);
    if values.is_empty() {
        let _ = writeln!(out, "{key}: []");
        return;
    }
    let _ = writeln!(out, "{key}:");
    for item in values {
        push_indent(out, indent);
        let _ = writeln!(out, "- {}", format_yaml_string(item));
    }
}

/// Format a string scalar so `yaml-rust2` parses it back as the exact same `Yaml::String`.
pub(crate) fn format_yaml_string(s: &str) -> String {
    if can_emit_plain(s) {
        return s.to_string();
    }
    if !s.chars().any(|c| c.is_control() || c == '\u{0085}' || c == '\u{2028}' || c == '\u{2029}') {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('\'');
        for ch in s.chars() {
            if ch == '\'' {
                out.push_str("''");
            } else {
                out.push(ch);
            }
        }
        out.push('\'');
        return out;
    }
    // Control characters or line separators: double-quoted YAML with escapes.
    let mut out = String::with_capacity(s.len() + 4);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() || c == '\u{0085}' || c == '\u{2028}' || c == '\u{2029}' => {
                let code = u32::from(c);
                if code <= 0xFFFF {
                    let _ = write!(out, "\\u{code:04X}");
                } else {
                    let _ = write!(out, "\\U{code:08X}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn can_emit_plain(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let Some(first) = s.chars().next() else {
        return false;
    };
    let Some(last) = s.chars().next_back() else {
        return false;
    };
    if first.is_whitespace() || last.is_whitespace() || last == ':' {
        return false;
    }
    if matches!(
        first,
        '-' | '?'
            | ':'
            | ','
            | '['
            | ']'
            | '{'
            | '}'
            | '#'
            | '&'
            | '*'
            | '!'
            | '|'
            | '>'
            | '\''
            | '"'
            | '%'
            | '@'
            | '`'
            | '<'
    ) {
        return false;
    }
    if s.contains(": ")
        || s.contains(" #")
        || s.contains('\t')
        || s.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\'' | '"' | '\\' | '[' | ']' | '{' | '}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
                )
        })
    {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "true"
            | "false"
            | "null"
            | "~"
            | "y"
            | "n"
            | "yes"
            | "no"
            | "on"
            | "off"
            | ".inf"
            | "+.inf"
            | "-.inf"
            | ".nan"
    ) {
        return false;
    }
    if s.parse::<i64>().is_ok()
        || s.parse::<f64>().is_ok()
        || lower.starts_with("0x")
        || lower.starts_with("0o")
    {
        return false;
    }
    true
}
