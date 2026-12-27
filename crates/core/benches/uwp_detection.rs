//! Benchmarks for UWP detection and package family name extraction
//!
//! The process monitor looks up each process only once, so this is not the cost of a scan. See
//! `process_monitor_bench` for that.

#[cfg(windows)]
#[expect(clippy::unwrap_used)]
#[expect(unsafe_code, reason = "Windows FFI to list and open processes")]
mod windows_benches {
    use criterion::{BenchmarkId, Criterion};
    use easyhdr::uwp::{detect_uwp_process, extract_package_family_name};
    use std::hint::black_box;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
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
        let mut process_ids = vec![0; 4096];
        let mut length = 0;
        // SAFETY: the vector is writable for its size, and `length` is a live local variable.
        unsafe {
            EnumProcesses(
                process_ids.as_mut_ptr(),
                size_of_val(process_ids.as_slice()).try_into().unwrap(),
                &raw mut length,
            )
        }
        .unwrap();
        process_ids.truncate(length as usize / size_of::<u32>());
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
