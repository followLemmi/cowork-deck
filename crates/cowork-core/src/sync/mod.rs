//! Carrying the deck's portable configuration and its memory between machines.
//! `cloud` does it, through an encrypted vault (ADR-0032).

pub mod cloud;
pub mod git;
pub mod identity;
pub mod projection;
