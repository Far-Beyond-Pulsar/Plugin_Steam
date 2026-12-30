//! The `steam::` functions of scripts and Blueprints. Each works without
//! Steam: it then does nothing and answers false, zero or an empty text.

use pulsar_script_vm::{NativeBuilder, NativeFn};

#[cfg(feature = "client")]
use super::client::with_steam;

/// Steam in a build that has none (a dedicated server).
#[cfg(not(feature = "client"))]
mod absent {
    pub(super) enum Never {}

    impl std::ops::Deref for Never {
        type Target = dyn super::Steam;
        fn deref(&self) -> &Self::Target {
            match *self {}
        }
    }

    pub(super) fn with_steam<R: Default>(_what: &str, _use: impl FnOnce(&Never) -> R) -> R {
        R::default()
    }
}
#[cfg(not(feature = "client"))]
use absent::with_steam;

/// What the functions need of a running Steam.
pub(super) trait Steam {
    fn player_name(&self) -> String;
    fn player_id(&self) -> String;
    fn language(&self) -> String;
    fn unlock(&self, achievement: &str) -> bool;
    fn is_unlocked(&self, achievement: &str) -> bool;
    fn lock(&self, achievement: &str) -> bool;
    fn show_progress(&self, achievement: &str, current: i64, goal: i64) -> bool;
    fn int_stat(&self, stat: &str) -> i64;
    fn set_int_stat(&self, stat: &str, value: i64) -> bool;
    fn float_stat(&self, stat: &str) -> f64;
    fn set_float_stat(&self, stat: &str, value: f64) -> bool;
    fn overlay_enabled(&self) -> bool;
    fn overlay_open(&self) -> bool;
    fn open_overlay(&self, page: &str);
    fn open_web_page(&self, address: &str);
}

fn node(name: &str, title: &str, doc: &str) -> NativeBuilder {
    NativeFn::builder(name)
        .doc(doc)
        .attr("category", "Steam")
        .attr("display_name", title)
}

pub(crate) fn all() -> Vec<NativeFn> {
    let mut all = about_the_player();
    all.extend(achievements());
    all.extend(stats());
    all.extend(overlay());
    all
}

fn about_the_player() -> Vec<NativeFn> {
    vec![
        node(
            "steam::is_available",
            "Is Steam Available",
            "Whether the game is connected to Steam. False in Play in the editor, on a dedicated \
             server and for a player without Steam; every other Steam function then does nothing.",
        )
        .side_effect_free()
        .build(|| with_steam("", |_| true)),
        node(
            "steam::player_name",
            "Get Steam Player Name",
            "The player's name on Steam. Empty without Steam.",
        )
        .side_effect_free()
        .build(|| with_steam("", |steam| steam.player_name())),
        node(
            "steam::player_id",
            "Get Steam Player Id",
            "The number of the player's Steam account, as text. Empty without Steam. It is the \
             player's own word: a server must not trust it.",
        )
        .side_effect_free()
        .build(|| with_steam("", |steam| steam.player_id())),
        node(
            "steam::language",
            "Get Steam Game Language",
            "The language the player chose for the game on Steam, by Steam's name for it \
             (`english`, `brazilian`). Empty without Steam.",
        )
        .side_effect_free()
        .build(|| with_steam("", |steam| steam.language())),
    ]
}

fn achievements() -> Vec<NativeFn> {
    vec![
        node(
            "steam::unlock_achievement",
            "Unlock Steam Achievement",
            "Give the player an achievement, by its API name on the Steamworks partner site. Steam \
             shows it and keeps it, also while the player is offline. True when the player has it \
             now. In multiplayer, call it in the game of the player who earned it.",
        )
        .params(["achievement"])
        .build(|achievement: String| {
            let what = format!("unlock the achievement `{achievement}`");
            with_steam(&what, |steam| steam.unlock(&achievement))
        }),
        node(
            "steam::is_achievement_unlocked",
            "Is Steam Achievement Unlocked",
            "Whether the player has an achievement.",
        )
        .params(["achievement"])
        .side_effect_free()
        .build(|achievement: String| with_steam("", |steam| steam.is_unlocked(&achievement))),
        node(
            "steam::show_achievement_progress",
            "Show Steam Achievement Progress",
            "Have Steam show how far the player is, such as 25 of 100. It only shows it: keep the \
             count in a stat or a save, and unlock the achievement at the goal.",
        )
        .params(["achievement", "current", "goal"])
        .build(|achievement: String, current: i64, goal: i64| {
            with_steam("", |steam| steam.show_progress(&achievement, current, goal))
        }),
        node(
            "steam::clear_achievement",
            "Clear Steam Achievement",
            "Take an achievement away again. For testing.",
        )
        .params(["achievement"])
        .build(|achievement: String| {
            let what = format!("clear the achievement `{achievement}`");
            with_steam(&what, |steam| steam.lock(&achievement))
        }),
    ]
}

fn stats() -> Vec<NativeFn> {
    vec![
        node(
            "steam::get_int_stat",
            "Get Steam Stat (Integer)",
            "A whole-number stat of the player, by its API name. 0 without Steam.",
        )
        .params(["stat"])
        .side_effect_free()
        .build(|stat: String| with_steam("", |steam| steam.int_stat(&stat))),
        node(
            "steam::set_int_stat",
            "Set Steam Stat (Integer)",
            "Set a whole-number stat. Steam gets what changed about once a minute and when the \
             game ends, so it may change often. Steam unlocks an achievement tied to the stat.",
        )
        .params(["stat", "value"])
        .build(|stat: String, value: i64| with_steam("", |steam| steam.set_int_stat(&stat, value))),
        node(
            "steam::get_float_stat",
            "Get Steam Stat (Float)",
            "A decimal stat of the player, by its API name. 0 without Steam.",
        )
        .params(["stat"])
        .side_effect_free()
        .build(|stat: String| with_steam("", |steam| steam.float_stat(&stat))),
        node(
            "steam::set_float_stat",
            "Set Steam Stat (Float)",
            "Set a decimal stat. Steam gets it as Set Steam Stat (Integer) says.",
        )
        .params(["stat", "value"])
        .build(|stat: String, value: f64| {
            with_steam("", |steam| steam.set_float_stat(&stat, value))
        }),
    ]
}

fn overlay() -> Vec<NativeFn> {
    vec![
        node(
            "steam::is_overlay_enabled",
            "Is Steam Overlay Enabled",
            "Whether the overlay can open: false when the player turned it off, and in the first \
             seconds of the game.",
        )
        .side_effect_free()
        .build(|| with_steam("", |steam| steam.overlay_enabled())),
        node(
            "steam::is_overlay_open",
            "Is Steam Overlay Open",
            "Whether the overlay covers the game now. The event Steam Overlay Changed says when \
             that changes.",
        )
        .side_effect_free()
        .build(|| with_steam("", |steam| steam.overlay_open())),
        node(
            "steam::open_overlay",
            "Open Steam Overlay",
            "Open the overlay on a page: `Friends`, `Community`, `Players`, `Settings`, \
             `OfficialGameGroup`, `Stats` or `Achievements`.",
        )
        .params(["page"])
        .build(|page: String| with_steam("", |steam| steam.open_overlay(&page))),
        node(
            "steam::open_web_page",
            "Open Web Page In Steam Overlay",
            "Open a web page in the overlay, by its whole address (`https://...`).",
        )
        .params(["address"])
        .build(|address: String| with_steam("", |steam| steam.open_web_page(&address))),
    ]
}
