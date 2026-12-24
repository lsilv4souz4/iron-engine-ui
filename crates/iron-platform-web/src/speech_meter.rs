//! The microphone level of a browser dictation session.
//!
//! `SpeechRecognition` reports no level, so while a session listens this
//! meter opens the microphone itself (`getUserMedia({ audio: true })`, the
//! same permission the recognizer asked for). The session starts it only on
//! the recognition's `audiostart` event, once that permission is granted, so
//! it never causes a second prompt. It feeds the stream to an `AnalyserNode`
//! and reads the waveform once per animation frame. Each reading becomes a
//! `0..1` level ([`iron_platform::speech::level_from_samples`]) and goes to
//! the session's sink as [`SpeechEvent::Level`] when it moved enough
//! ([`LevelThrottle`]).
//!
//! [`WebMeter::stop`] (on the session's `end`, on cancel and on drop) cancels
//! the frame callback, stops the microphone tracks and closes the audio
//! context, so nothing runs at rest. A refused or missing microphone only
//! means no level: the recognizer reports its own error.

use std::cell::RefCell;
use std::rc::Rc;

use iron_platform::speech::{level_from_samples, LevelThrottle};
use iron_platform::{SpeechEvent, SpeechSink};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{AnalyserNode, AudioContext, MediaStream, MediaStreamConstraints, MediaStreamTrack};

/// Samples read per frame (about 21 ms at 48 kHz).
const FFT_SIZE: u32 = 1024;

type FrameCallback = Closure<dyn FnMut(f64)>;

#[derive(Default)]
struct MeterState {
    running: bool,
    stream: Option<MediaStream>,
    context: Option<AudioContext>,
    analyser: Option<AnalyserNode>,
    /// Pending `requestAnimationFrame` handle.
    frame: Option<i32>,
    /// The frame callback; holds the state, so `stop` takes it to break the
    /// cycle.
    tick: Option<FrameCallback>,
    throttle: LevelThrottle,
    samples: Vec<f32>,
}

/// Microphone level of one dictation session.
#[derive(Clone, Default)]
pub(crate) struct WebMeter {
    state: Rc<RefCell<MeterState>>,
}

impl WebMeter {
    /// Asks for the microphone and, once granted, sends levels to `sink`
    /// every animation frame until [`stop`](Self::stop).
    /// Does nothing while already running (a restarted recognition fires
    /// `audiostart` again).
    pub(crate) fn start(&self, sink: SpeechSink) {
        if self.state.borrow().running {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(devices) = window.navigator().media_devices() else {
            return;
        };
        let constraints = MediaStreamConstraints::new();
        constraints.set_audio(&JsValue::TRUE);
        let Ok(promise) = devices.get_user_media_with_constraints(&constraints) else {
            return;
        };
        self.state.borrow_mut().running = true;
        // `once_into_js`: each closure frees itself when the promise settles,
        // so a stop before that leaves nothing dangling.
        let meter = self.clone();
        let granted = Closure::once_into_js(move |stream: JsValue| {
            if let Ok(stream) = stream.dyn_into::<MediaStream>() {
                meter.attach(stream, sink);
            }
        });
        // A refusal leaves no level: the meter is stopped again, so the next
        // `start` asks for the microphone.
        let refused_meter = self.clone();
        let refused = Closure::once_into_js(move |_: JsValue| refused_meter.refused());
        let then = js_sys::Reflect::get(&promise, &JsValue::from_str("then"))
            .ok()
            .and_then(|then| then.dyn_into::<js_sys::Function>().ok());
        if let Some(then) = then {
            let _ = then.call2(&promise, &granted, &refused);
        }
    }

    /// The microphone was refused: nothing runs, and the next `start` asks.
    fn refused(&self) {
        self.state.borrow_mut().running = false;
    }

    /// The microphone arrived: connect the analyser and start the frames.
    fn attach(&self, stream: MediaStream, sink: SpeechSink) {
        if !self.state.borrow().running {
            // Stopped while the permission prompt was open.
            stop_tracks(&stream);
            return;
        }
        let analyser = AudioContext::new().ok().and_then(|context| {
            let source = context.create_media_stream_source(&stream).ok()?;
            let analyser = context.create_analyser().ok()?;
            analyser.set_fft_size(FFT_SIZE);
            source.connect_with_audio_node(&analyser).ok()?;
            Some((context, analyser))
        });
        let Some((context, analyser)) = analyser else {
            stop_tracks(&stream);
            return;
        };
        let state = self.state.clone();
        let tick: FrameCallback = Closure::new(move |_: f64| on_frame(&state, &sink));
        let mut s = self.state.borrow_mut();
        s.frame = request_frame(tick.as_ref().unchecked_ref());
        s.tick = Some(tick);
        s.stream = Some(stream);
        s.context = Some(context);
        s.analyser = Some(analyser);
        s.throttle.reset();
    }

    /// Stops reading: no more frames, the microphone tracks stop and the
    /// audio context closes. Safe to call more than once.
    pub(crate) fn stop(&self) {
        let (frame, tick, stream, context) = {
            let mut s = self.state.borrow_mut();
            s.running = false;
            s.analyser = None;
            (
                s.frame.take(),
                s.tick.take(),
                s.stream.take(),
                s.context.take(),
            )
        };
        if let (Some(frame), Some(window)) = (frame, web_sys::window()) {
            let _ = window.cancel_animation_frame(frame);
        }
        // The frame was cancelled, so the browser never calls it again.
        drop(tick);
        if let Some(stream) = stream {
            stop_tracks(&stream);
        }
        if let Some(context) = context {
            let _ = context.close();
        }
    }
}

/// One animation frame: reads the level, sends it to the sink and asks for
/// the next frame. The sink runs with no borrow held, so it may call `stop`
/// (a stop there leaves no next frame).
fn on_frame(state: &RefCell<MeterState>, sink: &SpeechSink) {
    let level = {
        let mut guard = state.borrow_mut();
        let s = &mut *guard;
        s.frame = None;
        if !s.running {
            return;
        }
        match &s.analyser {
            Some(analyser) => {
                s.samples.resize(FFT_SIZE as usize, 0.0);
                analyser.get_float_time_domain_data(&mut s.samples);
                s.throttle.next(level_from_samples(&s.samples))
            }
            None => None,
        }
    };
    if let Some(level) = level {
        sink(SpeechEvent::Level(level));
    }
    let mut s = state.borrow_mut();
    if !s.running {
        return;
    }
    s.frame = s
        .tick
        .as_ref()
        .and_then(|tick| request_frame(tick.as_ref().unchecked_ref()));
}

fn request_frame(callback: &js_sys::Function) -> Option<i32> {
    web_sys::window()?.request_animation_frame(callback).ok()
}

fn stop_tracks(stream: &MediaStream) {
    for track in stream.get_tracks().iter() {
        if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
            track.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait::until;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    // The sink is `Send + Sync`, so the meter it stops is reached through the
    // thread (wasm32 has one thread).
    iron_thread_store::thread_store! {
        static METER: RefCell<Option<WebMeter>> = const { RefCell::new(None) };
    }

    /// `false` on Node, which has no audio, media or DOM: the test needs the
    /// browser (`WASM_BINDGEN_USE_BROWSER=1`) and is skipped elsewhere.
    fn browser() -> bool {
        web_sys::window().is_some()
    }

    /// A sink that calls `stop` on the first level must not panic, and the
    /// stop must take effect.
    #[test]
    async fn a_sink_that_stops_on_the_first_level_stops_without_a_panic() {
        if !browser() {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        }
        let meter = WebMeter::default();
        METER.with(|slot| *slot.borrow_mut() = Some(meter.clone()));
        let levels = Arc::new(AtomicU32::new(0));
        let counted = levels.clone();
        let sink: SpeechSink = Arc::new(move |event| {
            if let SpeechEvent::Level(_) = event {
                counted.fetch_add(1, Ordering::SeqCst);
                METER.with(|slot| {
                    if let Some(meter) = slot.borrow().as_ref() {
                        meter.stop();
                    }
                });
            }
        });
        // A stream with an audio track, from an audio context's destination:
        // no microphone, no permission prompt.
        let stream = AudioContext::new()
            .ok()
            .and_then(|context| context.create_media_stream_destination().ok())
            .map(|destination| destination.stream());
        assert!(stream.is_some(), "the browser makes a stream with a track");
        if let Some(stream) = stream {
            meter.state.borrow_mut().running = true;
            meter.attach(stream, sink);
        }
        let seen = until(|| levels.load(Ordering::SeqCst) >= 1).await;
        assert!(seen, "the first level reached the sink");
        assert!(
            !meter.state.borrow().running,
            "stop called from the sink took effect"
        );
        METER.with(|slot| slot.borrow_mut().take());
    }

    /// A refused microphone must not leave the meter running, so the next
    /// start asks again.
    #[test]
    async fn a_refused_microphone_lets_the_next_start_ask_again() {
        if !browser() {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let devices = window.navigator().media_devices();
        assert!(devices.is_ok(), "the browser has media devices");
        let Ok(devices) = devices else {
            return;
        };
        let calls = Rc::new(Cell::new(0_u32));
        let counted = calls.clone();
        let refuse = Closure::<dyn FnMut() -> JsValue>::new(move || {
            counted.set(counted.get() + 1);
            js_sys::Promise::reject(&JsValue::from_str("NotAllowedError")).into()
        });
        let name = JsValue::from_str("getUserMedia");
        let replaced = js_sys::Reflect::set(devices.as_ref(), &name, refuse.as_ref());
        assert!(replaced.is_ok(), "the test replaces getUserMedia");

        let meter = WebMeter::default();
        let sink: SpeechSink = Arc::new(|_| {});
        meter.start(sink.clone());
        let stopped = until(|| !meter.state.borrow().running).await;
        assert!(stopped, "a refused microphone leaves the meter stopped");

        meter.start(sink);
        let asked_again = until(|| calls.get() == 2).await;
        assert!(asked_again, "the next start asks for the microphone again");

        meter.stop();
        let _ = js_sys::Reflect::delete_property(devices.as_ref(), &name);
        drop(refuse);
    }
}
