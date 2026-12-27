//! Reads the process lists written by `NtQuerySystemInformation`.
//!
//! A list is a chain of records. Each one holds the distance to the next record and a pointer to
//! the name of the process, which is stored in the same buffer. Neither is trusted: both only
//! serve as offsets into the buffer that are checked before use.

use crate::error::{EasyHdrError, Result, StringError};
use std::mem::offset_of;

/// A running process
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Process<'a> {
    /// Process ID
    pub pid: u32,
    /// Differs between processes that use the same PID one after the other
    pub instance: u64,
    /// File name of the executable
    pub name: ImageName<'a>,
}

/// File name of an executable in UTF-16, borrowed from a process list
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageName<'a>(&'a [[u8; 2]]);

impl ImageName<'_> {
    /// The name without directory and extension.
    #[must_use]
    pub fn stem(self) -> Self {
        let [backslash, slash, dot] = b"\\/.".map(|c| u16::from(c).to_ne_bytes());
        let file_name = self
            .0
            .rsplit(|&unit| unit == backslash || unit == slash)
            .next()
            .unwrap_or_default();
        let end = file_name.iter().rposition(|&unit| unit == dot);
        Self(&file_name[..end.unwrap_or(file_name.len())])
    }

    /// Whether this is `lowercase` when case is ignored.
    ///
    /// Does not allocate, because it is called for every process several times a second.
    #[must_use]
    pub fn matches(self, lowercase: &str) -> bool {
        let units = self.0.iter().copied().map(u16::from_ne_bytes);
        // No file name contains a null character, so invalid UTF-16 matches nothing
        char::decode_utf16(units)
            .flat_map(|c| c.unwrap_or('\0').to_lowercase())
            .map(unify_sigma)
            .eq(lowercase.chars().map(unify_sigma))
    }
}

/// `str::to_lowercase` turns 'Σ' into 'ς' at the end of a word, unlike `char::to_lowercase`.
fn unify_sigma(c: char) -> char {
    if c == 'ς' { 'σ' } else { c }
}

/// Position of the used fields in the records of one information class
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    size: usize,
    pid: usize,
    instance: usize,
    name: usize,
}

/// `UNICODE_STRING`
#[repr(C)]
struct UnicodeString {
    /// In bytes
    length: u16,
    _maximum_length: u16,
    buffer: usize,
}

/// `SYSTEM_BASICPROCESS_INFORMATION`, from the documentation of `NtQuerySystemInformation`
#[repr(C)]
struct BasicProcessInformation {
    next_entry_offset: u32,
    unique_process_id: usize,
    _inherited_from_unique_process_id: usize,
    sequence_number: u64,
    image_name: UnicodeString,
}

/// The start of `SYSTEM_PROCESS_INFORMATION`, from the same documentation
///
/// The documentation counts the creation time to the reserved fields, but names it as the way to
/// notice reused process IDs. Its position is the one in the headers of System Informer.
#[repr(C)]
struct ProcessInformation {
    next_entry_offset: u32,
    _number_of_threads: u32,
    _reserved: [u64; 3],
    create_time: u64,
    _user_and_kernel_time: [u64; 2],
    image_name: UnicodeString,
    _base_priority: i32,
    unique_process_id: usize,
}

impl Layout {
    /// Records of `SystemBasicProcessInformation`
    pub const BASIC: Self = Self {
        size: size_of::<BasicProcessInformation>(),
        pid: offset_of!(BasicProcessInformation, unique_process_id),
        instance: offset_of!(BasicProcessInformation, sequence_number),
        name: offset_of!(BasicProcessInformation, image_name),
    };

    /// Records of `SystemProcessInformation`
    pub const FULL: Self = Self {
        size: size_of::<ProcessInformation>(),
        pid: offset_of!(ProcessInformation, unique_process_id),
        instance: offset_of!(ProcessInformation, create_time),
        name: offset_of!(ProcessInformation, image_name),
    };
}

// Both kinds of records start with the distance to the next one
const _: () = assert!(offset_of!(BasicProcessInformation, next_entry_offset) == 0);
const _: () = assert!(offset_of!(ProcessInformation, next_entry_offset) == 0);

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<UnicodeString>() == 16);
    assert!(offset_of!(UnicodeString, length) == 0);
    assert!(offset_of!(UnicodeString, buffer) == 8);

    let Layout {
        size,
        pid,
        instance,
        name,
    } = Layout::BASIC;
    assert!(size == 48 && pid == 8 && instance == 24 && name == 32);

    let Layout {
        size,
        pid,
        instance,
        name,
    } = Layout::FULL;
    assert!(size == 88 && pid == 80 && instance == 32 && name == 56);
};

/// The `windows` crate has the documented part of these structures.
#[cfg(windows)]
const _: () = {
    use windows::Win32::Foundation::UNICODE_STRING;
    use windows::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION;

    assert!(size_of::<UnicodeString>() == size_of::<UNICODE_STRING>());
    assert!(offset_of!(UnicodeString, length) == offset_of!(UNICODE_STRING, Length));
    assert!(offset_of!(UnicodeString, buffer) == offset_of!(UNICODE_STRING, Buffer));
    assert!(Layout::FULL.name == offset_of!(SYSTEM_PROCESS_INFORMATION, ImageName));
    assert!(Layout::FULL.pid == offset_of!(SYSTEM_PROCESS_INFORMATION, UniqueProcessId));
    assert!(Layout::FULL.size <= size_of::<SYSTEM_PROCESS_INFORMATION>());
};

/// List the processes in `buffer`, which was at address `base` when Windows filled it.
///
/// Fails if any record is malformed: a process missing from the list would look as if it had
/// exited.
pub fn parse(buffer: &[u8], base: usize, layout: Layout) -> Result<Vec<Process<'_>>> {
    let mut processes = Vec::new();
    let mut rest = buffer;
    loop {
        let record = rest
            .get(..layout.size)
            .ok_or_else(|| malformed("a record is truncated"))?;
        processes.push(Process {
            pid: u32::try_from(usize::from_ne_bytes(field(record, layout.pid)?))
                .map_err(|_| malformed("a process ID is out of range"))?,
            instance: u64::from_ne_bytes(field(record, layout.instance)?),
            name: name(buffer, base, record, layout)?,
        });

        let next = u32::from_ne_bytes(field(record, 0)?) as usize;
        if next == 0 {
            return Ok(processes);
        }
        // Also makes sure that the chain ends
        if next < layout.size {
            return Err(malformed("records overlap"));
        }
        rest = rest
            .get(next..)
            .ok_or_else(|| malformed("a record is outside of the buffer"))?;
    }
}

/// The name that the `UNICODE_STRING` in `record` refers to.
fn name<'a>(buffer: &'a [u8], base: usize, record: &[u8], layout: Layout) -> Result<ImageName<'a>> {
    let length = field(record, layout.name + offset_of!(UnicodeString, length))?;
    let length = usize::from(u16::from_ne_bytes(length));
    if length == 0 {
        // The idle process has no name, and a null pointer instead of an address
        return Ok(ImageName(&[]));
    }

    let address = field(record, layout.name + offset_of!(UnicodeString, buffer))?;
    let bytes = usize::from_ne_bytes(address)
        .checked_sub(base)
        .and_then(|start| buffer.get(start..start.checked_add(length)?))
        .ok_or_else(|| malformed("a name is outside of the buffer"))?;
    match bytes.as_chunks() {
        (units, []) => Ok(ImageName(units)),
        _ => Err(malformed("a name ends within a character")),
    }
}

fn field<const N: usize>(record: &[u8], offset: usize) -> Result<[u8; N]> {
    record
        .get(offset..)
        .and_then(|bytes| bytes.first_chunk())
        .copied()
        .ok_or_else(|| malformed("a record is truncated"))
}

fn malformed(problem: &str) -> EasyHdrError {
    EasyHdrError::ProcessMonitorError(StringError::new(format!(
        "Windows returned a malformed process list: {problem}"
    )))
}

/// Process lists made by hand
#[cfg(test)]
pub(super) mod fake {
    use super::*;

    /// Address that the lists claim to be at
    pub const BASE: usize = 0x1_0000;

    /// Encode processes with these PIDs, instances and names like Windows does.
    pub fn list(layout: Layout, processes: &[(u32, u64, &str)]) -> Vec<u8> {
        let mut buffer = Vec::new();
        for (i, &(pid, instance, name)) in processes.iter().enumerate() {
            let start = buffer.len();
            let name_start = start + layout.size;
            buffer.resize(name_start, 0);
            buffer.extend(name.encode_utf16().flat_map(u16::to_ne_bytes));
            let name_length = u16::try_from(buffer.len() - name_start).expect("the name is short");
            buffer.resize(buffer.len().next_multiple_of(8), 0);

            if i + 1 < processes.len() {
                let next = u32::try_from(buffer.len() - start).expect("the record is short");
                put(&mut buffer, start, &next.to_ne_bytes());
            }
            put(
                &mut buffer,
                start + layout.pid,
                &(pid as usize).to_ne_bytes(),
            );
            put(
                &mut buffer,
                start + layout.instance,
                &instance.to_ne_bytes(),
            );
            if name_length > 0 {
                let address = (BASE + name_start).to_ne_bytes();
                put(&mut buffer, start + layout.name, &name_length.to_ne_bytes());
                put(&mut buffer, start + layout.name + 8, &address);
            }
        }
        buffer
    }

    pub fn put(buffer: &mut [u8], offset: usize, value: &[u8]) {
        buffer[offset..offset + value.len()].copy_from_slice(value);
    }
}

#[cfg(test)]
#[cfg(target_pointer_width = "64")]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::fake::{BASE, list, put};
    use super::*;
    use proptest::prelude::*;

    const LAYOUTS: [Layout; 2] = [Layout::BASIC, Layout::FULL];
    const PROCESSES: [(u32, u64, &str); 4] = [
        (0, 0, ""),
        (4, 1, "System"),
        (1234, 99, "Game.exe"),
        (u32::MAX, u64::MAX, "Σπίτι 🎮.exe"),
    ];

    /// Check a property of a name that is encoded in UTF-16.
    fn with_name<T>(name: &str, check: impl FnOnce(ImageName) -> T) -> T {
        let units: Vec<_> = name.encode_utf16().map(u16::to_ne_bytes).collect();
        check(ImageName(&units))
    }

    fn assert_malformed(buffer: &[u8], layout: Layout, problem: &str) {
        let error = parse(buffer, BASE, layout).unwrap_err().to_string();
        assert!(error.contains(problem), "{error}");
    }

    #[test]
    fn all_processes_are_listed() {
        for layout in LAYOUTS {
            let buffer = list(layout, &PROCESSES);
            let processes = parse(&buffer, BASE, layout).unwrap();
            assert_eq!(processes.len(), PROCESSES.len());
            for (process, (pid, instance, name)) in processes.iter().zip(PROCESSES) {
                assert_eq!((process.pid, process.instance), (pid, instance));
                with_name(name, |name| assert_eq!(process.name, name));
            }
        }
    }

    /// Windows does not have to put a name right behind its record.
    #[test]
    fn names_may_be_anywhere_in_the_buffer() {
        let mut buffer = list(Layout::BASIC, &PROCESSES);
        let address = buffer.len() + BASE;
        buffer.extend(b"a\0.\0b\0");
        put(&mut buffer, 32, &6u16.to_ne_bytes());
        put(&mut buffer, 40, &address.to_ne_bytes());
        let processes = parse(&buffer, BASE, Layout::BASIC).unwrap();
        assert!(processes[0].name.stem().matches("a"));
    }

    #[test]
    fn truncated_lists_are_rejected() {
        for layout in LAYOUTS {
            let buffer = list(layout, &PROCESSES[1..3]);
            for length in 0..buffer.len() {
                assert!(parse(&buffer[..length], BASE, layout).is_err(), "{length}");
            }
        }
    }

    #[test]
    fn chains_that_leave_the_buffer_or_do_not_advance_are_rejected() {
        for layout in LAYOUTS {
            for (next, problem) in [
                (1, "overlap"),
                (u32::try_from(layout.size).unwrap() - 1, "overlap"),
                (0x1000, "outside"),
                (u32::MAX, "outside"),
            ] {
                let mut buffer = list(layout, &PROCESSES);
                put(&mut buffer, 0, &next.to_ne_bytes());
                assert_malformed(&buffer, layout, problem);
            }
        }
    }

    #[test]
    fn names_outside_of_the_buffer_are_rejected() {
        for layout in LAYOUTS {
            let valid = list(layout, &PROCESSES[2..3]);
            let end = BASE + valid.len();
            for address in [0, 1, BASE - 1, end - 1, end, usize::MAX] {
                let mut buffer = valid.clone();
                put(&mut buffer, layout.name + 8, &address.to_ne_bytes());
                assert_malformed(&buffer, layout, "outside");
            }

            let mut buffer = valid.clone();
            put(&mut buffer, layout.name, &u16::MAX.to_ne_bytes());
            assert_malformed(&buffer, layout, "outside");
            put(&mut buffer, layout.name, &3u16.to_ne_bytes());
            assert_malformed(&buffer, layout, "within a character");
        }
    }

    #[test]
    fn process_ids_out_of_range_are_rejected() {
        let mut buffer = list(Layout::BASIC, &PROCESSES);
        put(&mut buffer, Layout::BASIC.pid, &usize::MAX.to_ne_bytes());
        assert_malformed(&buffer, Layout::BASIC, "process ID");
    }

    #[test]
    fn stems_match_without_regard_to_case() {
        for (path, stem) in [
            ("C:\\Windows\\System32\\notepad.exe", "notepad"),
            ("C:\\Program Files (x86)\\Game Name\\game.exe", "game"),
            ("\\\\server\\share\\app.exe", "app"),
            ("..\\..\\game.exe", "game"),
            ("/usr/bin/app.exe", "app"),
            ("MyApp.EXE", "myapp"),
            ("GaMe.ExE", "game"),
            ("process", "process"),
            ("my.app.exe", "my.app"),
            ("app (1).exe", "app (1)"),
            ("app[test].exe", "app[test]"),
            ("ΟΔΟΣ.exe", "οδος"),
            ("İ.exe", "i\u{307}"),
            ("", ""),
        ] {
            with_name(path, |name| {
                assert!(name.stem().matches(stem), "{path}");
                assert!(!name.stem().matches(&format!("{stem}2")), "{path}");
                assert!(!name.stem().matches("other"), "{path}");
            });
        }
    }

    #[test]
    fn invalid_utf16_matches_nothing() {
        let name = ImageName(&[0xD800_u16.to_ne_bytes()]);
        for text in ["", "\u{FFFD}", "a"] {
            assert!(!name.matches(text));
        }
    }

    proptest! {
        /// The watch list is made with `str::to_lowercase`.
        #[test]
        fn stem_matches_the_lowercase_file_stem(
            dirs in prop::collection::vec("[a-zA-Z0-9_-]+", 0..5),
            name in "[^\\\\/\0]+"
        ) {
            let path = format!("C:\\{}\\{name}.exe", dirs.join("\\"));
            prop_assert!(with_name(&path, |path| path.stem().matches(&name.to_lowercase())));
        }

        #[test]
        fn arbitrary_bytes_do_not_panic(
            buffer in prop::collection::vec(any::<u8>(), 0..512),
            base in any::<usize>(),
        ) {
            for layout in LAYOUTS {
                let _ = parse(&buffer, base, layout);
            }
        }

        /// Reaches further into the parser than random bytes do.
        #[test]
        fn damaged_lists_do_not_panic(
            damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8),
        ) {
            for layout in LAYOUTS {
                let mut buffer = list(layout, &PROCESSES);
                for (index, byte) in &damage {
                    let index = index.index(buffer.len());
                    buffer[index] = *byte;
                }
                let _ = parse(&buffer, BASE, layout);
            }
        }
    }
}
