//! Integration tests for Windows version detection

use easyhdr::hdr::WindowsVersion::{self, Windows10, Windows11, Windows11_24H2};
use easyhdr::hdr::version::build_number;

#[test]
fn released_versions_are_classified() {
    for (builds, expected) in [
        (
            // 1507 to 22H2
            &[
                10240, 10586, 14393, 15063, 16299, 17134, 17763, 18362, 18363, 19041, 19042, 19043,
                19044, 19045,
            ][..],
            Windows10,
        ),
        // 21H2, 22H2 and 23H2
        (&[22000, 22621, 22631], Windows11),
        // 24H2 and 25H2
        (&[26100, 26200], Windows11_24H2),
    ] {
        for &build in builds {
            let version = WindowsVersion::from_build_number(build);
            assert_eq!(version, expected, "build {build}");
        }
    }
}

#[test]
fn running_system_is_detected() {
    let build = build_number().expect("the build number is available");
    // The first release of Windows 10. A wrongly bound API would report 0 or 9200.
    assert!(build >= 10240, "unexpected build {build}");

    let version = WindowsVersion::detect().expect("the version is available");
    assert_eq!(version, WindowsVersion::from_build_number(build));
}
