//! E16 (U10): which addresses a network listener of the engine may take,
//! from the project's configuration. Here, outside the `distributed`
//! feature, so a configuration can name it whatever the features.

/// Which addresses a listener may take. The default keeps the service on
/// this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BindPolicy {
    /// Loopback only (`127.0.0.1`, `::1`): another address is refused.
    #[default]
    LoopbackOnly,
    /// Any address, reachable from other machines: the project takes on
    /// exposing the service (frames after the handshake travel in the clear).
    Exposed,
}
