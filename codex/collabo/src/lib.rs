//! collaboCore: what codex needs to run in a sandbox's guest, a WebAssembly Linux machine.
//!
//! - [`bridge`]: HTTP(S) through the host's request API (vsock port 1080), so that the app's API
//!   keys stay on the host and its network policy applies. codex-http-client sends every request
//!   there while [`bridge::enabled`].
//! - [`settings`]: the settings the app turned the add-on on with
//!   (`/etc/collabo/addons/codex.json`), as codex configuration, merged into the packaged
//!   defaults (the lowest configuration layer), and the API key codex uses when the app's key
//!   stays on the host.
//! - [`spawn`]: starting programs without `fork`, which the guest has not.
//! - `guest_libc` (in the guest only): the C functions its libc lacks (`mmap` and friends,
//!   `fork`), done the way the platform can.

pub mod bridge;
#[cfg(all(target_arch = "wasm32", target_os = "linux"))]
pub mod guest_libc;
pub mod settings;
#[cfg(unix)]
pub mod spawn;

/// The line codex shows under its name, so that nobody takes this build for OpenAI's.
pub const PORT_NOTICE: &str = "WASM native port for collaboCore";

/// Is this codex running in a collaboCore guest? (Or pretending to, for the add-on's tests:
/// `COLLABO_CODEX_SETTINGS` names another settings file.)
pub fn in_guest() -> bool {
    cfg!(all(target_arch = "wasm32", target_os = "linux"))
        || std::env::var_os(settings::SETTINGS_ENV).is_some()
}
