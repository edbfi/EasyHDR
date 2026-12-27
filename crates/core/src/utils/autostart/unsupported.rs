//! Stand-in for `registry` on platforms other than Windows.

use crate::error::Result;

/// Does nothing: only Windows has auto-start.
pub fn enable() -> Result<()> {
    Ok(())
}

/// Does nothing: only Windows has auto-start.
pub fn disable() -> Result<()> {
    Ok(())
}
