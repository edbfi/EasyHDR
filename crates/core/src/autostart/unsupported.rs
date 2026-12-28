//! Stand-in for `registry` on platforms other than Windows.

use std::io;

/// Does nothing: only Windows has auto-start.
pub fn enable() -> io::Result<()> {
    Ok(())
}

/// Does nothing: only Windows has auto-start.
pub fn disable() -> io::Result<()> {
    Ok(())
}
