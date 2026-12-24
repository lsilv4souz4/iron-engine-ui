//! The stack of another thread of this process, for the hang watch: where
//! the UI thread is while it does not answer.
//!
//! The thread is stopped only for the time it takes to read its registers
//! and copy its stack; nothing that could wait for a lock it holds runs
//! meanwhile (no allocation, no lookup of unwind tables). The copy is walked
//! after the thread runs again. Names come from `dbghelp.dll`, loaded on the
//! first capture: functions of the system always have one, the app's own
//! when its symbols (the `.pdb`) are next to it; otherwise a frame reads
//! `module+0xoffset`.

mod names;

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, HMODULE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetCurrentThreadId, GetCurrentThreadStackLimits,
    GetThreadId,
};

/// Frames kept of one stack.
const MAX_FRAMES: usize = 48;
/// See `MAX_STACK_BYTES`; on other processors nothing is copied.
#[cfg(target_arch = "x86_64")]
const MAX_COPY: usize = MAX_STACK_BYTES;
#[cfg(not(target_arch = "x86_64"))]
const MAX_COPY: usize = 0;
/// The largest stack copied. A thread with more in use gives no frames: a
/// copy cut short would be walked past its end.
#[cfg(target_arch = "x86_64")]
const MAX_STACK_BYTES: usize = 16 * 1024 * 1024;

/// A thread whose stack another thread can read.
#[derive(Debug)]
pub struct ThreadStack {
    /// A handle of the thread, owned.
    thread: usize,
    /// The end of its stack (the highest address).
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    base: usize,
    /// Room for a copy of the whole stack, kept between captures.
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    copy: std::sync::Mutex<Vec<u64>>,
}

/// Why the stack of a thread could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackError(&'static str);

impl StackError {
    /// The reason, in plain words.
    pub fn reason(self) -> &'static str {
        self.0
    }
}

impl std::fmt::Display for StackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for StackError {}

impl ThreadStack {
    /// The calling thread, to be read later from another one.
    pub fn of_current_thread() -> Option<Self> {
        let mut thread: HANDLE = std::ptr::null_mut();
        let (mut low, mut base) = (0usize, 0usize);
        // SAFETY: pseudo-handles of this process and thread; the outputs are
        // valid locals.
        let ok = unsafe {
            GetCurrentThreadStackLimits(&mut low, &mut base);
            DuplicateHandle(
                GetCurrentProcess(),
                GetCurrentThread(),
                GetCurrentProcess(),
                &mut thread,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        (ok != 0 && !thread.is_null() && base > low).then(|| Self {
            thread: thread as usize,
            base,
            // Pages of it are only touched when a stack that deep is copied.
            copy: std::sync::Mutex::new(vec![0u64; (base - low).min(MAX_COPY) / 8]),
        })
    }

    /// The frames of the thread now, the innermost first. Fails on the
    /// thread itself and on a processor other than x86-64.
    pub fn capture(&self) -> Result<Vec<String>, StackError> {
        let thread = self.thread as HANDLE;
        // SAFETY: `thread` is the handle this value owns.
        if unsafe { GetThreadId(thread) == GetCurrentThreadId() } {
            return Err(StackError("a thread cannot read its own stack this way"));
        }
        let addresses = self.addresses(thread).map_err(StackError)?;
        if addresses.is_empty() {
            return Err(StackError("the stack could not be walked"));
        }
        Ok(names(&addresses))
    }

    #[cfg(target_arch = "x86_64")]
    fn addresses(&self, thread: HANDLE) -> Result<Vec<u64>, &'static str> {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            GetThreadContext, ReadProcessMemory, RtlLookupFunctionEntry, RtlVirtualUnwind, CONTEXT,
            CONTEXT_FULL_AMD64, UNW_FLAG_NHANDLER,
        };
        use windows_sys::Win32::System::Threading::{ResumeThread, SuspendThread};

        /// The system wants the registers at an address multiple of 16.
        #[repr(C, align(16))]
        struct Registers(CONTEXT);

        // Everything is allocated before the thread stops.
        let mut copy = self
            .copy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut frames = Vec::with_capacity(MAX_FRAMES);
        // SAFETY: plain data, valid as zeros.
        let mut registers: Registers = unsafe { std::mem::zeroed() };
        registers.0.ContextFlags = CONTEXT_FULL_AMD64;
        let context = &mut registers.0;

        // SAFETY: the handle is of a thread of this process. Between the
        // stop and the restart only the registers are read and the stack
        // copied: all of it, from its top (Rsp, checked to be inside the
        // stack) to its end, memory the thread has in use, and only when
        // the buffer holds all of it. The system makes the copy: a page that
        // cannot be read ends it with an error, not with the program.
        let (top, words, read) = unsafe {
            if SuspendThread(thread) == u32::MAX {
                return Err("the thread could not be stopped");
            }
            let read = GetThreadContext(thread, context) != 0;
            let top = context.Rsp as usize & !7;
            let inside = read && top < self.base && (self.base - top) / 8 <= copy.len();
            let words = if inside { (self.base - top) / 8 } else { 0 };
            let copied = words > 0
                && ReadProcessMemory(
                    GetCurrentProcess(),
                    top as *const c_void,
                    copy.as_mut_ptr().cast(),
                    words * 8,
                    std::ptr::null_mut(),
                ) != 0;
            ResumeThread(thread);
            let words = if copied { words } else { 0 };
            (top as u64, words, read)
        };
        if !read {
            return Err("the registers of the thread could not be read");
        }
        if words == 0 {
            return Err("the stack of the thread could not be copied");
        }

        // The thread runs again. The copy is walked as if it were the
        // stack: what pointed into the stack now points into the copy.
        let copied = top..top + (words as u64) * 8;
        let start = copy.as_ptr() as u64;
        let moved = |value: u64| {
            if copied.contains(&value) {
                value - top + start
            } else {
                value
            }
        };
        for word in copy.iter_mut().take(words) {
            *word = moved(*word);
        }
        for register in [
            &mut context.Rsp,
            &mut context.Rbp,
            &mut context.Rbx,
            &mut context.Rsi,
            &mut context.Rdi,
            &mut context.R12,
            &mut context.R13,
            &mut context.R14,
            &mut context.R15,
        ] {
            *register = moved(*register);
        }
        let walked = start..start + (words as u64) * 8;
        while frames.len() < MAX_FRAMES && context.Rip != 0 {
            frames.push(context.Rip);
            // The copy goes to the end of the stack: a walk that stays
            // inside it and goes up reads nothing outside.
            let below = context.Rsp;
            if !walked.contains(&below) {
                break;
            }
            let mut image = 0u64;
            // SAFETY: looks the address up in the unwind tables of the
            // loaded modules; `image` is a valid local.
            let entry =
                unsafe { RtlLookupFunctionEntry(context.Rip, &mut image, std::ptr::null_mut()) };
            if entry.is_null() {
                // A function that touches no stack: the caller is at its top.
                let at = ((context.Rsp - start) / 8) as usize;
                let Some(caller) = copy.get(at).filter(|_| at < words) else {
                    break;
                };
                context.Rip = *caller;
                context.Rsp += 8;
            } else {
                let (mut data, mut frame) = (std::ptr::null_mut::<c_void>(), 0u64);
                // SAFETY: the entry is the one of this address; the
                // registers point into the copy, checked above to have room
                // for what the unwind of one frame reads.
                unsafe {
                    RtlVirtualUnwind(
                        UNW_FLAG_NHANDLER,
                        image,
                        context.Rip,
                        entry,
                        context,
                        &mut data,
                        &mut frame,
                        std::ptr::null_mut(),
                    );
                }
            }
            // A frame that does not go up is not a frame: stop.
            if context.Rsp <= below {
                break;
            }
        }
        Ok(frames)
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn addresses(&self, _: HANDLE) -> Result<Vec<u64>, &'static str> {
        Err("no stack of another thread on this processor")
    }
}

impl Drop for ThreadStack {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed once.
        unsafe {
            CloseHandle(self.thread as HANDLE);
        }
    }
}

/// `module+0xoffset` of a code address.
fn module_offset(address: u64) -> String {
    let mut module: HMODULE = std::ptr::null_mut();
    let mut path = [0u16; 260];
    // SAFETY: with FROM_ADDRESS the "name" is an address inside the module;
    // the buffers are valid locals of the sizes given.
    let len = unsafe {
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        ) == 0
        {
            return format!("0x{address:x}");
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    let path = String::from_utf16_lossy(path.get(..len).unwrap_or_default());
    let file = path.rsplit(['\\', '/']).next().unwrap_or_default();
    format!("{file}+0x{:x}", address.saturating_sub(module as u64))
}

type SymSetOptions = unsafe extern "system" fn(u32) -> u32;
type SymInitializeW = unsafe extern "system" fn(HANDLE, *const u16, i32) -> i32;
type SymRefreshModuleList = unsafe extern "system" fn(HANDLE) -> i32;
type SymFromAddrW = unsafe extern "system" fn(HANDLE, u64, *mut u64, *mut SymbolInfo) -> i32;
type SymGetLineFromAddrW64 = unsafe extern "system" fn(HANDLE, u64, *mut u32, *mut Line) -> i32;

const NAME_LEN: usize = 512;

/// `SYMBOL_INFOW` with room for the name.
#[repr(C)]
struct SymbolInfo {
    size_of_struct: u32,
    type_index: u32,
    reserved: [u64; 2],
    index: u32,
    size: u32,
    mod_base: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    name_len: u32,
    max_name_len: u32,
    name: [u16; NAME_LEN],
}

/// `IMAGEHLP_LINEW64`.
#[repr(C)]
struct Line {
    size_of_struct: u32,
    key: *mut c_void,
    line_number: u32,
    file_name: *const u16,
    address: u64,
}

/// The symbol functions of `dbghelp.dll`, loaded when first needed so that
/// no app pays for the library at startup.
struct Symbols {
    refresh: SymRefreshModuleList,
    from_addr: SymFromAddrW,
    line: SymGetLineFromAddrW64,
}

// Each function pointer is typed by the field or the binding it goes to.
#[allow(clippy::missing_transmute_annotations)]
fn symbols() -> Option<&'static Symbols> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    static SYMBOLS: std::sync::OnceLock<Option<Symbols>> = std::sync::OnceLock::new();
    SYMBOLS
        .get_or_init(|| {
            let name: Vec<u16> = "dbghelp.dll\0".encode_utf16().collect();
            // SAFETY: a system library by name; each function is looked up by
            // its documented name and called with its documented signature.
            unsafe {
                let library = LoadLibraryW(name.as_ptr());
                if library.is_null() {
                    return None;
                }
                let find = |name: &'static [u8]| GetProcAddress(library, name.as_ptr());
                let options: SymSetOptions = std::mem::transmute(find(b"SymSetOptions\0")?);
                let initialize: SymInitializeW = std::mem::transmute(find(b"SymInitializeW\0")?);
                let symbols = Symbols {
                    refresh: std::mem::transmute::<_, SymRefreshModuleList>(find(
                        b"SymRefreshModuleList\0",
                    )?),
                    from_addr: std::mem::transmute::<_, SymFromAddrW>(find(b"SymFromAddrW\0")?),
                    line: std::mem::transmute::<_, SymGetLineFromAddrW64>(find(
                        b"SymGetLineFromAddrW64\0",
                    )?),
                };
                // Undecorated names, lines, and symbols read only when asked.
                options(0x2 | 0x4 | 0x10);
                // The symbols of the app are looked for next to its program.
                let mut program = [0u16; 520];
                let len =
                    GetModuleFileNameW(std::ptr::null_mut(), program.as_mut_ptr(), 519) as usize;
                let program = String::from_utf16_lossy(program.get(..len).unwrap_or_default());
                let folder = program
                    .rsplit_once(['\\', '/'])
                    .map_or(".", |(folder, _)| folder);
                let search: Vec<u16> = format!("{folder}\0").encode_utf16().collect();
                // Fails when the process is already initialized (by a panic
                // backtrace): the symbols work all the same.
                initialize(GetCurrentProcess(), search.as_ptr(), 1);
                Some(symbols)
            }
        })
        .as_ref()
}

/// `dbghelp.dll` takes one caller at a time. Rust's own backtraces hold a
/// mutex of this name around it; taking the same one keeps both apart.
struct SymbolLock(HANDLE);

impl SymbolLock {
    fn take() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            CreateMutexA, GetCurrentProcessId, WaitForSingleObject,
        };
        // SAFETY: a named mutex of this process, waited for at most 2 s.
        unsafe {
            let name = format!("Local\\RustBacktraceMutex{:08X}\0", GetCurrentProcessId());
            let mutex = CreateMutexA(std::ptr::null(), 0, name.as_ptr());
            if mutex.is_null() {
                return None;
            }
            // 0: taken; 0x80: taken after its owner ended.
            match WaitForSingleObject(mutex, 2000) {
                0 | 0x80 => Some(Self(mutex)),
                _ => {
                    CloseHandle(mutex);
                    None
                }
            }
        }
    }
}

impl Drop for SymbolLock {
    fn drop(&mut self) {
        // SAFETY: the mutex is held and owned by this value.
        unsafe {
            windows_sys::Win32::System::Threading::ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// The frames as text: the function (and its line, with symbols), or the
/// module and the offset in it.
fn names(addresses: &[u64]) -> Vec<String> {
    let symbols = symbols();
    let lock = symbols.and_then(|_| SymbolLock::take());
    let symbols = symbols.filter(|_| lock.is_some());
    // SAFETY: the pseudo-handle of this process.
    let process = unsafe { GetCurrentProcess() };
    if let Some(symbols) = symbols {
        // Modules loaded since the last capture.
        // SAFETY: under the symbol lock.
        unsafe {
            (symbols.refresh)(process);
        }
    }
    addresses
        .iter()
        .enumerate()
        .map(|(at, &address)| {
            // A caller's address is the one after its call.
            let inside = if at == 0 {
                address
            } else {
                address.saturating_sub(1)
            };
            let place = module_offset(address);
            let Some(name) = symbols.and_then(|symbols| function(symbols, process, inside)) else {
                return place;
            };
            let module = place.split('+').next().unwrap_or_default();
            let module = module.rsplit_once('.').map_or(module, |(stem, _)| stem);
            format!("{module}!{name}")
        })
        .collect()
}

fn function(symbols: &Symbols, process: HANDLE, address: u64) -> Option<String> {
    // SAFETY: plain data, valid as zeros.
    let mut info: SymbolInfo = unsafe { std::mem::zeroed() };
    // The size of the system's struct, which ends in a name of one unit.
    info.size_of_struct = 88;
    info.max_name_len = NAME_LEN as u32;
    let mut displacement = 0u64;
    // SAFETY: under the symbol lock; the struct says its own sizes.
    if unsafe { (symbols.from_addr)(process, address, &mut displacement, &mut info) } == 0 {
        return None;
    }
    let len = (info.name_len as usize).min(NAME_LEN);
    let name = String::from_utf16_lossy(info.name.get(..len).unwrap_or_default());
    if name.is_empty() {
        return None;
    }
    // Without debug information the name is the compiler's own.
    let name = names::readable(&name).unwrap_or(name);
    // SAFETY: plain data, valid as zeros.
    let mut line: Line = unsafe { std::mem::zeroed() };
    line.size_of_struct = std::mem::size_of::<Line>() as u32;
    let mut column = 0u32;
    // SAFETY: under the symbol lock; on success the file name is a string
    // of the library, valid until its next call, copied here.
    let at = unsafe {
        if (symbols.line)(process, address, &mut column, &mut line) != 0
            && !line.file_name.is_null()
        {
            let mut len = 0;
            while len < 1024 && *line.file_name.add(len) != 0 {
                len += 1;
            }
            let file = String::from_utf16_lossy(std::slice::from_raw_parts(line.file_name, len));
            let file = file.replace('\\', "/");
            let short: Vec<&str> = file.rsplit('/').take(3).collect();
            let short: Vec<&str> = short.into_iter().rev().collect();
            format!(" ({}:{})", short.join("/"), line.line_number)
        } else {
            String::new()
        }
    };
    Some(format!("{name}{at}"))
}

#[cfg(test)]
#[allow(clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[inline(never)]
    fn parked_in_this_function(ready: &mpsc::Sender<ThreadStack>, done: &mpsc::Receiver<()>) {
        if let Some(stack) = ThreadStack::of_current_thread() {
            let _ = ready.send(stack);
        }
        // Blocked in the system, like a UI thread that waits on something.
        // Something is left to do after the wait: an optimized build would
        // otherwise jump into `recv` and take this function off the stack.
        std::hint::black_box(done.recv().is_ok());
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn the_stack_of_a_blocked_thread_names_where_it_is() {
        let (ready, stack) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        let thread = std::thread::spawn(move || parked_in_this_function(&ready, &done));
        let stack = stack
            .recv()
            .unwrap_or_else(|_| panic!("no handle of the thread"));
        std::thread::sleep(std::time::Duration::from_millis(50));

        // Many times: the thread always runs again and the walk never fails.
        let mut frames = Vec::new();
        for _ in 0..200 {
            frames = stack.capture().unwrap_or_else(|why| panic!("{why}"));
        }
        let _ = finish.send(());
        let _ = thread.join();

        assert!(frames.len() >= 4, "{frames:#?}");
        // The system function it waits in comes first; the test binary has
        // its symbols, so the function of this file is named too.
        assert!(frames[0].to_lowercase().starts_with("ntdll"), "{frames:#?}");
        assert!(
            frames
                .iter()
                .any(|frame| frame.contains("parked_in_this_function")),
            "{frames:#?}"
        );
    }

    #[inline(never)]
    fn with_a_big_frame(ready: &mpsc::Sender<ThreadStack>, done: &mpsc::Receiver<()>) {
        // More stack in one frame than a short copy would hold.
        let mut room = [0u8; 400 * 1024];
        std::hint::black_box(&mut room);
        parked_in_this_function(ready, done);
        std::hint::black_box(&mut room);
    }

    /// A function with a large frame is walked through, not past the copy.
    #[test]
    #[cfg(target_arch = "x86_64")]
    fn a_large_frame_is_walked_through() {
        let (ready, stack) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || with_a_big_frame(&ready, &done))
            .unwrap_or_else(|why| panic!("{why}"));
        let stack = stack
            .recv()
            .unwrap_or_else(|_| panic!("no handle of the thread"));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut frames = Vec::new();
        for _ in 0..50 {
            frames = stack.capture().unwrap_or_else(|why| panic!("{why}"));
        }
        let _ = finish.send(());
        let _ = thread.join();
        let big = frames
            .iter()
            .position(|frame| frame.contains("with_a_big_frame"));
        // The frames outside the large one are there too.
        assert!(big.is_some_and(|at| at + 2 < frames.len()), "{frames:#?}");
    }

    #[test]
    fn a_thread_does_not_read_its_own_stack() {
        let stack = ThreadStack::of_current_thread();
        assert!(stack.is_some_and(|stack| stack.capture().is_err()));
    }
}
