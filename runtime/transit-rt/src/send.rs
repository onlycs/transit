use std::pin::Pin;

/// `Send`, unless `futures-not-send` is on (as it is on wasm), where it's
/// every type.
#[cfg(not(feature = "futures-not-send"))]
pub trait ArchSend: Send {}
#[cfg(not(feature = "futures-not-send"))]
impl<T: Send> ArchSend for T {}
/// `Send`, unless `futures-not-send` is on (as it is on wasm), where it's
/// every type.
#[cfg(feature = "futures-not-send")]
pub trait ArchSend {}
#[cfg(feature = "futures-not-send")]
impl<T> ArchSend for T {}

/// `Sync`, unless `futures-not-send` is on, where it's every type.
#[cfg(not(feature = "futures-not-send"))]
pub trait ArchSync: Sync {}
#[cfg(not(feature = "futures-not-send"))]
impl<T: Sync> ArchSync for T {}
/// `Sync`, unless `futures-not-send` is on, where it's every type.
#[cfg(feature = "futures-not-send")]
pub trait ArchSync {}
#[cfg(feature = "futures-not-send")]
impl<T> ArchSync for T {}

/// A boxed future, `Send` unless `futures-not-send` is on.
#[cfg(not(feature = "futures-not-send"))]
pub type ArchBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
/// A boxed future, `Send` unless `futures-not-send` is on.
#[cfg(feature = "futures-not-send")]
pub type ArchBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;
