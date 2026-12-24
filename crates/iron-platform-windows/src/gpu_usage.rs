//! What this process uses of the GPU, by the counters of the system the Task
//! Manager shows: time of each engine, dedicated and shared memory.
//!
//! The library that reads them (`pdh.dll`) is loaded by the first reading, not
//! with the program: an app nobody measures never pays for it.

use iron_platform::GpuProcessUsage;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

const PDH_FMT_DOUBLE: u32 = 0x200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[repr(C)]
struct CounterValue {
    status: u32,
    value: f64,
}

#[repr(C)]
struct CounterItem {
    name: *const u16,
    data: CounterValue,
}

type Open = unsafe extern "system" fn(*const u16, usize, *mut isize) -> u32;
type Add = unsafe extern "system" fn(isize, *const u16, usize, *mut isize) -> u32;
type Collect = unsafe extern "system" fn(isize) -> u32;
type Read = unsafe extern "system" fn(isize, u32, *mut u32, *mut u32, *mut c_void) -> u32;

/// An open query. It lives as long as the process: the rates are between one
/// reading and the next.
struct Query {
    handle: isize,
    collect: Collect,
    read: Read,
    engines: isize,
    dedicated: isize,
    shared: isize,
    /// Readings so far: a rate needs two.
    readings: u32,
}

enum State {
    Closed,
    Open(Query),
    /// This Windows has no such counters (before 10 1709, or a server without
    /// them): not asked again.
    Unavailable,
}

static STATE: Mutex<State> = Mutex::new(State::Closed);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

impl Query {
    fn open() -> Option<Self> {
        let name = wide("pdh.dll");
        // SAFETY: `name` is zero-terminated and outlives the call; the flag
        // looks only in the system folder. The library is never unloaded, so
        // the functions below stay valid.
        let library = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if library.is_null() {
            return None;
        }
        // SAFETY: a live module and zero-terminated names.
        let find = |name: &std::ffi::CStr| unsafe { GetProcAddress(library, name.as_ptr().cast()) };
        // SAFETY: each type is the documented signature of the function of
        // that name (handles and `DWORD_PTR` are pointer-sized integers).
        let (open, add, collect, read) = unsafe {
            (
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Open>(find(
                    c"PdhOpenQueryW",
                )?),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Add>(find(
                    c"PdhAddEnglishCounterW",
                )?),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Collect>(find(
                    c"PdhCollectQueryData",
                )?),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Read>(find(
                    c"PdhGetFormattedCounterArrayW",
                )?),
            )
        };
        let mut handle = 0isize;
        // SAFETY: the documented call for live data, with a valid out-parameter.
        if unsafe { open(std::ptr::null(), 0, &mut handle) } != 0 {
            return None;
        }
        let counter = |path: &str| {
            let path = wide(path);
            let mut counter = 0isize;
            // SAFETY: the open query, a zero-terminated path and a valid
            // out-parameter.
            (unsafe { add(handle, path.as_ptr(), 0, &mut counter) } == 0).then_some(counter)
        };
        Some(Self {
            handle,
            collect,
            read,
            engines: counter(r"\GPU Engine(*)\Utilization Percentage")?,
            dedicated: counter(r"\GPU Process Memory(*)\Dedicated Usage")?,
            shared: counter(r"\GPU Process Memory(*)\Shared Usage")?,
            readings: 0,
        })
    }

    /// The instances of this process: name and value. `None` when the counter
    /// has no data yet.
    fn values(&self, counter: isize, mine: &str) -> Option<Vec<(String, f64)>> {
        let (mut bytes, mut count) = (0u32, 0u32);
        // SAFETY: asks for the size only (null buffer), as documented.
        let status = unsafe {
            (self.read)(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if status != PDH_MORE_DATA {
            return None;
        }
        // u64 elements keep the items aligned; the names follow them.
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        // SAFETY: `buffer` has the `bytes` the call asked for and is writable.
        let status = unsafe {
            (self.read)(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                buffer.as_mut_ptr().cast(),
            )
        };
        if status != 0 {
            return None;
        }
        // SAFETY: on success the buffer starts with `count` items.
        let items = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<CounterItem>(), count as usize)
        };
        Some(
            items
                .iter()
                // 0 and 1: valid, and valid with new data.
                .filter(|item| item.data.status <= 1 && !item.name.is_null())
                .filter_map(|item| {
                    // SAFETY: a zero-terminated name inside `buffer`.
                    let name = unsafe { windows_sys_string(item.name) };
                    name.starts_with(mine).then_some((name, item.data.value))
                })
                .collect(),
        )
    }

    fn sample(&mut self) -> Option<GpuProcessUsage> {
        // SAFETY: the open query.
        if unsafe { (self.collect)(self.handle) } != 0 {
            return None;
        }
        self.readings = self.readings.saturating_add(1);
        let mine = format!("pid_{}_", std::process::id());
        let sum = |counter| -> Option<u64> {
            let values = self.values(counter, &mine)?;
            Some(values.iter().map(|(_, v)| v.max(0.0) as u64).sum())
        };
        let mut usage = GpuProcessUsage {
            dedicated_bytes: sum(self.dedicated),
            shared_bytes: sum(self.shared),
            ..GpuProcessUsage::default()
        };
        if self.readings > 1 {
            if let Some(values) = self.values(self.engines, &mine) {
                for (name, percent) in values {
                    let share = percent.max(0.0) / 100.0;
                    let kind = name.rsplit("engtype_").next().unwrap_or("other");
                    *usage.utilization.get_or_insert(0.0) += share;
                    if share <= 0.0 {
                        continue;
                    }
                    match usage.engines.iter_mut().find(|(k, _)| k == kind) {
                        Some((_, total)) => *total += share,
                        None => usage.engines.push((kind.to_owned(), share)),
                    }
                }
                // No engine of this process: it did not draw.
                usage.utilization.get_or_insert(0.0);
            }
        }
        Some(usage)
    }
}

/// # Safety
/// `text` points to a zero-terminated UTF-16 string.
unsafe fn windows_sys_string(text: *const u16) -> String {
    let mut len = 0usize;
    while *text.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
}

/// One reading; `None` where Windows does not count it.
pub(crate) fn gpu_usage() -> Option<GpuProcessUsage> {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(*state, State::Closed) {
        *state = Query::open().map_or(State::Unavailable, State::Open);
    }
    match &mut *state {
        State::Open(query) => query.sample(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    /// A process that draws nothing uses no GPU, and says so twice.
    #[test]
    fn a_process_without_a_window_rests() {
        let Some(first) = super::gpu_usage() else {
            eprintln!("SKIPPED (no GPU counters): this Windows does not have them");
            return;
        };
        assert_eq!(first.utilization, None, "a rate needs two readings");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let second = super::gpu_usage().unwrap_or_default();
        assert!(second.utilization.unwrap_or(0.0) < 0.01, "{second:?}");
    }
}
