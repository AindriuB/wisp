//! Wisp core: the HTTP engine and request model.

mod client;
mod engine;
mod model;
mod trust;

pub mod assert;
pub mod auth;
pub mod body;
pub mod cookies;
pub mod curl;
pub mod redact;
pub mod request;
pub mod resolve;
pub mod template;
pub mod timing;

pub use engine::{Engine, EngineConfig, EventReceiver};
pub use model::{
    ClientSettings, Command, EngineError, ErrorKind, Event, Header, HttpVersion, Method,
    PreparedBody, PreparedPart, PreparedPartValue, PreparedRequest, RequestId,
};
pub use timing::Timings;
pub use trust::{TlsTrust, TrustError};
