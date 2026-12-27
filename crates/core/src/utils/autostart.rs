//! Auto-start with Windows.

cfg_select! {
    windows => {
        mod registry;
        pub use registry::{disable, enable};
    }
    _ => {
        mod unsupported;
        pub use unsupported::{disable, enable};
    }
}
