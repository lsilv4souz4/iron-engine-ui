//! The thread that reads the gravity sensor (`ASensorManager`, NDK).

use iron_platform::motion::{on_rotated_screen, GravityCell};
use iron_platform::{Gravity, MotionReadings, PlatformError, PlatformResult, WakeFn};
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;

/// `ASENSOR_TYPE_GRAVITY` and `ASENSOR_TYPE_ACCELEROMETER`.
const GRAVITY: c_int = 9;
const ACCELEROMETER: c_int = 1;
/// Time between samples, microseconds.
const PERIOD_US: i32 = 66_000;
/// `ALOOPER_PREPARE_ALLOW_NON_CALLBACKS`: without it the looper refuses a queue
/// read by polling, and only says so in the system log.
const ALLOW_NON_CALLBACKS: c_int = 1;
/// Identifier of the sensor queue in the looper; any positive number.
const QUEUE: c_int = 1;

/// `ASensorEvent`; `data` starts with the three axes.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SensorEvent {
    version: i32,
    sensor: i32,
    kind: i32,
    reserved: i32,
    timestamp: i64,
    data: [f32; 16],
    flags: u32,
    reserved_end: [i32; 3],
}

type Callback = Option<unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int>;

#[link(name = "android")]
extern "C" {
    fn ALooper_prepare(opts: c_int) -> *mut c_void;
    fn ALooper_acquire(looper: *mut c_void);
    fn ALooper_release(looper: *mut c_void);
    fn ALooper_wake(looper: *mut c_void);
    fn ALooper_pollOnce(
        timeout_ms: c_int,
        fd: *mut c_int,
        events: *mut c_int,
        data: *mut *mut c_void,
    ) -> c_int;
    fn ASensorManager_getInstance() -> *mut c_void;
    fn ASensorManager_getDefaultSensor(manager: *mut c_void, kind: c_int) -> *const c_void;
    fn ASensorManager_createEventQueue(
        manager: *mut c_void,
        looper: *mut c_void,
        ident: c_int,
        callback: Callback,
        data: *mut c_void,
    ) -> *mut c_void;
    fn ASensorManager_destroyEventQueue(manager: *mut c_void, queue: *mut c_void) -> c_int;
    fn ASensorEventQueue_enableSensor(queue: *mut c_void, sensor: *const c_void) -> c_int;
    fn ASensorEventQueue_disableSensor(queue: *mut c_void, sensor: *const c_void) -> c_int;
    fn ASensorEventQueue_setEventRate(
        queue: *mut c_void,
        sensor: *const c_void,
        usec: i32,
    ) -> c_int;
    fn ASensorEventQueue_getEvents(
        queue: *mut c_void,
        events: *mut SensorEvent,
        count: usize,
    ) -> isize;
}

/// A reference to the looper of the sensor thread.
struct Looper(*mut c_void);

// SAFETY: an acquired `ALooper` may be woken and released from any thread.
unsafe impl Send for Looper {}

impl Drop for Looper {
    fn drop(&mut self) {
        // SAFETY: balances the `ALooper_acquire` of `read`.
        unsafe { ALooper_release(self.0) }
    }
}

/// The sensor, on until this is dropped.
pub(crate) struct SensorThread {
    cell: GravityCell,
    stop: Arc<AtomicBool>,
    looper: Looper,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for SensorThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensorThread")
            .field("cell", &self.cell)
            .finish_non_exhaustive()
    }
}

impl SensorThread {
    pub(crate) fn start(wake: WakeFn) -> PlatformResult<Self> {
        let failed = |why: &str| PlatformError::Failed(format!("motion sensors: {why}"));
        let (cell, stop) = (GravityCell::default(), Arc::new(AtomicBool::new(false)));
        let (ready, started) = mpsc::channel();
        let (samples, stopped) = (cell.clone(), stop.clone());
        let thread = iron_engine_runtime::conductor::spawn_dedicated("iron-motion", move || {
            read(&ready, &samples, &stopped, &wake)
        })
        .map_err(|error| failed(&error.to_string()))?;
        let looper = started
            .recv()
            .map_err(|_| failed("the thread ended"))?
            .ok_or_else(|| PlatformError::unsupported("motion sensors", "android"))?;
        Ok(Self {
            cell,
            stop,
            looper,
            thread: Some(thread),
        })
    }
}

impl Drop for SensorThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // SAFETY: the looper is kept alive by the reference in `self`.
        unsafe { ALooper_wake(self.looper.0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl MotionReadings for SensorThread {
    fn gravity(&self) -> Option<Gravity> {
        let quarters = crate::motion::screen_rotation().unwrap_or(0);
        Some(on_rotated_screen(self.cell.get()?, quarters))
    }
}

/// Body of the thread: says whether there is a sensor, then reads it until
/// `stop`.
fn read(
    ready: &mpsc::Sender<Option<Looper>>,
    cell: &GravityCell,
    stop: &AtomicBool,
    wake: &WakeFn,
) {
    // SAFETY: NDK calls with their documented signatures. The looper is the
    // one of this thread; the manager and the sensors are singletons of the
    // process; the queue is used only here and destroyed at the end.
    unsafe {
        let manager = ASensorManager_getInstance();
        let sensor = match manager.is_null() {
            true => std::ptr::null(),
            false => [GRAVITY, ACCELEROMETER]
                .into_iter()
                .map(|kind| ASensorManager_getDefaultSensor(manager, kind))
                .find(|sensor| !sensor.is_null())
                .unwrap_or(std::ptr::null()),
        };
        let looper = ALooper_prepare(ALLOW_NON_CALLBACKS);
        if sensor.is_null() || looper.is_null() {
            let _ = ready.send(None);
            return;
        }
        let queue =
            ASensorManager_createEventQueue(manager, looper, QUEUE, None, std::ptr::null_mut());
        if queue.is_null() || ASensorEventQueue_enableSensor(queue, sensor) < 0 {
            if !queue.is_null() {
                ASensorManager_destroyEventQueue(manager, queue);
            }
            let _ = ready.send(None);
            return;
        }
        ASensorEventQueue_setEventRate(queue, sensor, PERIOD_US);
        ALooper_acquire(looper);
        let _ = ready.send(Some(Looper(looper)));
        while !stop.load(Ordering::Acquire) {
            let null = std::ptr::null_mut();
            ALooper_pollOnce(-1, null, null, std::ptr::null_mut());
            let mut turned = false;
            let mut event = SensorEvent::default();
            while ASensorEventQueue_getEvents(queue, &mut event, 1) > 0 {
                let [x, y, z, ..] = event.data;
                turned |= cell.push(crate::motion::pull([x, y, z]));
            }
            if turned && !stop.load(Ordering::Acquire) {
                wake();
            }
        }
        ASensorEventQueue_disableSensor(queue, sensor);
        ASensorManager_destroyEventQueue(manager, queue);
    }
}
