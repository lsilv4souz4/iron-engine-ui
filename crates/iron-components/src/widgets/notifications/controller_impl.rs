//! Implementation of `NotificationController`: queue, actions and results.

use super::*;

impl NotificationController {
    /// Controller with 3 visible, at the bottom right. Keeps the `MainHandle`
    /// of this thread's host (if any) to arm deadlines coming from workers.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(State {
                key: next_key(),
                visible: Vec::new(),
                queue: VecDeque::new(),
                max_visible: DEFAULT_MAX_VISIBLE,
                position: ToastPosition::default(),
                paused: false,
                revision: 0,
                next_id: 1,
                wakers: Vec::new(),
                handle: current_main_handle(),
                on_result: None,
            })),
        }
    }

    /// Uses `handle` to arm deadlines (useful when the controller is created outside
    /// the UI thread).
    pub fn with_main_handle(self, handle: MainHandle) -> Self {
        self.lock().handle = Some(handle);
        self
    }

    /// Sets the maximum number of toasts visible at the same time.
    pub fn with_max_visible(self, max: usize) -> Self {
        self.set_max_visible(max);
        self
    }

    /// Sets the stack position.
    pub fn with_position(self, position: ToastPosition) -> Self {
        self.set_position(position);
        self
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn resolve_handle(state: &State) -> Option<MainHandle> {
        current_main_handle().or_else(|| state.handle.clone())
    }

    /// Called once per finished notification (from any thread).
    pub fn set_on_result(
        &self,
        callback: impl Fn(&ActiveNotification, NotificationResult) + Send + Sync + 'static,
    ) {
        self.lock().on_result = Some(Arc::new(callback));
    }

    /// Maximum number of toasts visible at the same time (minimum 1).
    pub fn set_max_visible(&self, max: usize) {
        let outcome = {
            let mut s = self.lock();
            s.max_visible = max.max(1);
            let mut out = Outcome::default();
            self.promote(&mut s, &mut out);
            out.changed = true;
            s.revision += 1;
            out
        };
        self.emit(outcome);
    }

    /// Maximum number of toasts visible at the same time.
    pub fn max_visible(&self) -> usize {
        self.lock().max_visible
    }

    /// Changes the stack position.
    pub fn set_position(&self, position: ToastPosition) {
        let changed = {
            let mut s = self.lock();
            let changed = s.position != position;
            s.position = position;
            if changed {
                s.revision += 1;
            }
            changed
        };
        if changed {
            self.emit(Outcome {
                changed: true,
                ..Outcome::default()
            });
        }
    }

    /// Current stack position.
    pub fn position(&self) -> ToastPosition {
        self.lock().position
    }

    pub(crate) fn allocate_id(&self) -> NotificationId {
        let mut s = self.lock();
        let id = s.next_id;
        s.next_id += 1;
        id
    }

    /// Shows `notification` (or queues it). With a key already present, adds
    /// to the existing one's counter and returns its id.
    pub fn show(&self, notification: Notification) -> NotificationId {
        let id = self.allocate_id();
        self.show_as(id, notification)
    }

    pub(crate) fn show_as(&self, id: NotificationId, notification: Notification) -> NotificationId {
        let (result, outcome) = {
            let mut s = self.lock();
            let mut out = Outcome {
                changed: true,
                ..Outcome::default()
            };
            s.revision += 1;
            let duplicate = notification.key.as_ref().and_then(|key| {
                s.visible
                    .iter()
                    .position(|e| e.notification.key.as_ref() == Some(key))
                    .map(|i| (true, i))
                    .or_else(|| {
                        s.queue
                            .iter()
                            .position(|e| e.notification.key.as_ref() == Some(key))
                            .map(|i| (false, i))
                    })
            });
            let result = match duplicate {
                Some((true, i)) => {
                    let paused = s.paused;
                    let handle = Self::resolve_handle(&s);
                    let now = now_for(handle.as_ref());
                    let weak = Arc::downgrade(&self.inner);
                    let key = s.key;
                    match s.visible.get_mut(i) {
                        Some(e) => {
                            e.count = e.count.saturating_add(1);
                            e.remaining = notification.resolved_duration();
                            e.notification = notification;
                            e.deadline = None;
                            if let Some(t) = e.timer.take() {
                                out.cancelled.push(t);
                            }
                            if !paused {
                                arm(e, handle.as_ref(), now, &weak, key);
                            }
                            e.id
                        }
                        None => id,
                    }
                }
                Some((false, i)) => match s.queue.get_mut(i) {
                    Some(e) => {
                        e.count = e.count.saturating_add(1);
                        e.remaining = notification.resolved_duration();
                        e.notification = notification;
                        e.id
                    }
                    None => id,
                },
                None => {
                    let remaining = notification.resolved_duration();
                    s.queue.push_back(Entry {
                        id,
                        notification,
                        count: 1,
                        remaining,
                        deadline: None,
                        shown_at: Duration::ZERO,
                        epoch: 0,
                        timer: None,
                        polling: false,
                    });
                    self.promote(&mut s, &mut out);
                    id
                }
            };
            (result, out)
        };
        self.emit(outcome);
        result
    }

    /// Closes `id` (visible or queued). `false` if it does not exist.
    pub fn dismiss(&self, id: NotificationId) -> bool {
        self.finish(id, NotificationResult::Dismissed)
    }

    /// Runs the action of `id` and closes it.
    pub fn perform_action(&self, id: NotificationId) -> bool {
        self.finish(id, NotificationResult::ActionPerformed)
    }

    /// Closes everything, visible and queued (result `Cleared`).
    pub fn clear(&self) {
        let outcome = {
            let mut s = self.lock();
            let mut out = Outcome::default();
            let visible = std::mem::take(&mut s.visible);
            let queued: Vec<Entry> = s.queue.drain(..).collect();
            for mut e in visible.into_iter().chain(queued) {
                if let Some(t) = e.timer.take() {
                    out.cancelled.push(t);
                }
                out.finished
                    .push((e.snapshot(), NotificationResult::Cleared));
            }
            if !out.finished.is_empty() {
                out.changed = true;
                s.revision += 1;
            }
            out
        };
        self.emit(outcome);
    }

    /// Visible notifications, from oldest to newest.
    pub fn visible(&self) -> Vec<ActiveNotification> {
        self.lock().visible.iter().map(Entry::snapshot).collect()
    }

    /// Ids in the queue, in arrival order.
    pub fn queued_ids(&self) -> Vec<NotificationId> {
        self.lock().queue.iter().map(|e| e.id).collect()
    }

    /// Number of notifications in the queue.
    pub fn queued(&self) -> usize {
        self.lock().queue.len()
    }

    /// Id of the oldest visible notification.
    pub fn front(&self) -> Option<NotificationId> {
        self.lock().visible.first().map(|e| e.id)
    }

    /// Deduplication counter of `id`.
    pub fn count(&self, id: NotificationId) -> Option<u32> {
        let s = self.lock();
        s.visible
            .iter()
            .chain(s.queue.iter())
            .find(|e| e.id == id)
            .map(|e| e.count)
    }

    /// Changes on every visible change of the state.
    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// Pauses (or resumes) the deadlines of all visible notifications.
    pub fn set_paused(&self, paused: bool) {
        let outcome = {
            let mut s = self.lock();
            if s.paused == paused {
                return;
            }
            s.paused = paused;
            let mut out = Outcome::default();
            let handle = Self::resolve_handle(&s);
            let now = now_for(handle.as_ref());
            let weak = Arc::downgrade(&self.inner);
            let key = s.key;
            for e in &mut s.visible {
                if paused {
                    if let Some(deadline) = e.deadline.take() {
                        e.remaining = Some(deadline.saturating_sub(now));
                    }
                    e.polling = false;
                    if let Some(t) = e.timer.take() {
                        out.cancelled.push(t);
                    }
                } else {
                    arm(e, handle.as_ref(), now, &weak, key);
                }
            }
            out
        };
        self.emit(outcome);
    }

    /// Whether the deadlines are paused.
    pub fn is_paused(&self) -> bool {
        self.lock().paused
    }

    /// Remaining time of the deadline of `id` (`None`: no deadline or nonexistent).
    pub fn remaining(&self, id: NotificationId) -> Option<Duration> {
        let s = self.lock();
        let handle = Self::resolve_handle(&s);
        let now = now_for(handle.as_ref());
        s.visible
            .iter()
            .chain(s.queue.iter())
            .find(|e| e.id == id)
            .and_then(|e| match e.deadline {
                Some(d) => Some(d.saturating_sub(now)),
                None => e.remaining,
            })
    }

    /// Seconds since `id` became visible.
    pub fn elapsed(&self, id: NotificationId) -> Option<f32> {
        let s = self.lock();
        let handle = Self::resolve_handle(&s);
        let now = now_for(handle.as_ref());
        s.visible
            .iter()
            .find(|e| e.id == id)
            .map(|e| now.saturating_sub(e.shown_at).as_secs_f32())
    }

    /// Host notifiers (`Send + Sync`) called on every change.
    pub(crate) fn add_waker(&self, token: u64, waker: Waker) {
        let mut s = self.lock();
        s.wakers.retain(|(t, _)| *t != token);
        s.wakers.push((token, waker));
    }

    pub(crate) fn remove_waker(&self, token: u64) {
        self.lock().wakers.retain(|(t, _)| *t != token);
    }

    pub(crate) fn add_local_listener(&self, listener: LocalListener) -> LocalListenerGuard {
        let key = self.lock().key;
        let token = next_key();
        LOCAL.with(|map| {
            map.borrow_mut()
                .entry(key)
                .or_default()
                .push((token, listener));
        });
        LocalListenerGuard { key, token }
    }

    /// Some visible notification waits for its deadline by polling
    /// (no timer could be armed: no host). Reads only.
    pub(crate) fn is_polling(&self) -> bool {
        self.lock().visible.iter().any(|e| e.polling)
    }

    /// Fallback without a host: ends expired deadlines by checking the clock.
    /// `true` while some visible notification still waits this way.
    pub fn poll_timeouts(&self) -> bool {
        let (due, waiting) = {
            let s = self.lock();
            let polling: Vec<_> = s.visible.iter().filter(|e| e.polling).collect();
            if polling.is_empty() {
                return false;
            }
            let now = now_for(Self::resolve_handle(&s).as_ref());
            let due: Vec<_> = polling
                .iter()
                .filter(|e| e.deadline.is_some_and(|d| d <= now))
                .map(|e| (e.id, e.epoch))
                .collect();
            let waiting = polling.len() > due.len();
            (due, waiting)
        };
        for (id, epoch) in due {
            self.expire(id, epoch);
        }
        waiting
    }

    pub(super) fn expire(&self, id: NotificationId, epoch: u64) {
        let due = {
            let s = self.lock();
            !s.paused
                && s.visible
                    .iter()
                    .any(|e| e.id == id && e.epoch == epoch && e.deadline.is_some())
        };
        if due {
            self.finish(id, NotificationResult::TimedOut);
        }
    }

    pub(super) fn finish(&self, id: NotificationId, result: NotificationResult) -> bool {
        let outcome = {
            let mut s = self.lock();
            let mut out = Outcome::default();
            let entry = if let Some(i) = s.visible.iter().position(|e| e.id == id) {
                Some(s.visible.remove(i))
            } else {
                s.queue
                    .iter()
                    .position(|e| e.id == id)
                    .and_then(|i| s.queue.remove(i))
            };
            let Some(mut entry) = entry else {
                return false;
            };
            if let Some(t) = entry.timer.take() {
                out.cancelled.push(t);
            }
            out.finished.push((entry.snapshot(), result));
            self.promote(&mut s, &mut out);
            out.changed = true;
            s.revision += 1;
            out
        };
        self.emit(outcome);
        true
    }

    /// Promotes from the queue while there is room, arming the deadlines.
    pub(super) fn promote(&self, s: &mut State, _out: &mut Outcome) {
        if s.visible.len() >= s.max_visible || s.queue.is_empty() {
            return;
        }
        let handle = Self::resolve_handle(s);
        let now = now_for(handle.as_ref());
        let weak = Arc::downgrade(&self.inner);
        let key = s.key;
        while s.visible.len() < s.max_visible {
            let Some(mut e) = s.queue.pop_front() else {
                break;
            };
            e.shown_at = now;
            if !s.paused {
                arm(&mut e, handle.as_ref(), now, &weak, key);
            }
            s.visible.push(e);
        }
    }

    /// Callbacks outside the lock: action, `on_result`, local listeners, wakers.
    pub(super) fn emit(&self, outcome: Outcome) {
        drop(outcome.cancelled);
        let (hook, wakers, key) = {
            let s = self.lock();
            (
                s.on_result.clone(),
                if outcome.changed {
                    s.wakers.iter().map(|(_, w)| w.clone()).collect()
                } else {
                    Vec::new()
                },
                s.key,
            )
        };
        let listeners: Vec<LocalListener> = LOCAL
            .try_with(|map| {
                map.try_borrow()
                    .ok()
                    .and_then(|m| {
                        m.get(&key)
                            .map(|l| l.iter().map(|(_, f)| f.clone()).collect())
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        for (active, result) in &outcome.finished {
            if *result == NotificationResult::ActionPerformed {
                if let Some(cb) = active
                    .notification
                    .action
                    .as_ref()
                    .and_then(|a| a.callback.clone())
                {
                    cb();
                }
            }
            if let Some(hook) = &hook {
                hook(active, *result);
            }
            for l in &listeners {
                l(Some((active, *result)));
            }
        }
        if outcome.changed {
            for l in &listeners {
                l(None);
            }
            for w in wakers {
                w();
            }
        }
    }
}
