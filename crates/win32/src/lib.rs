//! Safe wrappers around the functions of Windows that `EasyHDR` needs
//!
//! This is the only crate with `unsafe` code. Every public function is sound for all arguments, so
//! nothing depends on the callers. The crate only passes on what Windows says: what to make of it,
//! and whether to try again, is up to them.
//!
//! On other platforms, the functions that the core uses exist as well, but find nothing or fail. So
//! the core can be built and tested there without knowing about it.

mod data;

pub use data::*;

cfg_select! {
    windows => {
        mod broadcasts;
        mod display_config;
        mod named_mutex;
        mod process;
        mod version_info;
        mod window;

        pub use broadcasts::receive_broadcasts;
        pub use display_config::{
            active_paths, color_info, color_info_2, count_active_paths, set_advanced_color_state,
            set_hdr_state, target_name,
        };
        pub use named_mutex::NamedMutex;
        pub use process::{
            list_processes, own_handle_count, package_family_name, trim_working_set,
            without_error_dialogs,
        };
        pub use version_info::VersionInfo;
        pub use window::{Window, small_icon_width};
        pub use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER};
        pub use windows::core::{Error, Result};
    }
    _ => {
        mod unsupported;
        pub use unsupported::*;
    }
}
