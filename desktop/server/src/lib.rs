//! The desktop app's model server: the gatekeeper on the public port and the llama-server supervisor behind it.
pub mod gate;
pub mod supervisor;

pub use gate::{decide, Gate, Limits, Local, Policy};
pub use supervisor::{bare_gate, llama_build, output_within, MIN_QWEN35_BUILD, match_card, start_on_cards, without_failed_cards, CardFallback, preset_holds, preset_ini, rewriter_file_named, vulkan_devices, vulkan_devices_cached, Mode, OWN_GRAMMAR, OWN_REWRITER, Rewriter, ServerConfig, StartError, Status, Supervisor};
