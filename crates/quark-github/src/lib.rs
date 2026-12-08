//! GitHub Pull Request integration for Quark IDE.
//!
//! Full implementation is scheduled for Milestone 4 (`gh` CLI / GraphQL API).

/// Crate identifier for workspace wiring checks.
pub const CRATE_NAME: &str = "quark-github";

#[cfg(test)]
mod tests {
    use super::CRATE_NAME;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "quark-github");
    }
}
