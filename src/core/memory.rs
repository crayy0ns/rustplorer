/// Real process-tree memory measurement and OS working-set trimming.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryStats {
    pub total_mb: usize,
    pub process_count: usize,
}

#[cfg(target_os = "windows")]
mod win_mem {
    use super::MemoryStats;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_SET_QUOTA: u32 = 0x0100;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentProcess() -> Handle;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
        fn Process32FirstW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> Handle;
        fn CloseHandle(h_object: Handle) -> i32;
        fn SetProcessWorkingSetSize(
            h_process: Handle,
            dw_minimum_working_set_size: usize,
            dw_maximum_working_set_size: usize,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: Handle,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    fn collect_tree_pids() -> Vec<u32> {
        let self_pid = unsafe { GetCurrentProcessId() };
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return vec![self_pid];
        }

        let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };

        let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
        while ok != 0 {
            if entry.th32_process_id != 0 && entry.th32_parent_process_id != entry.th32_process_id {
                children_map
                    .entry(entry.th32_parent_process_id)
                    .or_default()
                    .push(entry.th32_process_id);
            }
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }
        unsafe {
            CloseHandle(snap);
        }

        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        let mut result = Vec::new();
        visited.insert(self_pid);
        queue.push_back(self_pid);

        while let Some(pid) = queue.pop_front() {
            result.push(pid);
            if let Some(kids) = children_map.get(&pid) {
                for &kid in kids {
                    if visited.insert(kid) {
                        queue.push_back(kid);
                    }
                }
            }
        }
        result
    }

    fn process_working_set(handle: Handle) -> usize {
        let mut pmc = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut pmc, pmc.cb) };
        if ok != 0 {
            pmc.working_set_size
        } else {
            0
        }
    }

    pub fn measure() -> MemoryStats {
        let pids = collect_tree_pids();
        let mut total_bytes: usize = 0;
        let mut count: usize = 0;

        for pid in pids {
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !h.is_null() {
                let ws = process_working_set(h);
                if ws > 0 {
                    total_bytes = total_bytes.saturating_add(ws);
                    count += 1;
                }
                unsafe {
                    CloseHandle(h);
                }
            }
        }

        if count == 0 {
            let ws = process_working_set(unsafe { GetCurrentProcess() });
            return MemoryStats {
                total_mb: (ws / (1024 * 1024)).max(1),
                process_count: 1,
            };
        }

        MemoryStats {
            total_mb: total_bytes / (1024 * 1024),
            process_count: count,
        }
    }

    pub fn trim() -> MemoryStats {
        unsafe {
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
        let pids = collect_tree_pids();
        for pid in pids {
            let h = unsafe {
                OpenProcess(
                    PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    pid,
                )
            };
            if !h.is_null() {
                unsafe {
                    SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
                    CloseHandle(h);
                }
            }
        }
        measure()
    }
}

#[cfg(target_os = "linux")]
mod linux_mem {
    use super::MemoryStats;

    pub fn measure() -> MemoryStats {
        let mut kb: usize = 0;
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    kb = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    break;
                }
            }
        }
        MemoryStats {
            total_mb: kb / 1024,
            process_count: 1,
        }
    }
}

/// Measures current working-set RAM used by Rustplorer and its child WebView processes.
pub fn measure_browser_memory() -> MemoryStats {
    #[cfg(target_os = "windows")]
    {
        win_mem::measure()
    }
    #[cfg(target_os = "linux")]
    {
        linux_mem::measure()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        MemoryStats::default()
    }
}

/// Trims unused physical working-set pages from Rustplorer and its child WebView processes, returning updated stats.
pub fn trim_browser_memory() -> MemoryStats {
    #[cfg(target_os = "windows")]
    {
        win_mem::trim()
    }
    #[cfg(not(target_os = "windows"))]
    {
        measure_browser_memory()
    }
}
