//! Performance counters that sysinfo doesn't cover. English counter names are used so it
//! works on any Windows display language.

use std::collections::HashMap;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::System::Performance::*;

const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_FMT_NOCAP100: u32 = 0x8000;

const SINGLE: [(&str, &str); 14] = [
    ("user", r"\Processor(_Total)\% User Time"),
    ("system", r"\Processor(_Total)\% Privileged Time"),
    ("performance", r"\Processor Information(_Total)\% Processor Performance"),
    ("processes", r"\System\Processes"),
    ("threads", r"\System\Threads"),
    ("disk_read", r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
    ("disk_write", r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
    ("modified", r"\Memory\Modified Page List Bytes"),
    ("standby_normal", r"\Memory\Standby Cache Normal Priority Bytes"),
    ("standby_reserve", r"\Memory\Standby Cache Reserve Bytes"),
    ("standby_core", r"\Memory\Standby Cache Core Bytes"),
    ("nonpaged", r"\Memory\Pool Nonpaged Bytes"),
    ("committed", r"\Memory\Committed Bytes"),
    ("commit_limit", r"\Memory\Commit Limit"),
];

const ARRAYS: [(&str, &str); 3] = [
    ("gpu_engine", r"\GPU Engine(*)\Utilization Percentage"),
    ("gpu_dedicated", r"\GPU Adapter Memory(*)\Dedicated Usage"),
    ("gpu_shared", r"\GPU Adapter Memory(*)\Shared Usage"),
];

pub struct Pdh {
    query: isize,
    counters: HashMap<&'static str, isize>,
}

#[derive(Default)]
pub struct PdhSample {
    pub values: HashMap<&'static str, f64>,
    /// 0..1, like Task Manager's GPU column: the busiest engine.
    pub gpu: Option<f32>,
    /// Per-process GPU use, 0..1.
    pub gpu_by_pid: HashMap<u32, f32>,
    pub gpu_dedicated: u64,
    pub gpu_shared: u64,
}

impl PdhSample {
    pub fn get(&self, key: &str) -> f64 {
        self.values.get(key).copied().unwrap_or(0.0)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl Pdh {
    pub fn new() -> Option<Self> {
        let mut query: isize = 0;
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut counters = HashMap::new();
        for (key, path) in SINGLE.iter().chain(ARRAYS.iter()) {
            let path = wide(path);
            let mut counter: isize = 0;
            if unsafe { PdhAddEnglishCounterW(query, path.as_ptr() as PCWSTR, 0, &mut counter) } == 0 {
                counters.insert(*key, counter);
            }
        }
        unsafe { PdhCollectQueryData(query) };
        Some(Self { query, counters })
    }

    pub fn sample(&mut self) -> PdhSample {
        unsafe { PdhCollectQueryData(self.query) };
        let mut out = PdhSample::default();
        for (key, _) in SINGLE {
            if let Some(v) = self.counters.get(key).and_then(|c| single(*c)) {
                out.values.insert(key, v);
            }
        }
        if let Some(items) = self.counters.get("gpu_engine").and_then(|c| array(*c)) {
            // Instances look like "pid_1234_luid_0x0_0x1234_phys_0_eng_3_engtype_3D". Summing every
            // process per engine and taking the busiest engine matches Task Manager.
            let mut engines: HashMap<String, f64> = HashMap::new();
            for (name, value) in &items {
                let engine = name.find("_luid_").map(|i| name[i..].to_string()).unwrap_or_else(|| name.clone());
                *engines.entry(engine).or_default() += value;
                if let Some(pid) = name.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|p| p.parse().ok()) {
                    let entry = out.gpu_by_pid.entry(pid).or_insert(0.0);
                    *entry = entry.max((*value / 100.0) as f32);
                }
            }
            let busiest = engines.values().cloned().fold(0.0, f64::max);
            out.gpu = Some((busiest / 100.0).clamp(0.0, 1.0) as f32);
        }
        if let Some(items) = self.counters.get("gpu_dedicated").and_then(|c| array(*c)) {
            out.gpu_dedicated = items.iter().map(|(_, v)| *v as u64).sum();
        }
        if let Some(items) = self.counters.get("gpu_shared").and_then(|c| array(*c)) {
            out.gpu_shared = items.iter().map(|(_, v)| *v as u64).sum();
        }
        out
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn single(counter: isize) -> Option<f64> {
    let mut value: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
    let status = unsafe {
        PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, std::ptr::null_mut(), &mut value)
    };
    (status == 0 && value.CStatus == 0).then(|| unsafe { value.Anonymous.doubleValue })
}

fn array(counter: isize) -> Option<Vec<(String, f64)>> {
    let mut size = 0u32;
    let mut count = 0u32;
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, &mut size, &mut count, std::ptr::null_mut())
    };
    if status != PDH_MORE_DATA || size == 0 {
        return None;
    }
    // u64 storage keeps the item array 8-byte aligned.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let items = buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let status = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, &mut size, &mut count, items) };
    if status != 0 {
        return None;
    }
    let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
    Some(
        items
            .iter()
            .filter(|i| i.FmtValue.CStatus == 0)
            .map(|i| (unsafe { pwstr_to_string(i.szName) }, unsafe { i.FmtValue.Anonymous.doubleValue }))
            .collect(),
    )
}

pub unsafe fn pwstr_to_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}
