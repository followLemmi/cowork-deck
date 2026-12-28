//! Carrying the deck's portable configuration and its memory between machines.
//! `cloud` does it through an encrypted vault (ADR-0032); the rest does it through a
//! git repository of the person's own (#311), for the old window.

pub mod activation;
pub mod adopt;
pub mod cloud;
pub mod git;
pub mod identity;
pub mod job;
pub mod machine;
pub mod manifest;
pub mod projection;
pub mod publish;
