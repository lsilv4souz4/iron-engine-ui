//! `CMMotionManager` (Core Motion) read from a thread of its own.

use iron_platform::motion::{on_rotated_screen, GravityCell};
use iron_platform::{Gravity, MotionReadings, PlatformError, PlatformResult, WakeFn};
use objc2::encode::{Encode, Encoding};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send, MainThreadMarker};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Time between samples.
const PERIOD: Duration = Duration::from_millis(66);

#[link(name = "CoreMotion", kind = "framework")]
extern "C" {}

/// `CMAcceleration`: three `double`s.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Acceleration {
    x: f64,
    y: f64,
    z: f64,
}

// SAFETY: the `repr(C)` layout with three `double`s is that of the
// `CMAcceleration` struct, which has no tag in Objective-C.
unsafe impl Encode for Acceleration {
    const ENCODING: Encoding =
        Encoding::Struct("?", &[f64::ENCODING, f64::ENCODING, f64::ENCODING]);
}

/// The sensors, on until this is dropped.
#[derive(Debug)]
pub(crate) struct MotionThread {
    cell: GravityCell,
    /// Closed on drop, which ends the thread.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl MotionThread {
    pub(crate) fn start(wake: WakeFn) -> PlatformResult<Self> {
        let failed = |why: String| PlatformError::Failed(format!("motion sensors: {why}"));
        let (stop, stopped) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let cell = GravityCell::default();
        let samples = cell.clone();
        let thread = iron_engine_runtime::conductor::spawn_dedicated("iron-motion", move || {
            read(&ready, &samples, &stopped, &wake)
        })
        .map_err(|error| failed(error.to_string()))?;
        match started.recv() {
            Ok(true) => Ok(Self {
                cell,
                stop: Some(stop),
                thread: Some(thread),
            }),
            Ok(false) => Err(PlatformError::unsupported("motion sensors", "ios")),
            Err(_) => Err(failed("the thread ended".to_owned())),
        }
    }
}

impl Drop for MotionThread {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl MotionReadings for MotionThread {
    fn gravity(&self) -> Option<Gravity> {
        let quarters = crate::motion::quarters(interface_orientation());
        Some(on_rotated_screen(self.cell.get()?, quarters))
    }
}

/// `UIInterfaceOrientation` of the first scene of the app; 0 (unknown)
/// outside the main thread.
fn interface_orientation() -> isize {
    if MainThreadMarker::new().is_none() {
        return 0;
    }
    // SAFETY: documented properties of `UIApplication`, `UIWindow` and
    // `UIWindowScene`, on the main thread.
    unsafe {
        let app: Option<Retained<AnyObject>> = msg_send![class!(UIApplication), sharedApplication];
        let Some(app) = app else { return 0 };
        let windows: Option<Retained<AnyObject>> = msg_send![&app, windows];
        let Some(windows) = windows else { return 0 };
        let window: Option<Retained<AnyObject>> = msg_send![&windows, firstObject];
        let Some(window) = window else { return 0 };
        let scene: Option<Retained<AnyObject>> = msg_send![&window, windowScene];
        scene.map_or(0, |scene| msg_send![&scene, interfaceOrientation])
    }
}

/// Body of the thread: says whether there are sensors, then reads them until
/// the other end of `stop` closes.
fn read(ready: &mpsc::Sender<bool>, cell: &GravityCell, stop: &mpsc::Receiver<()>, wake: &WakeFn) {
    // SAFETY: `CMMotionManager` may be used from any thread; it is created,
    // used and released in this one only.
    unsafe {
        let manager: Retained<AnyObject> = msg_send![class!(CMMotionManager), new];
        let available: Bool = msg_send![&manager, isDeviceMotionAvailable];
        if !available.as_bool() {
            let _ = ready.send(false);
            return;
        }
        let _: () = msg_send![&manager, setDeviceMotionUpdateInterval: PERIOD.as_secs_f64()];
        let _: () = msg_send![&manager, startDeviceMotionUpdates];
        let _ = ready.send(true);
        while stop.recv_timeout(PERIOD) == Err(mpsc::RecvTimeoutError::Timeout) {
            autoreleasepool(|_| {
                let motion: Option<Retained<AnyObject>> = msg_send![&manager, deviceMotion];
                let Some(motion) = motion else { return };
                let gravity: Acceleration = msg_send![&motion, gravity];
                if cell.push(crate::motion::pull([gravity.x, gravity.y, gravity.z])) {
                    wake();
                }
            });
        }
        let _: () = msg_send![&manager, stopDeviceMotionUpdates];
    }
}
