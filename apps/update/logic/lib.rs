mod catalog;
mod install;
mod package;
mod plan;
mod remote;
mod service;
mod transaction;

pub use catalog::source;
pub use service::{Command, Items, Output, Service};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;
