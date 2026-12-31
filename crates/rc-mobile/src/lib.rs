pub mod clipboard_policy;
pub mod display_spec;
pub mod doctor;
pub mod engine;
pub mod easytier_plugin;
pub mod ffi_common;
pub use engine::files;
pub mod input;
pub mod media;
pub mod net_util;
pub mod qr_pairing;
pub mod rpc;
pub mod state;
pub mod store;
mod tunables;

pub use rc_proto::i18n;
pub use rc_viewer::{audio, clipboard, session};

static AUDIO_SINK: std::sync::OnceLock<audio::AudioSinkFactory> = std::sync::OnceLock::new();

pub fn set_audio_sink_factory(factory: audio::AudioSinkFactory) {
    let _ = AUDIO_SINK.set(factory);
}

fn create_audio_sink() -> Option<Box<dyn audio::AudioSink>> {
    AUDIO_SINK.get().map(|factory| factory())
}
