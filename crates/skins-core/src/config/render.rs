//! Commented `config.yml` renderer (spec04 §2, §3–§11, and Plan D5–D6).
//!
//! Produces a valid YAML file containing the verbatim SkinsRestorer header,
//! per-section and per-key comments, the PumpkinSkins `pumpkin:` section, and
//! the SkinsRestorer footer. All values are quoted safely so that
//! `Config::parse(&cfg.render())` round-trips losslessly.

use std::fmt::Write as _;

use super::Config;

impl Config {
    /// Render this configuration to a fully commented `config.yml` string.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(12 * 1024);

        // Header (CommentsConfig.java)
        push_banner(&mut out, "##################################");
        push_banner(&mut out, "#      SkinsRestorer config      #");
        push_banner(&mut out, "##################################");
        out.push('\n');
        push_comment(&mut out, 0, "Thank you for using SkinsRestorer.");
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "Read the installation guide before you request support:",
        );
        push_comment(&mut out, 0, "https://skinsrestorer.net/docs/installation");
        out.push('\n');
        push_comment(&mut out, 0, "Configuration guides:");
        push_comment(
            &mut out,
            0,
            "General configuration: https://skinsrestorer.net/docs/configuration",
        );
        push_comment(
            &mut out,
            0,
            "Commands and permissions: https://skinsrestorer.net/docs/configuration/commands-permissions",
        );
        push_comment(
            &mut out,
            0,
            "Translations and messages: https://skinsrestorer.net/docs/configuration/locale-translations",
        );
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "If you have a problem, read the troubleshooting guide:",
        );
        push_comment(
            &mut out,
            0,
            "https://skinsrestorer.net/docs/troubleshooting",
        );
        push_comment(
            &mut out,
            0,
            "For more support, join the Discord server: https://skinsrestorer.net/discord",
        );
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "Installation guide: https://skinsrestorer.net/docs/installation",
        );
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "WARNING: Proxy networks require SkinsRestorer on the proxy and every backend server.",
        );
        push_comment(
            &mut out,
            0,
            "Configure every backend server to accept connections from the proxy.",
        );
        push_comment(
            &mut out,
            0,
            "Use the same SkinsRestorer configuration on each proxy and backend server.",
        );
        push_comment(
            &mut out,
            0,
            "Proxy installation guide: https://skinsrestorer.net/docs/installation",
        );

        // 1. messages (MessageConfig.java)
        out.push('\n');
        push_banner(&mut out, "##########");
        push_banner(&mut out, "# Locale #");
        push_banner(&mut out, "##########");
        out.push('\n');
        push_comment(&mut out, 0, "Controls message languages and formatting.");
        push_comment(
            &mut out,
            0,
            "Translation guide: https://skinsrestorer.net/docs/configuration/locale-translations",
        );
        out.push_str("messages:\n");
        push_comment(
            &mut out,
            4,
            "The default locale code for player messages and commands.",
        );
        push_comment(
            &mut out,
            4,
            "Use an underscore between the language and country codes. Example: en_US",
        );
        push_str_kv(&mut out, 4, "locale", &self.messages.locale.to_string());
        push_comment(
            &mut out,
            4,
            "The locale code for console messages and commands.",
        );
        push_comment(
            &mut out,
            4,
            "This value can differ from the player locale.",
        );
        push_comment(
            &mut out,
            4,
            "Support is primarily available in English, so the default value is recommended.",
        );
        push_comment(
            &mut out,
            4,
            "Use an underscore between the language and country codes. Example: en_US",
        );
        push_str_kv(
            &mut out,
            4,
            "consoleLocale",
            &self.messages.console_locale.to_string(),
        );
        push_comment(
            &mut out,
            4,
            "Removes the SkinsRestorer prefix from messages.",
        );
        push_bool_kv(&mut out, 4, "disablePrefix", self.messages.disable_prefix);
        push_comment(
            &mut out,
            4,
            "Uses each player's client locale when a translation is available.",
        );
        push_comment(
            &mut out,
            4,
            "When disabled, all players use messages.locale.",
        );
        push_bool_kv(
            &mut out,
            4,
            "perIssuerLocale",
            self.messages.per_issuer_locale,
        );
        push_comment(
            &mut out,
            4,
            "The date format for plugin messages. Format reference:",
        );
        push_comment(
            &mut out,
            4,
            "https://docs.oracle.com/en/java/javase/17/docs/api/java.base/java/time/format/DateTimeFormatter.html",
        );
        push_str_kv(&mut out, 4, "dateFormat", &self.messages.date_format);

        // 2. database (DatabaseConfig.java)
        out.push('\n');
        push_banner(&mut out, "############");
        push_banner(&mut out, "# Database #");
        push_banner(&mut out, "############");
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "Database storage is useful for large networks that share many skins.",
        );
        push_comment(
            &mut out,
            0,
            "Set database.type to FILE, MYSQL, or POSTGRESQL.",
        );
        push_comment(
            &mut out,
            0,
            "Make sure that the database user has the required permissions.",
        );
        push_comment(
            &mut out,
            0,
            "If you use certificate or SSL authentication, set database.connectionOptions.",
        );
        push_comment(
            &mut out,
            0,
            "If you do not use SSL, change sslMode=trust to sslMode=disable.",
        );
        out.push_str("database:\n");
        push_comment(
            &mut out,
            4,
            "Selects the storage type. Valid values are FILE, MYSQL, and POSTGRESQL.",
        );
        push_str_kv(&mut out, 4, "type", self.database.db_type.as_str());
        push_str_kv(&mut out, 4, "host", &self.database.host);
        push_int_kv(&mut out, 4, "port", self.database.port);
        push_str_kv(&mut out, 4, "database", &self.database.database);
        push_str_kv(&mut out, 4, "username", &self.database.username);
        push_str_kv(&mut out, 4, "password", &self.database.password);
        push_int_kv(&mut out, 4, "maxPoolSize", self.database.max_pool_size);
        push_str_kv(&mut out, 4, "tablePrefix", &self.database.table_prefix);
        push_str_kv(
            &mut out,
            4,
            "connectionOptions",
            &self.database.connection_options,
        );

        // 3. commands (CommandConfig.java)
        out.push('\n');
        push_banner(&mut out, "############");
        push_banner(&mut out, "# Commands #");
        push_banner(&mut out, "############");
        out.push('\n');
        push_comment(&mut out, 0, "Controls command behavior.");
        push_comment(
            &mut out,
            0,
            "Command and permission guide: https://skinsrestorer.net/docs/configuration/commands-permissions",
        );
        out.push_str("commands:\n");
        push_comment(
            &mut out,
            4,
            "The 'skinsrestorer.player' permission grants access to player commands.",
        );
        push_comment(
            &mut out,
            4,
            "When enabled, SkinsRestorer grants this permission to all players.",
        );
        push_comment(
            &mut out,
            4,
            "When disabled, grant the permission through your permission plugin.",
        );
        push_comment(
            &mut out,
            4,
            "SkinsRestorer ignores this option on platforms that support default permissions.",
        );
        push_bool_kv(
            &mut out,
            4,
            "forceDefaultPermissions",
            self.commands.force_default_permissions,
        );
        push_comment(&mut out, 4, "The cooldown, in seconds, between skin changes.");
        push_comment(&mut out, 4, "A value of 0 disables the cooldown.");
        push_comment(
            &mut out,
            4,
            "Skin errors use commands.skinErrorCooldown instead.",
        );
        push_comment(
            &mut out,
            4,
            "The 'skinsrestorer.bypasscooldown' permission bypasses this cooldown.",
        );
        push_int_kv(
            &mut out,
            4,
            "skinChangeCooldown",
            self.commands.skin_change_cooldown,
        );
        push_comment(
            &mut out,
            4,
            "The cooldown, in seconds, between skull requests.",
        );
        push_comment(&mut out, 4, "A value of 0 disables the cooldown.");
        push_comment(
            &mut out,
            4,
            "Skull errors use commands.skullErrorCooldown instead.",
        );
        push_comment(
            &mut out,
            4,
            "The 'skinsrestorer.bypasscooldown' permission bypasses this cooldown.",
        );
        push_int_kv(
            &mut out,
            4,
            "skullGetCooldown",
            self.commands.skull_get_cooldown,
        );
        push_int_kv(
            &mut out,
            4,
            "skinErrorCooldown",
            self.commands.skin_error_cooldown,
        );
        push_int_kv(
            &mut out,
            4,
            "skullErrorCooldown",
            self.commands.skull_error_cooldown,
        );
        push_comment(
            &mut out,
            4,
            "When enabled, /skin url accepts URLs only from domains in this list.",
        );
        push_comment(
            &mut out,
            4,
            "Use this option to restrict skins to trusted image hosts.",
        );
        out.push_str("    restrictSkinUrls:\n");
        push_bool_kv(
            &mut out,
            8,
            "enabled",
            self.commands.restrict_skin_urls.enabled,
        );
        push_list_kv(&mut out, 8, "list", &self.commands.restrict_skin_urls.list);
        push_comment(&mut out, 4, "Players cannot use skins in this list.");
        push_comment(
            &mut out,
            4,
            "The 'skinsrestorer.bypassdisabled' permission bypasses this restriction.",
        );
        out.push_str("    disabledSkins:\n");
        push_bool_kv(&mut out, 8, "enabled", self.commands.disabled_skins.enabled);
        push_list_kv(&mut out, 8, "list", &self.commands.disabled_skins.list);
        push_comment(
            &mut out,
            4,
            "To enable per-skin permissions, you must accept these rules:",
        );
        push_comment(
            &mut out,
            4,
            "- Players must not pay to use their own skin.",
        );
        push_comment(
            &mut out,
            4,
            "- Do not replace player skins with Steve to require payment.",
        );
        push_comment(
            &mut out,
            4,
            "- You can charge for custom skins that you provide.",
        );
        push_comment(
            &mut out,
            4,
            "If you accept these rules, set this value to: 'I will follow the rules'",
        );
        push_str_kv(
            &mut out,
            4,
            "perSkinPermissionsConsent",
            &self.commands.per_skin_permissions_consent,
        );
        push_comment(&mut out, 4, "Enables permissions for individual skins.");
        push_comment(
            &mut out,
            4,
            "Examples: skinsrestorer.skin.xknat and skinsrestorer.skin.Pistonmaster",
        );
        push_comment(
            &mut out,
            4,
            "The 'skinsrestorer.ownskin' permission lets players use /skin set <their own name>.",
        );
        push_comment(
            &mut out,
            4,
            "Configure the required permissions before you enable this option.",
        );
        push_comment(
            &mut out,
            4,
            "You must also accept the rules in commands.perSkinPermissionsConsent.",
        );
        push_bool_kv(
            &mut out,
            4,
            "perSkinPermissions",
            self.commands.per_skin_permissions,
        );
        push_comment(
            &mut out,
            4,
            "The maximum number of skins in each player's history.",
        );
        push_comment(&mut out, 4, "The /skin undo command uses this history.");
        push_comment(&mut out, 4, "A value of 0 disables skin history.");
        push_int_kv(
            &mut out,
            4,
            "maxHistoryLength",
            self.commands.max_history_length,
        );
        push_comment(
            &mut out,
            4,
            "The maximum number of favourite skins for each player.",
        );
        push_comment(&mut out, 4, "The /skin favourite command uses this limit.");
        push_comment(&mut out, 4, "A value of 0 disables favourites.");
        push_int_kv(
            &mut out,
            4,
            "maxFavouriteLength",
            self.commands.max_favourite_length,
        );
        out.push_str("    customHelp:\n");
        push_comment(
            &mut out,
            8,
            "Replaces the translated /skin help message with a custom message.",
        );
        push_comment(
            &mut out,
            8,
            "This option changes only the message for /skin without arguments.",
        );
        push_comment(
            &mut out,
            8,
            "It does not change error messages or subcommand help.",
        );
        push_bool_kv(&mut out, 8, "enabled", self.commands.custom_help.enabled);
        push_comment(
            &mut out,
            8,
            "The custom message for /skin without arguments.",
        );
        push_list_kv(&mut out, 8, "message", &self.commands.custom_help.message);
        push_comment(&mut out, 4, "WARNING:");
        push_comment(
            &mut out,
            4,
            "This option prevents SkinsRestorer from registering the /skin command.",
        );
        push_comment(
            &mut out,
            4,
            "Enable it only when another plugin provides /skin or when you do not want this command.",
        );
        push_comment(
            &mut out,
            4,
            "Restart the server after you change this option.",
        );
        push_bool_kv(
            &mut out,
            4,
            "disableSkinCommand",
            self.commands.disable_skin_command,
        );
        push_comment(&mut out, 4, "WARNING:");
        push_comment(
            &mut out,
            4,
            "This option prevents SkinsRestorer from registering the /skull command.",
        );
        push_comment(
            &mut out,
            4,
            "Enable it only when another plugin provides /skull or when you do not want this command.",
        );
        push_comment(
            &mut out,
            4,
            "Restart the server after you change this option.",
        );
        push_bool_kv(
            &mut out,
            4,
            "disableSkullCommand",
            self.commands.disable_skull_command,
        );
        push_comment(&mut out, 4, "WARNING:");
        push_comment(
            &mut out,
            4,
            "This option prevents SkinsRestorer from registering the /skins command.",
        );
        push_comment(
            &mut out,
            4,
            "Enable it only when another plugin provides /skins or when you do not want the GUI command.",
        );
        push_comment(
            &mut out,
            4,
            "Restart the server after you change this option.",
        );
        push_bool_kv(
            &mut out,
            4,
            "disableGUICommand",
            self.commands.disable_gui_command,
        );

        // 4. gui (GUIConfig.java)
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "Controls the skins that appear in the /skins GUI.",
        );
        out.push_str("gui:\n");
        push_comment(
            &mut out,
            4,
            "The placeholder skin for locked entries in the /skins GUI.",
        );
        push_comment(
            &mut out,
            4,
            "Enter the final part of the skin texture URL.",
        );
        push_comment(
            &mut out,
            4,
            "Use /sr info skin <skinName> to get the texture URL.",
        );
        push_str_kv(&mut out, 4, "notUnlockedSkin", &self.gui.not_unlocked_skin);
        push_comment(&mut out, 4, "Controls custom skins in the /skins GUI.");
        out.push_str("    custom:\n");
        push_comment(&mut out, 8, "Shows custom skins in the /skins GUI.");
        push_bool_kv(&mut out, 8, "enabled", self.gui.custom.enabled);
        push_comment(
            &mut out,
            8,
            "Sets the position of custom skins relative to other skin types.",
        );
        push_int_kv(&mut out, 8, "index", self.gui.custom.index);
        push_comment(&mut out, 8, "Shows only the custom skins in gui.custom.list.");
        push_bool_kv(&mut out, 8, "onlyShowList", self.gui.custom.only_show_list);
        push_comment(
            &mut out,
            8,
            "The custom skins to show when gui.custom.onlyShowList is enabled.",
        );
        push_list_kv(&mut out, 8, "list", &self.gui.custom.list);
        push_comment(&mut out, 4, "Controls player skins in the /skins GUI.");
        out.push_str("    players:\n");
        push_comment(&mut out, 8, "Shows player skins in the /skins GUI.");
        push_bool_kv(&mut out, 8, "enabled", self.gui.players.enabled);
        push_comment(
            &mut out,
            8,
            "Sets the position of player skins relative to other skin types.",
        );
        push_int_kv(&mut out, 8, "index", self.gui.players.index);
        push_comment(
            &mut out,
            8,
            "Shows only the player skins in gui.players.list.",
        );
        push_bool_kv(
            &mut out,
            8,
            "onlyShowList",
            self.gui.players.only_show_list,
        );
        push_comment(
            &mut out,
            8,
            "The player skins to show when gui.players.onlyShowList is enabled.",
        );
        push_list_kv(&mut out, 8, "list", &self.gui.players.list);
        push_comment(
            &mut out,
            4,
            "Controls recommended skins in the /skins GUI.",
        );
        out.push_str("    recommendations:\n");
        push_comment(&mut out, 8, "Shows recommended skins in the /skins GUI.");
        push_bool_kv(&mut out, 8, "enabled", self.gui.recommendations.enabled);
        push_comment(
            &mut out,
            8,
            "Sets the position of recommended skins relative to other skin types.",
        );
        push_int_kv(&mut out, 8, "index", self.gui.recommendations.index);
        push_comment(
            &mut out,
            8,
            "Shows only the recommended skins in gui.recommendations.list.",
        );
        push_bool_kv(
            &mut out,
            8,
            "onlyShowList",
            self.gui.recommendations.only_show_list,
        );
        push_comment(
            &mut out,
            8,
            "The recommended skins to show when gui.recommendations.onlyShowList is enabled.",
        );
        push_list_kv(&mut out, 8, "list", &self.gui.recommendations.list);

        // 5. storage (StorageConfig.java)
        out.push('\n');
        push_banner(&mut out, "###########");
        push_banner(&mut out, "# Storage #");
        push_banner(&mut out, "###########");
        out.push('\n');
        push_comment(&mut out, 0, "Controls stored skins and cache durations.");
        out.push('\n');
        push_comment(&mut out, 0, "Default skins:");
        push_comment(
            &mut out,
            0,
            "When applyForPremium is false, default skins apply only to players without a custom skin.",
        );
        push_comment(
            &mut out,
            0,
            "If the list contains multiple skins, SkinsRestorer selects one at random.",
        );
        push_comment(
            &mut out,
            0,
            "Use \"<random>\" to select a random recommended skin.",
        );
        push_comment(
            &mut out,
            0,
            "Skins from image URLs are cached and do not update automatically.",
        );
        out.push_str("storage:\n");
        out.push_str("    defaultSkins:\n");
        push_bool_kv(&mut out, 8, "enabled", self.storage.default_skins.enabled);
        push_bool_kv(
            &mut out,
            8,
            "applyForPremium",
            self.storage.default_skins.apply_for_premium,
        );
        push_list_kv(&mut out, 8, "list", &self.storage.default_skins.list);
        push_comment(&mut out, 4, "WARNING:");
        push_comment(
            &mut out,
            4,
            "When enabled, stored skins do not update automatically.",
        );
        push_comment(
            &mut out,
            4,
            "Players must run /skin update to get a newer skin.",
        );
        push_bool_kv(
            &mut out,
            4,
            "disallowAutoUpdateSkin",
            self.storage.disallow_auto_update_skin,
        );
        push_comment(&mut out, 4, "The skin cache duration, in minutes.");
        push_comment(
            &mut out,
            4,
            "A value of 0 requests the skin from Mojang every time.",
        );
        push_comment(
            &mut out,
            4,
            "Lower values increase API requests and can cause rate limits on large servers.",
        );
        push_int_kv(
            &mut out,
            4,
            "skinExpiresAfter",
            self.storage.skin_expires_after,
        );
        push_comment(&mut out, 4, "The player UUID cache duration, in minutes.");
        push_comment(
            &mut out,
            4,
            "A value of 0 requests the UUID from Mojang every time.",
        );
        push_comment(
            &mut out,
            4,
            "Lower values increase API requests and can cause rate limits on large servers.",
        );
        push_int_kv(
            &mut out,
            4,
            "uuidExpiresAfter",
            self.storage.uuid_expires_after,
        );

        // 6. proxy (ProxyConfig.java)
        out.push('\n');
        push_banner(&mut out, "#########");
        push_banner(&mut out, "# Proxy #");
        push_banner(&mut out, "#########");
        out.push('\n');
        push_comment(&mut out, 0, "Controls behavior for proxy networks.");
        out.push_str("proxy:\n");
        push_comment(
            &mut out,
            4,
            "Restricts SkinsRestorer commands on selected backend servers.",
        );
        push_comment(
            &mut out,
            4,
            "These options apply only to proxy networks such as BungeeCord and Velocity.",
        );
        out.push_str("    notAllowedCommandServers:\n");
        push_comment(
            &mut out,
            8,
            "Enables command restrictions for backend servers.",
        );
        push_bool_kv(
            &mut out,
            8,
            "enabled",
            self.proxy.not_allowed_command_servers.enabled,
        );
        push_comment(
            &mut out,
            8,
            "Blocks SkinsRestorer commands until the player joins a backend server.",
        );
        push_bool_kv(
            &mut out,
            8,
            "ifNoServerBlockCommand",
            self.proxy
                .not_allowed_command_servers
                .if_no_server_block_command,
        );
        push_comment(
            &mut out,
            8,
            "When false, commands are blocked on servers in the list.",
        );
        push_comment(
            &mut out,
            8,
            "When true, commands are allowed only on servers in the list.",
        );
        push_bool_kv(
            &mut out,
            8,
            "allowList",
            self.proxy.not_allowed_command_servers.allow_list,
        );
        push_comment(
            &mut out,
            8,
            "The backend servers controlled by proxy.notAllowedCommandServers.allowList.",
        );
        push_list_kv(
            &mut out,
            8,
            "list",
            &self.proxy.not_allowed_command_servers.list,
        );

        // 7. server (ServerConfig.java)
        out.push('\n');
        push_banner(&mut out, "##########");
        push_banner(&mut out, "# Server #");
        push_banner(&mut out, "##########");
        out.push('\n');
        push_comment(&mut out, 0, "Controls server behavior.");
        out.push_str("server:\n");
        push_comment(
            &mut out,
            4,
            "Reapplies a player's skin after a server resource pack loads or fails.",
        );
        push_comment(
            &mut out,
            4,
            "Resource-pack changes can reset player skins. Disable this option only if another plugin handles the reset.",
        );
        push_bool_kv(&mut out, 4, "resourcePackFix", self.server.resource_pack_fix);
        push_comment(
            &mut out,
            4,
            "Dismounts a mounted or seated player before a skin update.",
        );
        push_comment(&mut out, 4, "This action prevents synchronization problems.");
        push_bool_kv(
            &mut out,
            4,
            "dismountPlayerOnSkinUpdate",
            self.server.dismount_player_on_skin_update,
        );
        push_comment(&mut out, 4, "Remounts a player after the skin update.");
        push_comment(
            &mut out,
            4,
            "This option requires server.dismountPlayerOnSkinUpdate.",
        );
        push_comment(
            &mut out,
            4,
            "Disable it only if a ride or sit plugin manages the player's mount.",
        );
        push_bool_kv(
            &mut out,
            4,
            "remountPlayerOnSkinUpdate",
            self.server.remount_player_on_skin_update,
        );
        push_comment(
            &mut out,
            4,
            "Dismounts all passengers from a player before a skin update.",
        );
        push_comment(
            &mut out,
            4,
            "This action prevents synchronization problems in ride plugins.",
        );
        push_bool_kv(
            &mut out,
            4,
            "dismountPassengersOnSkinUpdate",
            self.server.dismount_passengers_on_skin_update,
        );
        out.push_str("    sound:\n");
        push_comment(
            &mut out,
            8,
            "Plays a sound when /skin changes a player's skin.",
        );
        push_bool_kv(&mut out, 8, "enabled", self.server.sound.enabled);
        push_comment(
            &mut out,
            8,
            "The sound that plays after /skin changes a player's skin.",
        );
        push_comment(&mut out, 8, "Sound format and values:");
        push_comment(
            &mut out,
            8,
            "https://javadoc.io/static/com.github.cryptomorin/XSeries/11.0.0/com/cryptomorin/xseries/XSound.html#parse(java.lang.String)",
        );
        push_str_kv(&mut out, 8, "value", &self.server.sound.value);
        push_comment(
            &mut out,
            4,
            "Controls how SkinsRestorer works with proxies.",
        );
        out.push_str("    proxyMode:\n");
        push_comment(
            &mut out,
            8,
            "Controls proxy mode. Valid values are ENABLED, DISABLED, and AUTO.",
        );
        push_comment(
            &mut out,
            8,
            "AUTO detects proxy mode from the server configuration.",
        );
        push_str_kv(
            &mut out,
            8,
            "detection",
            self.server.proxy_mode.detection.as_str(),
        );
        push_comment(
            &mut out,
            8,
            "Enables server-side calls to the SkinsRestorer API in proxy mode.",
        );
        push_comment(
            &mut out,
            8,
            "This option requires database storage. It does not work with file storage.",
        );
        push_bool_kv(&mut out, 8, "api", self.server.proxy_mode.api);

        // 8. login (LoginConfig.java)
        out.push('\n');
        out.push_str("login:\n");
        push_comment(
            &mut out,
            4,
            "Stops the skin update when an AntiBot plugin cancels the login event.",
        );
        push_comment(
            &mut out,
            4,
            "Keep this option enabled unless your AntiBot plugin requires different behavior.",
        );
        push_bool_kv(
            &mut out,
            4,
            "noSkinIfLoginCanceled",
            self.login.no_skin_if_login_canceled,
        );
        push_comment(
            &mut out,
            4,
            "Applies the stored skin to paid accounts that join an online-mode server.",
        );
        push_bool_kv(
            &mut out,
            4,
            "alwaysApplyPremium",
            self.login.always_apply_premium,
        );
        out.push_str("    offlineModeWarning:\n");
        push_comment(
            &mut out,
            8,
            "Shows offline-mode players one warning about launchers that override SkinsRestorer skins.",
        );
        push_comment(
            &mut out,
            8,
            "SkinsRestorer cannot identify the player's launcher. Players can hide the warning with /skin notification ignore-cracked-client.",
        );
        push_bool_kv(
            &mut out,
            8,
            "enabled",
            self.login.offline_mode_warning_enabled,
        );

        // 9. api (APIConfig.java)
        out.push('\n');
        out.push_str("api:\n");
        push_comment(
            &mut out,
            4,
            "Add a MineSkin API key to reduce request times.",
        );
        push_comment(&mut out, 4, "Request a key at https://mineskin.org/apikey");
        push_comment(
            &mut out,
            4,
            "MineSkin offers 10% off your first three months (all plans except Lite) with the coupon SKINSRESTORER10.",
        );
        push_comment(
            &mut out,
            4,
            "All plans other than Lite include cape generation, higher limits, and other exclusive features.",
        );
        push_comment(&mut out, 4, "The API key is optional.");
        push_str_kv(&mut out, 4, "mineskinAPIKey", &self.api.mineskin_api_key);
        push_comment(
            &mut out,
            4,
            "SkinsRestorer uses MineSkin to generate usable skins from links.",
        );
        push_comment(
            &mut out,
            4,
            "By default, MineSkin shows generated skins in its public gallery.",
        );
        push_comment(
            &mut out,
            4,
            "Enable this option to hide generated skins from the gallery.",
        );
        push_bool_kv(
            &mut out,
            4,
            "mineskinSecretSkins",
            self.api.mineskin_secret_skins,
        );
        push_comment(
            &mut out,
            4,
            "SkinsRestorer provides a list of recommended skins.",
        );
        push_comment(
            &mut out,
            4,
            "Players can use these skins through /skin random and the /skins GUI.",
        );
        push_comment(
            &mut out,
            4,
            "Disable this option to stop loading or downloading recommended skins.",
        );
        push_comment(
            &mut out,
            4,
            "The /skin random command does not work when this option is disabled.",
        );
        push_bool_kv(
            &mut out,
            4,
            "fetchRecommendedSkins",
            self.api.fetch_recommended_skins,
        );
        push_comment(
            &mut out,
            4,
            "The time window, in seconds, for each batch of Mojang API requests.",
        );
        push_comment(
            &mut out,
            4,
            "A batch ends when this time expires or when it contains 10 requests.",
        );
        push_comment(&mut out, 4, "The default value is 1 second.");
        push_int_kv(
            &mut out,
            4,
            "mojangBatchWindowSeconds",
            self.api.mojang_batch_window_seconds,
        );
        push_comment(&mut out, 4, "Enables Ely.by as a skin provider.");
        push_comment(
            &mut out,
            4,
            "When enabled, SkinsRestorer gets player skins from Ely.by instead of Mojang.",
        );
        push_comment(
            &mut out,
            4,
            "Enable this option only if your server uses Ely.by accounts.",
        );
        push_bool_kv(&mut out, 4, "elyByEnabled", self.api.ely_by_enabled);

        // 10. advanced (AdvancedConfig.java)
        out.push('\n');
        push_banner(&mut out, "###############");
        push_banner(&mut out, "# Danger Zone #");
        push_banner(&mut out, "###############");
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "CAUTION: These options change advanced behavior. Change them only to solve a specific problem.",
        );
        out.push_str("advanced:\n");
        push_comment(&mut out, 4, "WARNING:");
        push_comment(
            &mut out,
            4,
            "When enabled, SkinsRestorer does not apply skins when players join.",
        );
        push_comment(
            &mut out,
            4,
            "Enable this only if another plugin runs /skin apply after the resource-pack prompt.",
        );
        push_bool_kv(
            &mut out,
            4,
            "disableOnJoinSkins",
            self.advanced.disable_on_join_skins,
        );
        push_comment(
            &mut out,
            4,
            "Enables the Paper join event integration for immediate skins when players join.",
        );
        push_comment(
            &mut out,
            4,
            "This integration also reapplies skins after a resource pack loads.",
        );
        push_comment(
            &mut out,
            4,
            "If players have long loading screens, disable this option.",
        );
        push_bool_kv(
            &mut out,
            4,
            "enablePaperJoinListener",
            self.advanced.enable_paper_join_listener,
        );
        push_comment(&mut out, 4, "CAUTION:");
        push_comment(
            &mut out,
            4,
            "This option teleports players to a distant location and back during a skin refresh.",
        );
        push_comment(
            &mut out,
            4,
            "Use this workaround only when broken vanish support prevents normal skin refreshes.",
        );
        push_comment(
            &mut out,
            4,
            "Arclight is one platform that can require this workaround.",
        );
        push_bool_kv(
            &mut out,
            4,
            "teleportRefresh",
            self.advanced.teleport_refresh,
        );
        push_comment(&mut out, 4, "WARNING:");
        push_comment(
            &mut out,
            4,
            "When enabled, SkinsRestorer does not connect to external services.",
        );
        push_comment(
            &mut out,
            4,
            "Mojang skins, player UUID lookups, skin URLs, and update checks will not work.",
        );
        push_comment(
            &mut out,
            4,
            "SkinsRestorer will only be able to access already downloaded skins.",
        );
        push_comment(
            &mut out,
            4,
            "Enable this option only on servers without internet access.",
        );
        push_bool_kv(&mut out, 4, "noConnections", self.advanced.no_connections);
        push_comment(
            &mut out,
            4,
            "When enabled, SkinsRestorer uses player-head components in chat messages.",
        );
        push_comment(
            &mut out,
            4,
            "Some server platforms and plugins do not support these components.",
        );
        push_comment(
            &mut out,
            4,
            "This limitation is more common on older servers.",
        );
        push_bool_kv(
            &mut out,
            4,
            "playerHeadChatObjects",
            self.advanced.player_head_chat_objects,
        );

        // 11. dev (DevConfig.java)
        out.push('\n');
        push_comment(&mut out, 0, "Update settings");
        push_comment(
            &mut out,
            0,
            "WARNING: Outdated versions do not receive support and can contain known security problems.",
        );
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "To disable all automatic updates, create this file:",
        );
        push_comment(&mut out, 0, "./plugins/SkinsRestorer/noautoupdate.txt");
        out.push('\n');
        push_banner(&mut out, "################");
        push_banner(&mut out, "# Developer options #");
        push_banner(&mut out, "################");
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "Enable these options only when a SkinsRestorer developer asks you to.",
        );
        out.push_str("dev:\n");
        push_comment(
            &mut out,
            4,
            "Enables debug messages for API requests and other plugin activity.",
        );
        push_bool_kv(&mut out, 4, "debug", self.dev.debug);

        // 12. pumpkin (PumpkinSkins-specific options, PARITY D8 / Plan D6)
        out.push('\n');
        push_banner(&mut out, "################");
        push_banner(&mut out, "# PumpkinSkins #");
        push_banner(&mut out, "################");
        out.push('\n');
        push_comment(
            &mut out,
            0,
            "Options specific to the Pumpkin MC port. Unknown to Java SkinsRestorer and ignored by it.",
        );
        out.push_str("pumpkin:\n");
        push_comment(
            &mut out,
            4,
            "How to refresh a player's own skin live. Valid values are TRANSFER and NOTICE.",
        );
        push_comment(
            &mut out,
            4,
            "TRANSFER (default) reconnects the player automatically with the transfer packet (needs accepts_transfers = true in pumpkin.toml).",
        );
        push_comment(
            &mut out,
            4,
            "NOTICE only tells the player to reconnect. Without a usable host (see transferHost) TRANSFER falls back to NOTICE.",
        );
        push_str_kv(&mut out, 4, "selfRefresh", self.pumpkin.self_refresh.as_str());
        push_comment(
            &mut out,
            4,
            "Host used for TRANSFER self-refresh. Leave empty to use the address the player connected with (the handshake address).",
        );
        push_str_kv(&mut out, 4, "transferHost", &self.pumpkin.transfer_host);
        push_comment(
            &mut out,
            4,
            "Port used for TRANSFER self-refresh (1..65535). The server does not tell plugins the port the player connected to, so set it when the server does not listen on 25565.",
        );
        push_int_kv(&mut out, 4, "transferPort", self.pumpkin.transfer_port);
        push_comment(
            &mut out,
            4,
            "Fallback limbo world name used when refreshing players across dimensions.",
        );
        push_str_kv(&mut out, 4, "limboWorld", &self.pumpkin.limbo_world);

        // Footer (CommentsConfig.java)
        out.push('\n');
        push_banner(&mut out, "# End #");
        out.push('\n');
        push_comment(&mut out, 0, "Useful tools:");
        push_comment(&mut out, 0, "");
        push_comment(&mut out, 0, "SkinFile Generator:");
        push_comment(
            &mut out,
            0,
            "Upload a custom skin and download a .skin file for the SkinsRestorer skins folder.",
        );
        push_comment(&mut out, 0, "https://generator.skinsrestorer.net");
        push_comment(&mut out, 0, "");
        push_comment(&mut out, 0, "SkinSystem:");
        push_comment(
            &mut out,
            0,
            "Host a website that connects to AuthMe and lets players upload custom skins.",
        );
        push_comment(
            &mut out,
            0,
            "https://github.com/SkinsRestorer/SkinSystem",
        );
        push_comment(&mut out, 0, "");
        push_banner(&mut out, "# Useful Links #");
        push_comment(&mut out, 0, "Website: https://skinsrestorer.net");
        push_comment(&mut out, 0, "Docs: https://skinsrestorer.net/docs");
        push_comment(&mut out, 0, "Spigot: https://skinsrestorer.net/spigot");
        push_comment(
            &mut out,
            0,
            "GitHub: https://github.com/SkinsRestorer/SkinsRestorer",
        );
        push_comment(&mut out, 0, "Discord: https://skinsrestorer.net/discord");

        out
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
