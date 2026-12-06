//! The `<selector>` argument (spec06 §5): `-all`, `-random`, names, UUIDs, joined with `+`.

use uuid::Uuid;

use super::OnlinePlayer;
use crate::connections::Rng;
use crate::uuid_utils::try_parse_unique_id;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    All,
    Random,
    /// An online player (resolved at parse time).
    Player(Uuid),
    /// A UUID; the player may be offline.
    UniqueId(Uuid),
}

/// A parsed selector (`PlayerSelector`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    parts: Vec<Part>,
}

/// Why a selector could not be parsed (`SRMessageException`, spec06 §5.1 and Q1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectorError {
    /// `COMMAND_UNKNOWN_PLAYER{name}`.
    UnknownPlayer(String),
    /// `COMMAND_NO_TARGETS_SUPPLIED`.
    NoTargets,
}

/// `RANDOM_PLAYER` with nobody online (`nextInt(0)` throws in Java, spec06 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NobodyOnline;

/// Java `String.split(regex)` on a single `+`: trailing empty strings are dropped.
fn java_split_plus(s: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split('+').collect();
    while parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    parts
}

/// Parse one selector token against the online players.
pub fn parse_selector(token: &str, online: &[OnlinePlayer]) -> Result<Selector, SelectorError> {
    let mut parts = Vec::new();
    for p in java_split_plus(token) {
        if p.eq_ignore_ascii_case("-all") {
            parts.push(Part::All);
        } else if p.eq_ignore_ascii_case("-random") {
            parts.push(Part::Random);
        } else if let Some(id) = try_parse_unique_id(p) {
            parts.push(Part::UniqueId(id));
        } else if let Some(pl) = online
            .iter()
            .find(|pl| pl.name == p)
            .or_else(|| online.iter().find(|pl| pl.name.eq_ignore_ascii_case(p)))
        {
            parts.push(Part::Player(pl.uuid));
        } else {
            return Err(SelectorError::UnknownPlayer(p.to_string()));
        }
    }
    if parts.is_empty() {
        return Err(SelectorError::NoTargets);
    }
    Ok(Selector { parts })
}

impl Selector {
    /// `PlayerSelector.singleton(player)`.
    #[must_use]
    pub fn singleton(uuid: Uuid) -> Self {
        Self { parts: vec![Part::Player(uuid)] }
    }

    /// Resolve at execution time (`PlayerSelector.resolve`): a set in first-seen order.
    pub fn resolve(
        &self,
        online: &[OnlinePlayer],
        rng: &mut impl Rng,
    ) -> Result<Vec<Uuid>, NobodyOnline> {
        let mut out: Vec<Uuid> = Vec::new();
        let push = |u: Uuid, out: &mut Vec<Uuid>| {
            if !out.contains(&u) {
                out.push(u);
            }
        };
        for part in &self.parts {
            match part {
                Part::Player(u) | Part::UniqueId(u) => push(*u, &mut out),
                Part::All => {
                    for p in online {
                        push(p.uuid, &mut out);
                    }
                }
                Part::Random => {
                    if online.is_empty() {
                        return Err(NobodyOnline);
                    }
                    let idx = rng.gen_range_usize(online.len());
                    if let Some(p) = online.get(idx) {
                        push(p.uuid, &mut out);
                    }
                }
            }
        }
        Ok(out)
    }
}

/// Tab completion of a selector token (spec06 §5.4): candidates `-all`, `-random`, names; the part
/// after the last `+` is matched, the part before it is kept as prefix.
#[must_use]
pub fn suggest_selector(token: &str, names: &[String]) -> Vec<String> {
    let (prefix, last) = match token.rfind('+') {
        Some(i) => token.split_at(i + 1),
        None => ("", token),
    };
    let last_lower = last.to_lowercase();
    let mut out = Vec::new();
    for cand in ["-all", "-random"].into_iter().map(str::to_string).chain(names.iter().cloned()) {
        if cand.to_lowercase().starts_with(&last_lower) {
            out.push(format!("{prefix}{cand}"));
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::SplitMix64;

    fn online() -> Vec<OnlinePlayer> {
        vec![
            OnlinePlayer { uuid: Uuid::from_u128(1), name: "Alice".into() },
            OnlinePlayer { uuid: Uuid::from_u128(2), name: "bob".into() },
            OnlinePlayer { uuid: Uuid::from_u128(3), name: "BOB".into() },
        ]
    }

    #[test]
    fn exact_case_beats_case_insensitive() {
        let s = parse_selector("BOB", &online()).unwrap();
        assert_eq!(s, Selector { parts: vec![Part::Player(Uuid::from_u128(3))] });
        let s = parse_selector("alice", &online()).unwrap();
        assert_eq!(s, Selector { parts: vec![Part::Player(Uuid::from_u128(1))] });
    }

    #[test]
    fn uuid_forms_dashed_undashed_and_offline() {
        let id = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        let a = parse_selector(id, &online()).unwrap();
        let b = parse_selector("069a79f444e94726a5befca90e38aaf5", &online()).unwrap();
        assert_eq!(a, b);
        assert_eq!(a, Selector { parts: vec![Part::UniqueId(Uuid::parse_str(id).unwrap())] });
    }

    #[test]
    fn unknown_names_and_vanilla_selectors_fail_with_the_name() {
        assert_eq!(
            parse_selector("Nobody", &online()),
            Err(SelectorError::UnknownPlayer("Nobody".into()))
        );
        // spec06 §5.1 step 5 / Q20: @a is parsed as a name
        assert_eq!(parse_selector("@a", &online()), Err(SelectorError::UnknownPlayer("@a".into())));
        assert_eq!(
            parse_selector("Alice+Ghost", &online()),
            Err(SelectorError::UnknownPlayer("Ghost".into()))
        );
    }

    #[test]
    fn plus_alone_has_no_targets_and_trailing_plus_is_dropped() {
        assert_eq!(parse_selector("+", &online()), Err(SelectorError::NoTargets));
        let s = parse_selector("Alice+", &online()).unwrap();
        assert_eq!(s.parts.len(), 1);
        // a leading empty part is kept and fails as an unknown player ""
        assert_eq!(parse_selector("+Alice", &online()), Err(SelectorError::UnknownPlayer(String::new())));
    }

    #[test]
    fn resolve_dedups_in_first_seen_order() {
        let s = parse_selector("bob+Alice+-all+Alice", &online()).unwrap();
        let ids = s.resolve(&online(), &mut SplitMix64::new(1)).unwrap();
        assert_eq!(ids, vec![Uuid::from_u128(2), Uuid::from_u128(1), Uuid::from_u128(3)]);
    }

    #[test]
    fn random_with_nobody_online_is_an_error_and_all_is_empty() {
        let s = parse_selector("-random", &[]).unwrap();
        assert_eq!(s.resolve(&[], &mut SplitMix64::new(1)), Err(NobodyOnline));
        let all = parse_selector("-ALL", &[]).unwrap();
        assert_eq!(all.resolve(&[], &mut SplitMix64::new(1)), Ok(vec![]));
        let one = parse_selector("-random", &online()).unwrap();
        assert_eq!(one.resolve(&online(), &mut SplitMix64::new(7)).unwrap().len(), 1);
    }

    #[test]
    fn suggestions_keep_the_prefix_before_the_last_plus() {
        let names = vec!["Alice".to_string(), "Bob".to_string()];
        assert_eq!(suggest_selector("", &names), vec!["-all", "-random", "Alice", "Bob"]);
        assert_eq!(suggest_selector("al", &names), vec!["Alice"]);
        assert_eq!(suggest_selector("Alice+b", &names), vec!["Alice+Bob"]);
        assert_eq!(suggest_selector("-r", &names), vec!["-random"]);
    }
}
