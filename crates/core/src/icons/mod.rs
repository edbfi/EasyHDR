//! Icons of the monitored applications: where they come from, and where they are kept.
//!
//! Icons are optional everywhere: apart from [`IconStore::renew`], failures are only logged. The
//! GUI draws a symbol for applications without an icon.

mod cache;
mod executable;
mod icon;
mod store;

pub use cache::IconCache;
pub use icon::Icon;
pub use store::{IconStore, IconUsage};
