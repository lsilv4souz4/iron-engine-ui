//! In-memory, deterministic platform for tests. No method touches the
//! OS, opens a window, launches a process or reads a clock.

use crate::{
    storage::check_key, Clipboard, Feedback, FeedbackKind, FileDialogRequest, GpuAdapterId,
    GpuMemoryMonitor, KeyValueStorage, MenuActionFn, MessageRequest, MessageResponse,
    NativeDialogs, NativeMenu, NativeMenuBar, NativeWindowHandle, NativeWindowQueries, OsFamily,
    OsMemoryBudget, OsVideoMemorySample, PickRequest, PlatformError, PlatformResult,
    PlatformServices, PointerMetrics, PreferencesSubscription, ProcessMetrics, SafeAreaInsets,
    StorageProvider, SystemPreferences, SystemPreferencesProvider, UrlOpener, WakeFn,
    WindowCapabilities,
};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// In-memory storage; keys follow the same rules as the real one.
#[derive(Debug, Default)]
pub struct MemoryStorage {
    entries: Mutex<HashMap<String, Vec<u8>>>,
}

impl KeyValueStorage for MemoryStorage {
    fn read(&self, key: &str) -> PlatformResult<Option<Vec<u8>>> {
        check_key(key)?;
        Ok(lock(&self.entries).get(key).cloned())
    }

    fn write(&self, key: &str, value: &[u8]) -> PlatformResult<()> {
        check_key(key)?;
        lock(&self.entries).insert(key.to_owned(), value.to_vec());
        Ok(())
    }

    fn remove(&self, key: &str) -> PlatformResult<()> {
        check_key(key)?;
        lock(&self.entries).remove(key);
        Ok(())
    }

    fn update(
        &self,
        key: &str,
        edit: &mut dyn FnMut(Option<&[u8]>) -> crate::storage::StorageEdit,
    ) -> PlatformResult<()> {
        use crate::storage::StorageEdit;
        check_key(key)?;
        // One step: the map stays locked from the read to the write.
        let mut entries = lock(&self.entries);
        match edit(entries.get(key).map(Vec::as_slice)) {
            StorageEdit::Keep => {}
            StorageEdit::Write(value) => {
                entries.insert(key.to_owned(), value);
            }
            StorageEdit::Remove => {
                entries.remove(key);
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
struct MockSubscription {
    active: Arc<AtomicBool>,
}

impl PreferencesSubscription for MockSubscription {}

impl Drop for MockSubscription {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

#[derive(Debug)]
struct MockMonitor {
    sample: Arc<Mutex<Option<OsVideoMemorySample>>>,
}

impl GpuMemoryMonitor for MockMonitor {
    fn sample(&self) -> PlatformResult<OsVideoMemorySample> {
        (*lock(&self.sample))
            .ok_or_else(|| PlatformError::Failed("no memory sample configured".into()))
    }
}

#[derive(Default)]
struct State {
    preferences: SystemPreferences,
    subscribers: Vec<(Arc<AtomicBool>, WakeFn)>,
    motion_watchers: Vec<(Arc<AtomicBool>, WakeFn)>,
    low_memory_notice: Option<WakeFn>,
    clipboard: String,
    clipboard_fails: bool,
    file_responses: VecDeque<PlatformResult<Option<PathBuf>>>,
    message_responses: VecDeque<MessageResponse>,
    file_requests: Vec<FileDialogRequest>,
    message_requests: Vec<MessageRequest>,
    opened_urls: Vec<String>,
    pick_responses: VecDeque<PlatformResult<Vec<PathBuf>>>,
    pick_requests: Vec<PickRequest>,
    revealed: Vec<PathBuf>,
    stores: HashMap<String, Arc<MemoryStorage>>,
    pointer: Option<[i32; 2]>,
    window_at: Option<NativeWindowHandle>,
    captured: Option<NativeWindowHandle>,
    pointer_metrics: Option<PointerMetrics>,
    safe_area: Option<SafeAreaInsets>,
    cpu_time: Option<Duration>,
    menu_supported: bool,
    menus: Option<Vec<NativeMenu>>,
    menu_action: Option<MenuActionFn>,
    presented: Option<PresentedPixels>,
    presents: usize,
    present_ends: usize,
    feedback_calls: Vec<FeedbackCall>,
    haptics_supported: bool,
    sounds_supported: bool,
}

/// The last frame handed to [`NativeWindowQueries::present_pixels`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedPixels {
    /// Window the frame went to.
    pub window: NativeWindowHandle,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// RGBA rows, top to bottom.
    pub rgba: Vec<u8>,
}

/// Channel of a [`FeedbackCall`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackChannel {
    /// [`Feedback::haptic`].
    Haptic,
    /// [`Feedback::sound`].
    Sound,
}

/// One call the mock's [`Feedback`] played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FeedbackCall {
    /// Channel asked.
    pub channel: FeedbackChannel,
    /// What happened in the interface.
    pub kind: FeedbackKind,
}

/// Implements all contracts with inspectable state.
pub struct MockPlatform {
    state: Mutex<State>,
    video_sample: Arc<Mutex<Option<OsVideoMemorySample>>>,
    gravity: Arc<Mutex<Option<[f32; 3]>>>,
}

impl std::fmt::Debug for MockPlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockPlatform").finish_non_exhaustive()
    }
}

impl Default for MockPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl MockPlatform {
    /// Simulated platform with no initial state (no queued answers).
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
            video_sample: Arc::new(Mutex::new(None)),
            gravity: Arc::default(),
        }
    }

    /// Bundle ready to inject, plus the mock to inspect/configure.
    pub fn services() -> (PlatformServices, Arc<MockPlatform>) {
        let mock = Arc::new(Self::new());
        let services = PlatformServices {
            family: OsFamily::Other,
            preferences: mock.clone(),
            memory: mock.clone(),
            clipboard: mock.clone(),
            dialogs: mock.clone(),
            url: mock.clone(),
            storage: mock.clone(),
            window: mock.clone(),
            process: mock.clone(),
            menu: mock.clone(),
            feedback: mock.clone(),
            motion: mock.clone(),
        };
        (services, mock)
    }

    /// Sets the system preferences returned by `read`.
    pub fn set_preferences(&self, preferences: SystemPreferences) {
        lock(&self.state).preferences = preferences;
    }

    /// The system runs out of memory: calls whoever asked to be told.
    /// `false` when nobody did.
    pub fn run_out_of_memory(&self) -> bool {
        let notice = lock(&self.state).low_memory_notice.clone();
        notice.inspect(|notice| notice()).is_some()
    }

    /// Turns the device: its sensor now reads `gravity`, in the axes of the
    /// screen. Returns how many were watching.
    pub fn tilt(&self, gravity: [f32; 3]) -> usize {
        let wakes: Vec<WakeFn> = {
            *lock(&self.gravity) = Some(gravity);
            let mut state = lock(&self.state);
            state
                .motion_watchers
                .retain(|(active, _)| active.load(Ordering::Acquire));
            let watchers = state.motion_watchers.iter();
            watchers.map(|(_, wake)| wake.clone()).collect()
        };
        for wake in &wakes {
            wake();
        }
        wakes.len()
    }

    /// Wakes the live subscribers, as the OS would on a theme change.
    pub fn fire_preferences_changed(&self) -> usize {
        let wakes: Vec<WakeFn> = lock(&self.state)
            .subscribers
            .iter()
            .filter(|(active, _)| active.load(Ordering::Acquire))
            .map(|(_, wake)| wake.clone())
            .collect();
        for wake in &wakes {
            wake();
        }
        wakes.len()
    }

    /// Sets the video memory sample returned by the monitor.
    pub fn set_video_sample(&self, sample: Option<OsVideoMemorySample>) {
        *lock(&self.video_sample) = sample;
    }

    /// Makes the clipboard fail (or work again).
    pub fn set_clipboard_failure(&self, fails: bool) {
        lock(&self.state).clipboard_fails = fails;
    }

    /// File dialog answers, consumed in order; empty queue = cancelled.
    pub fn push_file_response(&self, response: PlatformResult<Option<PathBuf>>) {
        lock(&self.state).file_responses.push_back(response);
    }

    /// Queues the answer of the next native message.
    pub fn push_message_response(&self, response: MessageResponse) {
        lock(&self.state).message_responses.push_back(response);
    }

    /// File dialog requests received so far.
    pub fn file_requests(&self) -> Vec<FileDialogRequest> {
        lock(&self.state).file_requests.clone()
    }

    /// Message requests received so far.
    pub fn message_requests(&self) -> Vec<MessageRequest> {
        lock(&self.state).message_requests.clone()
    }

    /// `pick` answers, consumed in order; empty queue = cancelled.
    pub fn push_pick_response(&self, response: PlatformResult<Vec<PathBuf>>) {
        lock(&self.state).pick_responses.push_back(response);
    }

    /// Selection requests received so far.
    pub fn pick_requests(&self) -> Vec<PickRequest> {
        lock(&self.state).pick_requests.clone()
    }

    /// Paths requested from `reveal_in_file_manager` so far.
    pub fn revealed_paths(&self) -> Vec<PathBuf> {
        lock(&self.state).revealed.clone()
    }

    /// URLs that have been opened so far.
    pub fn opened_urls(&self) -> Vec<String> {
        lock(&self.state).opened_urls.clone()
    }

    /// Sets the pointer position and the window under it.
    pub fn set_pointer(&self, point: Option<[i32; 2]>, window_at: Option<NativeWindowHandle>) {
        let mut state = lock(&self.state);
        state.pointer = point;
        state.window_at = window_at;
    }

    /// Sets the window that captures the mouse.
    pub fn set_captured_window(&self, window: Option<NativeWindowHandle>) {
        lock(&self.state).captured = window;
    }

    /// Sets the user's pointer metrics.
    pub fn set_pointer_metrics(&self, metrics: Option<PointerMetrics>) {
        lock(&self.state).pointer_metrics = metrics;
    }

    /// Sets the strips covered by the system (`None` = no answer).
    pub fn set_safe_area(&self, insets: Option<SafeAreaInsets>) {
        lock(&self.state).safe_area = insets;
    }

    /// Sets the process CPU time.
    pub fn set_cpu_time(&self, time: Option<Duration>) {
        lock(&self.state).cpu_time = time;
    }

    /// Turns the simulated menu bar on or off (off by default).
    pub fn set_menu_supported(&self, supported: bool) {
        lock(&self.state).menu_supported = supported;
    }

    /// Menus of the last installation; `None` without an installation.
    pub fn installed_menus(&self) -> Option<Vec<NativeMenu>> {
        lock(&self.state).menus.clone()
    }

    /// The last frame presented without the GPU, if any.
    pub fn presented_pixels(&self) -> Option<PresentedPixels> {
        lock(&self.state).presented.clone()
    }

    /// How many frames were presented without the GPU.
    pub fn present_count(&self) -> usize {
        lock(&self.state).presents
    }

    /// How many times the window went back to the GPU
    /// (`end_present_pixels`).
    pub fn present_end_count(&self) -> usize {
        lock(&self.state).present_ends
    }

    /// Turns the simulated haptics and interface sounds on or off (both
    /// off by default, as on a desktop).
    pub fn set_feedback_supported(&self, haptics: bool, sounds: bool) {
        let mut state = lock(&self.state);
        state.haptics_supported = haptics;
        state.sounds_supported = sounds;
    }

    /// Feedback played so far, in order (calls to an unsupported channel are
    /// refused and not listed).
    pub fn feedback_calls(&self) -> Vec<FeedbackCall> {
        lock(&self.state).feedback_calls.clone()
    }

    /// Forgets the feedback played so far.
    pub fn clear_feedback_calls(&self) {
        lock(&self.state).feedback_calls.clear();
    }

    fn play_feedback(&self, channel: FeedbackChannel, kind: FeedbackKind) -> PlatformResult<()> {
        let mut state = lock(&self.state);
        let (supported, feature) = match channel {
            FeedbackChannel::Haptic => (state.haptics_supported, "haptics"),
            FeedbackChannel::Sound => (state.sounds_supported, "interface sounds"),
        };
        if !supported {
            return Err(PlatformError::Unsupported {
                platform: "mock",
                feature,
            });
        }
        state.feedback_calls.push(FeedbackCall { channel, kind });
        Ok(())
    }

    /// Activates an item as the system would; `false` without installed menus.
    pub fn activate_menu_item(&self, id: &str) -> bool {
        let action = lock(&self.state).menu_action.clone();
        match action {
            Some(action) => {
                action(id);
                true
            }
            None => false,
        }
    }
}

impl SystemPreferencesProvider for MockPlatform {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        Ok(lock(&self.state).preferences)
    }

    fn subscribe(
        &self,
        window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        if window == 0 {
            return Err(PlatformError::InvalidInput("null window".into()));
        }
        let active = Arc::new(AtomicBool::new(true));
        lock(&self.state).subscribers.push((active.clone(), wake));
        Ok(Box::new(MockSubscription { active }))
    }
}

impl OsMemoryBudget for MockPlatform {
    fn supports_gpu_budget(&self) -> bool {
        true
    }

    fn open_gpu_monitor(&self, adapter: GpuAdapterId) -> PlatformResult<Box<dyn GpuMemoryMonitor>> {
        if adapter.vendor == 0 || adapter.device == 0 {
            return Err(PlatformError::InvalidInput("unknown GPU identity".into()));
        }
        Ok(Box::new(MockMonitor {
            sample: self.video_sample.clone(),
        }))
    }
}

impl Clipboard for MockPlatform {
    fn get_text(&self) -> PlatformResult<String> {
        let state = lock(&self.state);
        if state.clipboard_fails {
            return Err(PlatformError::Failed("clipboard busy".into()));
        }
        Ok(state.clipboard.clone())
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        let mut state = lock(&self.state);
        if state.clipboard_fails {
            return Err(PlatformError::Failed("clipboard busy".into()));
        }
        state.clipboard = text.to_owned();
        Ok(())
    }
}

impl NativeDialogs for MockPlatform {
    fn open_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        let mut state = lock(&self.state);
        state.file_requests.push(request.clone());
        state.file_responses.pop_front().unwrap_or(Ok(None))
    }

    fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        self.open_file(request)
    }

    fn message(&self, request: &MessageRequest) -> PlatformResult<MessageResponse> {
        let mut state = lock(&self.state);
        state.message_requests.push(request.clone());
        Ok(state
            .message_responses
            .pop_front()
            .unwrap_or(MessageResponse::Cancel))
    }

    fn pick(&self, request: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
        let mut state = lock(&self.state);
        state.pick_requests.push(request.clone());
        state.pick_responses.pop_front().unwrap_or(Ok(Vec::new()))
    }

    fn reveal_in_file_manager(&self, path: &std::path::Path) -> PlatformResult<()> {
        if path.as_os_str().is_empty() {
            return Err(PlatformError::InvalidInput("empty path".into()));
        }
        lock(&self.state).revealed.push(path.to_path_buf());
        Ok(())
    }
}

impl UrlOpener for MockPlatform {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        lock(&self.state).opened_urls.push(url.to_owned());
        Ok(())
    }
}

impl StorageProvider for MockPlatform {
    fn open(&self, application: &str) -> PlatformResult<Arc<dyn KeyValueStorage>> {
        crate::storage::check_key(application)?;
        let store = lock(&self.state)
            .stores
            .entry(application.to_owned())
            .or_default()
            .clone();
        Ok(store)
    }
}

impl NativeWindowQueries for MockPlatform {
    fn capabilities(&self) -> WindowCapabilities {
        WindowCapabilities {
            pointer_position: true,
            window_at_point: true,
            mouse_capture: true,
            pointer_metrics: true,
            safe_area: true,
        }
    }

    fn pointer_screen(&self) -> Option<[i32; 2]> {
        lock(&self.state).pointer
    }

    fn top_window_at(&self, _point: [i32; 2]) -> Option<NativeWindowHandle> {
        lock(&self.state).window_at
    }

    fn captured_window(&self) -> Option<NativeWindowHandle> {
        lock(&self.state).captured
    }

    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
        lock(&self.state)
            .pointer_metrics
            .ok_or_else(|| PlatformError::Failed("metrics not configured".into()))
    }

    fn safe_area(&self, _window: NativeWindowHandle) -> PlatformResult<SafeAreaInsets> {
        lock(&self.state)
            .safe_area
            .ok_or_else(|| PlatformError::Failed("system areas not configured".into()))
    }

    fn present_pixels(
        &self,
        window: NativeWindowHandle,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> PlatformResult<()> {
        if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
            return Err(PlatformError::InvalidInput(
                "pixels do not match the size".into(),
            ));
        }
        let mut state = lock(&self.state);
        state.presents += 1;
        state.presented = Some(PresentedPixels {
            window,
            width,
            height,
            rgba: rgba.to_vec(),
        });
        Ok(())
    }

    fn end_present_pixels(&self, _window: NativeWindowHandle) -> PlatformResult<()> {
        lock(&self.state).present_ends += 1;
        Ok(())
    }
}

impl ProcessMetrics for MockPlatform {
    fn cpu_time(&self) -> Option<Duration> {
        lock(&self.state).cpu_time
    }
    fn watch_low_memory(&self, notice: WakeFn) -> PlatformResult<()> {
        lock(&self.state).low_memory_notice = Some(notice);
        Ok(())
    }
}

impl NativeMenuBar for MockPlatform {
    fn is_supported(&self) -> bool {
        lock(&self.state).menu_supported
    }

    fn install(&self, menus: &[NativeMenu], on_action: MenuActionFn) -> PlatformResult<()> {
        let mut state = lock(&self.state);
        if !state.menu_supported {
            return Err(PlatformError::Unsupported {
                platform: "mock",
                feature: "menu bar",
            });
        }
        state.menus = Some(menus.to_vec());
        state.menu_action = Some(on_action);
        Ok(())
    }

    fn clear(&self) -> PlatformResult<()> {
        let mut state = lock(&self.state);
        state.menus = None;
        state.menu_action = None;
        Ok(())
    }
}

/// The sensor of the mock, on while this lives.
#[derive(Debug)]
struct MockMotion {
    active: Arc<AtomicBool>,
    gravity: Arc<Mutex<Option<[f32; 3]>>>,
}

impl Drop for MockMotion {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

impl crate::MotionReadings for MockMotion {
    fn gravity(&self) -> Option<[f32; 3]> {
        *lock(&self.gravity)
    }
}

impl crate::MotionSensor for MockPlatform {
    fn watch_gravity(&self, wake: WakeFn) -> PlatformResult<Box<dyn crate::MotionReadings>> {
        let active = Arc::new(AtomicBool::new(true));
        let watcher = (active.clone(), wake);
        lock(&self.state).motion_watchers.push(watcher);
        Ok(Box::new(MockMotion {
            active,
            gravity: self.gravity.clone(),
        }))
    }
}

impl Feedback for MockPlatform {
    fn feedback_platform(&self) -> &'static str {
        "mock"
    }

    fn supports_haptics(&self) -> bool {
        lock(&self.state).haptics_supported
    }

    fn supports_sounds(&self) -> bool {
        lock(&self.state).sounds_supported
    }

    fn haptic(&self, kind: FeedbackKind) -> PlatformResult<()> {
        self.play_feedback(FeedbackChannel::Haptic, kind)
    }

    fn sound(&self, kind: FeedbackKind) -> PlatformResult<()> {
        self.play_feedback(FeedbackChannel::Sound, kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorScheme;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn preferences_are_configurable_and_subscriptions_cancel_on_drop() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert_eq!(services.preferences.read()?, SystemPreferences::default());
        mock.set_preferences(SystemPreferences {
            color_scheme: Some(ColorScheme::Dark),
            reduced_motion: Some(true),
            text_scale: Some(1.25),
            ..Default::default()
        });
        assert_eq!(
            services.preferences.read()?.color_scheme,
            Some(ColorScheme::Dark)
        );
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let subscription = services.preferences.subscribe(
            7,
            Arc::new(move || {
                c.fetch_add(1, Ordering::Relaxed);
            }),
        )?;
        assert_eq!(mock.fire_preferences_changed(), 1);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        drop(subscription);
        assert_eq!(mock.fire_preferences_changed(), 0);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(services.preferences.subscribe(0, Arc::new(|| {})).is_err());
        Ok(())
    }

    #[test]
    fn feedback_records_the_kinds_in_order_per_supported_channel() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert!(!services.feedback.is_supported());
        assert!(services
            .feedback
            .haptic(FeedbackKind::Tap)
            .is_err_and(|e| e.is_unsupported()));
        assert!(
            mock.feedback_calls().is_empty(),
            "a refused call is not listed"
        );
        mock.set_feedback_supported(true, false);
        assert!(services.feedback.supports_haptics() && !services.feedback.supports_sounds());
        services.feedback.haptic(FeedbackKind::Tap)?;
        services.feedback.perform(FeedbackKind::Error)?;
        assert!(services
            .feedback
            .sound(FeedbackKind::Error)
            .is_err_and(|e| e.is_unsupported()));
        mock.set_feedback_supported(true, true);
        services.feedback.perform(FeedbackKind::Success)?;
        let haptic = |kind| FeedbackCall {
            channel: FeedbackChannel::Haptic,
            kind,
        };
        assert_eq!(
            mock.feedback_calls(),
            vec![
                haptic(FeedbackKind::Tap),
                haptic(FeedbackKind::Error),
                haptic(FeedbackKind::Success),
                FeedbackCall {
                    channel: FeedbackChannel::Sound,
                    kind: FeedbackKind::Success,
                },
            ]
        );
        mock.clear_feedback_calls();
        assert!(mock.feedback_calls().is_empty());
        Ok(())
    }

    #[test]
    fn memory_monitor_reports_the_configured_sample() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert!(services.memory.supports_gpu_budget());
        let id = GpuAdapterId {
            vendor: 0x10DE,
            device: 1,
        };
        let monitor = services.memory.open_gpu_monitor(id)?;
        assert!(monitor.sample().is_err());
        let sample = OsVideoMemorySample {
            adapter_luid: 9,
            local_usage: 10,
            local_budget: 100,
            non_local_usage: 1,
            non_local_budget: 50,
        };
        mock.set_video_sample(Some(sample));
        assert_eq!(monitor.sample()?, sample);
        assert!(services
            .memory
            .open_gpu_monitor(GpuAdapterId {
                vendor: 0,
                device: 0
            })
            .is_err());
        Ok(())
    }

    #[test]
    fn clipboard_round_trips_text_exactly_and_can_fail() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert_eq!(services.clipboard.get_text()?, "");
        services.clipboard.set_text("line 1\r\nline 2\n🚀\n")?;
        assert_eq!(services.clipboard.get_text()?, "line 1\r\nline 2\n🚀\n");
        mock.set_clipboard_failure(true);
        assert!(services.clipboard.get_text().is_err());
        assert!(services.clipboard.set_text("x").is_err());
        Ok(())
    }

    #[test]
    fn dialogs_consume_queued_responses_and_record_requests() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        let request = FileDialogRequest {
            title: "Open".into(),
            ..Default::default()
        };
        assert_eq!(services.dialogs.open_file(&request)?, None);
        mock.push_file_response(Ok(Some("a.txt".into())));
        mock.push_file_response(Err(PlatformError::Failed("denied".into())));
        assert_eq!(
            services.dialogs.save_file(&request)?,
            Some(PathBuf::from("a.txt"))
        );
        assert!(services.dialogs.open_file(&request).is_err());
        assert_eq!(mock.file_requests().len(), 3);
        mock.push_message_response(MessageResponse::Yes);
        let message = MessageRequest {
            title: "t".into(),
            text: "x".into(),
            ..Default::default()
        };
        assert_eq!(services.dialogs.message(&message)?, MessageResponse::Yes);
        assert_eq!(services.dialogs.message(&message)?, MessageResponse::Cancel);
        assert_eq!(mock.message_requests().len(), 2);
        Ok(())
    }

    #[test]
    fn url_opener_validates_then_records_without_launching() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        services.url.open_url("https://example.com")?;
        assert!(services.url.open_url("file:///C:/x.exe").is_err());
        assert_eq!(mock.opened_urls(), vec!["https://example.com"]);
        Ok(())
    }

    #[test]
    fn storage_is_per_application_and_validates_keys() -> PlatformResult<()> {
        let (services, _mock) = MockPlatform::services();
        let a = services.storage.open("app-a")?;
        let b = services.storage.open("app-b")?;
        a.write("layout.json", b"{}")?;
        assert_eq!(a.read("layout.json")?, Some(b"{}".to_vec()));
        assert_eq!(b.read("layout.json")?, None);
        assert_eq!(
            services.storage.open("app-a")?.read("layout.json")?,
            Some(b"{}".to_vec())
        );
        a.remove("layout.json")?;
        assert_eq!(a.read("layout.json")?, None);
        assert!(a.write("../x", b"").is_err());
        assert!(services.storage.open("a/b").is_err());
        Ok(())
    }

    #[test]
    fn window_queries_and_process_metrics_are_configurable() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert!(services.window.capabilities().supports_native_panel_drag());
        assert_eq!(services.window.pointer_screen(), None);
        mock.set_pointer(Some([-10, 20]), Some(42));
        mock.set_captured_window(Some(42));
        assert_eq!(services.window.pointer_screen(), Some([-10, 20]));
        assert_eq!(services.window.top_window_at([-10, 20]), Some(42));
        assert_eq!(services.window.captured_window(), Some(42));
        assert!(services.window.pointer_metrics().is_err());
        let metrics = PointerMetrics {
            double_click: Duration::from_millis(500),
            drag_threshold_dp: 4.0,
            double_click_slop_dp: 4.0,
        };
        mock.set_pointer_metrics(Some(metrics));
        assert_eq!(services.window.pointer_metrics()?, metrics);
        assert_eq!(services.process.cpu_time(), None);
        mock.set_cpu_time(Some(Duration::from_secs(2)));
        assert_eq!(services.process.cpu_time(), Some(Duration::from_secs(2)));
        Ok(())
    }

    /// The mock keeps the last frame presented without the GPU and
    /// refuses pixels that do not match the size; the stubs answer
    /// `Unsupported`.
    #[test]
    fn present_pixels_records_the_last_frame() -> PlatformResult<()> {
        let (services, mock) = MockPlatform::services();
        assert_eq!(mock.presented_pixels(), None);
        assert!(services.window.present_pixels(7, 2, 1, &[0; 4]).is_err());
        services.window.present_pixels(7, 1, 1, &[1, 2, 3, 255])?;
        services.window.present_pixels(7, 2, 1, &[9; 8])?;
        assert_eq!(mock.present_count(), 2);
        let last = mock.presented_pixels();
        assert_eq!(
            last.as_ref().map(|p| (p.window, p.width, p.height)),
            Some((7, 2, 1))
        );
        assert_eq!(last.map(|p| p.rgba), Some(vec![9; 8]));
        let stubs = crate::stubs::stub_services(crate::OsFamily::Linux);
        assert!(stubs
            .window
            .present_pixels(7, 1, 1, &[0; 4])
            .is_err_and(|e| e.is_unsupported()));
        Ok(())
    }
}
