pub use transit_peer::{ConnectionError, RequestError};

use crate::dispatch::DispatchRegistry;

pub(crate) type Connection = transit_peer::Peer<DispatchRegistry>;
