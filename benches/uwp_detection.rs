//! Benchmarks for UWP detection and package family name extraction
//!
//! Targets: less than 2 ms per polling cycle, and 1.25 ms for 150 to 250 processes.

#[cfg(windows)]
#[expect(clippy::unwrap_used)]
#[expect(unsafe_code, reason = "Windows FFI to list and open processes")]
mod windows_benches {
    use criterion::{BenchmarkId, Criterion};
    use easyhdr::uwp::{detect_uwp_process, extract_package_family_name};
    use std::hint::black_box;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::core::Owned;

    pub(super) fn bench_family_name(c: &mut Criterion) {
        let full_names = [
            "Microsoft.WindowsCalculator_10.2103.8.0_x64__8wekyb3d8bbwe",
            "Microsoft.WindowsStore_12011.1001.1.0_x64__8wekyb3d8bbwe",
            "Microsoft.Photos_2023.11110.8002.0_arm64__8wekyb3d8bbwe",
            "Microsoft.DesktopAppInstaller_1.21.3133.0_neutral__8wekyb3d8bbwe",
            "Microsoft.MicrosoftEdge_44.19041.1266.0_neutral__8wekyb3d8bbwe",
            "Microsoft.Xbox.TCUI_1.24.10001.0_x64__8wekyb3d8bbwe",
            "Microsoft.WindowsTerminal_1.18.3181.0_x64__8wekyb3d8bbwe",
        ];
        c.bench_function("extract_package_family_name", |b| {
            b.iter(|| {
                for full_name in black_box(full_names) {
                    let _ = black_box(extract_package_family_name(full_name));
                }
            });
        });
        c.bench_function("extract_package_family_name_single", |b| {
            b.iter(|| extract_package_family_name(black_box(full_names[0])));
        });
    }

    pub(super) fn bench_detection(c: &mut Criterion) {
        let process_ids = process_ids();
        let first = |count: usize| &process_ids[..count.min(process_ids.len())];

        c.bench_function("uwp_detection_real_processes", |b| {
            b.iter(|| count_uwp(first(50)));
        });

        let mut group = c.benchmark_group("polling_cycle_overhead");
        group.bench_function("win32_only", |b| {
            b.iter(|| open_all(first(200)).count());
        });
        group.bench_function("win32_plus_uwp", |b| {
            b.iter(|| count_uwp(first(200)));
        });
        group.finish();

        let mut group = c.benchmark_group("uwp_detection_scaling");
        for count in [50, 100, 150, 200, 250] {
            let id = BenchmarkId::from_parameter(format!("{count}_processes"));
            group.bench_function(id, |b| b.iter(|| count_uwp(first(count))));
        }
        group.finish();
    }

    fn count_uwp(process_ids: &[u32]) -> usize {
        open_all(process_ids)
            // SAFETY: the handle is open, with the rights that detection needs.
            .filter(|process| matches!(unsafe { detect_uwp_process(**process) }, Ok(Some(_))))
            .count()
    }

    /// Open the processes that allow it.
    fn open_all(process_ids: &[u32]) -> impl Iterator<Item = Owned<HANDLE>> {
        black_box(process_ids).iter().filter_map(|&id| {
            // SAFETY: nothing else closes the new handle.
            unsafe {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
                Some(Owned::new(process))
            }
        })
    }

    fn process_ids() -> Vec<u32> {
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>().try_into().unwrap(),
            ..Default::default()
        };
        let mut process_ids = Vec::new();
        // SAFETY: nothing else closes the snapshot, and `entry` has its size set.
        unsafe {
            let snapshot = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap());
            let mut next = Process32FirstW(*snapshot, &raw mut entry);
            while next.is_ok() {
                process_ids.push(entry.th32ProcessID);
                next = Process32NextW(*snapshot, &raw mut entry);
            }
        }
        process_ids
    }
}

#[cfg(windows)]
criterion::criterion_group!(
    benches,
    windows_benches::bench_family_name,
    windows_benches::bench_detection
);
#[cfg(windows)]
criterion::criterion_main!(benches);

#[cfg(not(windows))]
fn main() {}
