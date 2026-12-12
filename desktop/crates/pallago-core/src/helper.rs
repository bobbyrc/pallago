//! The availability helper's wire types, notes and `HelperConfig` functions (Swift `Helper.swift`,
//! `HelperConfig` in `AvailabilityService.swift` and `HelperConfig+Script.swift`). `Availability`
//! is FROZEN; the unit implements the rest.

use std::collections::BTreeSet;

/// `Off("")` means there is nothing to say yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Off(String),
    Working,
    Ready(BTreeSet<i64>),
}
