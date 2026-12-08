//! Embedded PTY terminal backend for Quark IDE.
//!
//! Full implementation is scheduled for Milestone 3 (`alacritty_terminal`).

/// Crate identifier for workspace wiring checks.
pub const CRATE_NAME: &str = "quark-terminal";

#[cfg(test)]
mod tests {
    use super::CRATE_NAME;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "quark-terminal");
    }
}
