// Platform adapters declared at the crate root for the Linux desktop feature.
mod agent_gui;
mod codec;
mod host;
mod input;
mod keys;
mod lobby;
mod sound;
#[path = "viewer.rs"]
mod view;
mod wayland;
mod x11;
