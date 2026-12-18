use std::sync::LazyLock;

use regex::Regex;

/// Lowercase kebab-case: `messaging-reactions`, `project-budget`.
static FLAG_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z][a-z0-9]*(-[a-z0-9]+)*$").expect("invalid flag name regex")
});

/// A ticket number (`mair-1461`): a flag is named after its feature, never after a ticket.
static TICKET_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^mair-[0-9]+$").expect("invalid ticket number regex"));

/// Whether `name` is a valid feature flag name: lowercase kebab-case
/// (`^[a-z][a-z0-9]*(-[a-z0-9]+)*$`), named after the feature and never after a ticket number
/// (`mair-1461` is refused).
///
/// The same rule holds for every service of the platform (APIs, BFF, fronts, Deploiment's
/// `features.yaml`).
#[must_use]
pub fn is_valid_flag_name(name: &str) -> bool {
    FLAG_NAME.is_match(name) && !TICKET_NUMBER.is_match(name)
}

#[cfg(test)]
mod tests {
    use super::is_valid_flag_name;

    #[test]
    fn kebab_case_names_are_valid() {
        for name in ["a", "reactions", "project-budget", "v2-search", "x1-y2-z3"] {
            assert!(is_valid_flag_name(name), "{name:?}");
        }
    }

    #[test]
    fn other_names_are_refused() {
        for name in [
            "",
            "*",
            "Reactions",
            "project_budget",
            "project--budget",
            "-budget",
            "budget-",
            "1budget",
            "project budget",
            "mair-1461",
            "mair-1",
            "projet-é",
        ] {
            assert!(!is_valid_flag_name(name), "{name:?}");
        }
        // Only a bare ticket number is refused.
        assert!(is_valid_flag_name("mair-reports"));
    }
}
