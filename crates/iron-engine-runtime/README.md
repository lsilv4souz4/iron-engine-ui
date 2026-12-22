# iron-engine-runtime

**Depends on:** `iron-thread-store` (per-thread values).

Everything an Iron Engine UI program needs before (or without) a window, in one crate: orchestrated concurrency (`conductor`), debug observer and telemetry (`observe`), cleanup guardian (`guardian`) and small helpers (`common`). No third-party dependencies; it compiles for `wasm32-unknown-unknown`. These were previously the crates `iron-conductor`, `iron-observe`, `iron-guardian` and `iron-common`.

## `conductor` (formerly `iron-conductor`)

Orchestrated concurrency for Iron Engine UI, modeled on Swift actors. No third-party dependencies.

| Swift | Iron | What it is for |
|---|---|---|
| `@MainActor` | `MainConductor` + `MainHandle` | Only the UI thread touches widgets. Any thread asks it, through the `MainHandle`, to do something. |
| `actor` | `Conductor<S>` + `ConductorHandle<S>` | A "worker" with an inbox: it keeps a state of its own and processes one message at a time, with no `Mutex` in user code. |
| `distributed actor` | `distributed` module (feature `distributed`; in-memory MVP) | The same handle across processes; today only the in-memory MVP, with no network. It was previously the crate `iron-conductor-distributed`. |

### Parts

`ConductorHandle::tell`, `MainHandle::post` and `Mailbox::send` never wait, whatever the policy. The `Overflow::Wait` policy only changes `Mailbox::send_timeout`, the only call in the crate that waits for space; `send`/`tell` refuse with `MailboxError::Full` as in `Fail`.

- `Mailbox<M>`: bounded queue with an explicit full-queue policy (`Overflow::Fail`, `Wait`, `DropOldest`, `DropNewest`). `send_timeout` and `recv_timeout` wait with a deadline.
- `Reply<T>`: single answer, blocking (`recv_timeout`) or asynchronous (`Future`).
- `CancellationToken`: cooperative cancellation with children; `MainHandle::post_scoped` discards the job if the token is cancelled before it runs. `token.cancelled()` is a future that finishes on cancellation.
- `TaskScope`: owner of the work started by something with a lifetime (a widget). `scope.token()` gives a child token per task; dropping the scope cancels all of them.
- `TaskHandle`: handle of a timer or a listener. Dropping the handle cancels and removes it from the queue at once; `detach()` lets it run with no owner.
- `block_on`: minimal executor that sleeps between wake-ups instead of spinning in a loop. It is also the "clock" of the `sleep`s made inside it. If a future forgets to wake the thread, it is polled again every 10 ms, without hanging.
- `spawn_with(traits, job, then)`: runs background work on the executor chosen by the nature of the task (`Traits::io()` for what may block, `Traits::compute()` for computation) and answers through a `Reply`; `then` runs afterwards (also if `job` panics), for example `MainHandle::wake`. `spawn_blocking(name, job, then)` is the shortcut for `Traits::io().serial(name)`. See [Executors by task nature](#executors-by-task-nature).
- `spawn_blocking_thread(name, job, then)`: the same contract on a thread of its own called `name`, for rare work that cannot wait in any queue (GPU initialization).
- `DrainBudget`: the UI drains at most 64 jobs or 2 ms at a time. Expired timers and woken listeners count as jobs. The clock is read after the first job and then every `CLOCK_CHECK_INTERVAL` (8) jobs, not every job: the 2 ms limit may be exceeded by at most the cost of 7 jobs, and at least one job always runs.
- `Priority`: two queues in the `MainConductor`, `Urgent` and `Normal`. `post`, `post_scoped` and `ask` use the normal one; `post_with`, `post_scoped_with` and `ask_with` take the queue. See [Priority queues](#priority-queues).
- `MainConductor::drain` runs, in this order, the urgent jobs, the expired timers, the woken listeners and the normal jobs that were in the queue; jobs posted during the drain wait for the next one. `drain_until_idle` also runs those jobs, in new rounds of the same call, while the budget lasts: a "job that posts a job" costs one wake-up and one redraw. A drain called from inside another does nothing (`DrainReport::nested`).
- The context `C` of `MainConductor<C>` can be a trait (`MainConductor<dyn MyContext>`): jobs see only what the trait exposes.
- `ConductorGuard::detach`: stops the conductor without waiting for the thread (for use on the UI thread when the worker may be in a slow call).
- `ConductorGuard::stop_now` / `detach_now`: the same two stops, but the queued messages and the timers are dropped after the message in course (`stop` and `detach` run the queue first). For work whose result nobody wants any more; never for a save.
- `ConductorHandle::on_end`: called once when the conductor ends, with the reason (`EndReason::Stopped` or `Panicked`) and how many messages never ran. A message that panics ends its conductor; this is where the owner learns it. `ended_conductors()` keeps the last 32 ends.
- `ConductorInfo::busy_for` (from `conductors()`): how long the current message has run. It keeps growing when a message does not return. An inline conductor reads the clock once every 32 messages, so its value may include up to 31 before.
- `timer` modules (timers, deadlines, retry) and `sync` (channels), described below.

### Rules

- All outside work is born with a scope: keep a `TaskScope` in the owner and pass `scope.token()` to the worker and to `post_scoped`.
- Workers check `token.is_cancelled()` between steps. A blocking call already in progress is not interrupted; the result is discarded.
- Never call `Reply::recv_timeout` on the UI thread waiting for a job that this same thread needs to run.
- Choose the full-queue policy by message type: user commands with `Fail` (they never vanish silently), progress and telemetry with `DropOldest`/`DropNewest`.
- Keep the handle (`TaskHandle`) of each timer and listener in the owner. Dropping the handle is the way to stop.

### Example

```rust
use iron_engine_runtime::conductor::{Conductor, DrainBudget, MainConductor, Overflow};

struct Ui { status: String }

let main = MainConductor::<Ui>::new(64);
let ui_handle = main.handle();

// A "worker" that keeps a counter and answers the UI.
let (counter, _guard) = Conductor::spawn("counter", 0u32, 32, Overflow::Fail)?;
counter.tell(move |n| {
    *n += 1;
    let total = *n;
    let _ = ui_handle.post(move |ui: &mut Ui| ui.status = format!("total {total}"));
})?;

// On the host, on each event loop wake-up:
let mut ui = Ui { status: String::new() };
# std::thread::sleep(std::time::Duration::from_millis(50));
main.drain(&mut ui, DrainBudget::default());
# assert_eq!(ui.status, "total 1");
# Ok::<(), Box<dyn std::error::Error>>(())
```

### Priority queues

The `MainConductor` has two queues ("two queues, urgent and normal; budget per frame of 64 tasks or 2 ms"):

| Queue | Who posts | Examples |
|---|---|---|
| `Priority::Urgent` | work that originates from the user and arrives on another thread | accessibility actions (AccessKit, DOM mirror), IME text and paste on the web, pointer moves posted by the probe |
| `Priority::Normal` (default) | everything else | worker and `RemoteSignal` progress, telemetry, persistence replies, widget wake-ups |

Rules:

- Each drain round runs **all** the urgent jobs that were in the queue, then the expired timers, the woken listeners and finally the normal jobs, always within the same `DrainBudget`. An urgent job never waits behind a flood of normal jobs; with a budget of 4 jobs and 500 normal ones in the queue, the 3 urgent ones run first.
- Within a queue the order is FIFO. A normal job posted during the round does not jump ahead of urgent ones already in the queue; an urgent one posted during the round runs at the start of the next round (`drain_until_idle`) or of the next drain.
- **Capacity per queue.** `MainConductor::new(n)` gives `n` slots to each queue (and `n` to the timer queue). The choice is deliberate: with shared capacity, 4096 progress jobs would make `post_with(Urgent, …)` return `Full` and user input would be refused because of telemetry. When full, each queue refuses explicitly with `MailboxError::Full` on its own queue; nothing vanishes silently. `pending()` adds the two; `pending_with(queue)` counts one.
- Timers have no queue: they keep running between the urgent and the normal ones, in expiry order.

```rust
use iron_engine_runtime::conductor::{DrainBudget, MainConductor, Priority};

let main = MainConductor::<Vec<&str>>::new(64);
let handle = main.handle();
handle.post(|log| log.push("progress"))?;
handle.post_with(Priority::Urgent, |log| log.push("click"))?;
let mut log = Vec::new();
main.drain(&mut log, DrainBudget::default());
assert_eq!(log, ["click", "progress"]);
# Ok::<(), iron_engine_runtime::conductor::MailboxError>(())
```

### Drain contract

The host that drains commits to **recompute the deadline of the next timer after each drain**. In return, a timer scheduled by a job during the drain does not wake the host (that would cost an extra loop turn per timer).

- `DrainReport::next_deadline` carries that deadline (a reading of the conductor clock, cancelled timers already discarded; `None` with no timer). The host sleeps until it without locking the queue again.
- A timer scheduled **outside** the drain, which becomes the earliest, wakes the host as before. `MainConductor::timers_changed_since_drain()` (an atomic read) says whether something changed in the queue after the last drain; only then does the host ask `next_deadline()` again.
- `WinitApp` follows the contract: it keeps the report's `next_deadline` on each drain and uses it in `ControlFlow::WaitUntil` (native) and in the single `setTimeout` (web, through the `TimerArm`).

### Executors by task nature

Work outside the UI is routed by the **nature** of the task, through a single door: `spawn_with(traits, job, then)`. The idea is that of the `TaskTraits` of Chrome's `base::ThreadPool`, Kotlin's `Dispatchers` and Swift's QoS: the caller says *what* the task is, not *which thread* it runs on.

| Executor | Threads | Use for | Never use for |
|---|---|---|---|
| **Main** (`MainConductor`, `Urgent`/`Normal` queues) | the UI one | widgets, signals, everything that touches the UI | long computation, disk |
| **Io** (`Traits::io()`) | up to `IO_THREADS` (4), called `iron-io` | work that may block: disk, persistence, telemetry upload | heavy computation (it takes an I/O slot) |
| **Compute** (`Traits::compute()`) | `compute_threads()` = max(1, cores − 1), called `iron-compute` | pure computation that never blocks: spring curves, image kernels, layout of a large document | disk, network, channel `recv`, contended lock |

```rust
use iron_engine_runtime::conductor::{spawn_with, spawn_with_main, DrainBudget, MainConductor, Traits};
use std::time::Duration;

struct Ui { curve: Vec<f32> }
let main = MainConductor::<Ui>::new(64);

// Computation: result delivered on the UI's normal queue.
let posted = spawn_with_main(
    Traits::compute(),
    &main.handle(),
    || (0..60).map(|i| (i as f32 / 60.0).powi(2)).collect::<Vec<_>>(),
    |ui: &mut Ui, curve| ui.curve = curve,
)?;

// I/O in order per resource: two writes of the same layout never cross.
let wake = main.handle();
let written = spawn_with(
    Traits::io().serial("docking-layout"),
    || true, // std::fs::write(...)
    move || wake.wake(),
)?;
assert_eq!(written.recv_timeout(Duration::from_secs(5)), Ok(true));

assert_eq!(posted.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
let mut ui = Ui { curve: Vec::new() };
main.drain(&mut ui, DrainBudget::default());
assert_eq!(ui.curve.len(), 60);
# Ok::<(), iron_engine_runtime::conductor::SpawnError>(())
```

**Traits.** `Traits::compute()` or `Traits::io()`, plus the builders:

- `.background()`: priority `TaskPriority::Background` (prefetch, indexing, cache warm-up). The default is `UserVisible` (someone is waiting for the result). Within each executor, `UserVisible` goes first; a waiting `Background` job runs after at most `BACKGROUND_EVERY` (16) `UserVisible` jobs, so it never starves. The rule is by count, not by age: it is deterministic and testable without a clock.
- `.serial(key)`: jobs with the same `SequenceKey` run one at a time, in submission order, on any worker of the executor (the idea of Chrome's `SequencedTaskRunner`). Different keys run in parallel; jobs without a key may run in any order.

**Functions.**

- `spawn_with(traits, job, then) -> Result<Reply<R>, SpawnError>`: `then` runs on the worker right after the reply, also if `job` panics (the reply resolves `ReplyError::Dropped`).
- `spawn_with_token(traits, token, job, then)`: if the token is cancelled before the job starts, the job does not run, the reply resolves `Dropped` and `then` runs. A job in progress is not interrupted (check the token between steps).
- `spawn_with_main(traits, &main_handle, job, on_arrival)`: runs the job and posts `on_arrival(ctx, result)` to the UI's **normal** queue. It returns `Reply<Result<(), MailboxError>>`, which says whether the post got in (most callers ignore it).
- `spawn_blocking(name, job, then)` keeps the same signature: it is the shortcut for `spawn_with(Traits::io().serial(name), …)`. Jobs with the same name keep one-at-a-time FIFO order; different names run in parallel. Errors remain `io::Error` (`WouldBlock` with a full queue).
- `spawn_blocking_thread` stays the same: a thread of its own for GPU initialization, which cannot wait in any queue.

**`SpawnError` instead of `io::Error`.** A full queue is backpressure that the caller handles (dropping a progress update, trying later), not a system error: `SpawnError::Full(kind)` and `SpawnError::NoThread(kind)` are `Copy` and comparable. `From<SpawnError> for io::Error` keeps `?` working in I/O code (`Full` becomes `WouldBlock`). A refused task does not run; its `then` runs on the calling thread, before the call returns.

**Rules.**

- **Never block on Compute.** The pool has few threads (one fewer than the cores); a computation job waiting for disk, a lock or a channel holds one of them and delays everything else. Nothing detects this: send whatever may block to `Traits::io()`.
- **Results come back through the UI.** A worker never touches a widget or signal: use `spawn_with_main`, `MainHandle::post`, a `RemoteSignal` or `then = || handle.wake()` with the `Reply` read during the drain.
- **Choose the priority by the user**, not by the urgency of the code: `Background` only for what nobody is waiting to see.

**Pool behavior.**

- **Lazy.** No thread before the first job (`executor_stats()` shows `threads: 0`). A new worker is only born when there is a ready job and no idle worker, up to the executor's limit.
- **Zero idle work.** A worker with no job sleeps on a `Condvar` with no deadline: nothing spins, nothing wakes periodically. They are never waited for on exit (the process exits even with a write in progress).
- **Bounded.** `IO_QUEUE_CAPACITY` (1024) and `COMPUTE_QUEUE_CAPACITY` (4096) jobs not yet started (including those waiting their turn in the sequence); when full, `SpawnError::Full`.
- **Supervised.** A panic in the job (or in `then`) is contained with `catch_unwind`: it counts in `panicked`, the reply resolves `Dropped`, `then` runs and the worker goes on. A worker that dies anyway is replaced at once, and the jobs in the queue are not lost (the queue belongs to the pool, not to the worker).
- **No work stealing.** One queue per executor, protected by a `Mutex`. Per-worker queues with stealing (as in rayon) are left for when a measurement shows contention on that lock: with 3.5 ms jobs, the load probe reaches about 87 % of the theoretical throughput (19 threads) and no contention measurement justifies the complexity. Very short jobs (microseconds) pay the lock per job; group them in batches.
- **GPU outside the pools.** GPU initialization uses `spawn_blocking_thread` (own thread `iron-gpu-initialization`): it is rare, decides when the first frame appears and cannot wait behind any queue.
- **On the web** (`wasm32`) there are no threads: `Compute` and `Io` run the job immediately, on the calling thread, and the reply is already resolved when the call returns. Use only for short work; asynchronous work goes in `spawn_local`.

**Telemetry.** `executor_stats()` returns, per executor, `threads`, `queued`, `running`, `submitted`, `completed`, `panicked`, `cancelled`, `rejected`, `max_queue_depth` and the fixed queue-wait histogram (`queue_wait`, with `queue_wait_p50()`/`queue_wait_p95()`). Reading does not create a thread. The per-run telemetry (`iron-telemetry/1`) records this snapshot in the `executors` section.

### Parallelism

CPU work over borrowed data (fork-join, in the style of rayon) lives in `iron_engine_runtime::conductor::compute`; independent background work lives in the executors and the task groups.

- `compute::join(a, b)`, `compute::scope(|s| …)`: tasks that borrow the caller's data; all of them finish before the call returns.
- `compute::par_chunks`, `par_chunks_mut`, `par_map`, `par_for_each`, `par_sort_by`: helpers over slices. `par_sort_by` is stable and requires `T: Clone`.
- `TaskGroup`: N jobs on the executors, with the result through `join_next`, `join_all`, `join_all_on_main` or `first_ok`, and a cancellation token.
- Work stealing: each worker of the compute executor has a queue of its own; `pool::work_stealing_stats()` shows the steals.

Panics are not re-thrown: `compute` returns `TaskPanicked`, and `TaskGroup` answers `GroupError::Panicked`.

`compute::join` with borrowed data:

```rust
use iron_engine_runtime::conductor::compute;

let data: Vec<u64> = (1..=1_000).collect();
let (left, right) = data.split_at(500);
let (a, b) = compute::join(|| left.iter().sum::<u64>(), || right.iter().sum::<u64>())?;
assert_eq!(a + b, 500_500);
# Ok::<(), compute::TaskPanicked>(())
```

`compute::par_sort_by`, stable and equal to the sequential `sort_by`:

```rust
use iron_engine_runtime::conductor::compute;

let mut words = vec!["pear", "fig", "apple", "kiwi"];
compute::par_sort_by(&mut words, 1, |a, b| a.len().cmp(&b.len()))?;
assert_eq!(words, ["fig", "pear", "kiwi", "apple"]);
# Ok::<(), compute::TaskPanicked>(())
```

`TaskGroup` with results in submission order:

```rust
use iron_engine_runtime::conductor::{block_on, TaskGroup, Traits};

let mut group = TaskGroup::new(Traits::compute());
for n in 1..=4u64 {
    group.spawn(move |_token| n * n)?;
}
let squares = block_on(group.join_all());
assert_eq!(squares, Ok(vec![Ok(1), Ok(4), Ok(9), Ok(16)]));
# Ok::<(), iron_engine_runtime::conductor::SpawnError>(())
```

Do not call `compute` on the UI thread: the call blocks until the end, and the `MainConductor` drain stands still. Inside a `Traits::compute()` job this is the right use. Elsewhere, `compute::stats().main_thread_calls` counts the calls, and debug builds print a warning.

### Timers

There is no timer thread and nothing keeps polling the clock. Who waits depends on where the work lives:

- **On the UI.** `MainHandle::run_after(delay, job)` and `MainHandle::interval(period, job)` keep the job in the `MainConductor`'s deadline queue. Before sleeping, the host asks `MainConductor::time_until_next_timer()`: natively it becomes `ControlFlow::WaitUntil(now + delay)`; on the web, a single `setTimeout` (a JS closure created once). With no timer, the host stays in `ControlFlow::Wait`, exactly as before: zero idle work. The expired timer runs as a job of the normal drain, within the `DrainBudget`.
- **On the actor.** `ConductorHandle::run_after` and `ConductorHandle::interval` stay in the conductor's own queue. The worker waits for "next message or next deadline" in a single `recv` with an inbox deadline. No extra thread per timer.
- **In futures.** `timer::sleep(d)` finishes after `d`. What wakes it is the virtual clock (in tests), `block_on` (on a worker thread) or the `MainConductor` created on the same thread (on the UI, also in the web's `spawn_local`). With none of these, it finishes at once instead of hanging.

Details:

- The handle (`TaskHandle`) cancels when dropped; with `run_after_scoped`/`interval_scoped` the timer also falls together with a `CancellationToken` (for example, that of a widget's `TaskScope`). A cancelled timer leaves the queue and never wakes the host.
- **Missed ticks are grouped, with no burst.** If the host was busy for three periods, the `interval` runs once and the next tick stays in the original phase (`start + k × period`, the first after now). Minimum period: `timer::MIN_PERIOD` (1 ms).
- A timer may schedule another. With zero delay it runs in the next round, like a "job that posts a job".
- `Deadline::after(d)` marks a deadline; `MainHandle::post_before` and `ConductorHandle::tell_before` discard work that would start late. `timer::timeout(d, future)` returns `Err(Elapsed)` if `d` passes first.
- The timer queue has the same capacity as the inbox; when full, `run_after` returns `MailboxError::Full`.

```rust,no_run
use iron_engine_runtime::conductor::{DrainBudget, MainConductor};
use std::time::Duration;

struct Ui { blinking: bool, notices: Vec<&'static str> }

let main = MainConductor::<Ui>::new(64);
let handle = main.handle();

// Once, 2 s from now; dropping `notice` before that cancels it.
let notice = handle.run_after(Duration::from_secs(2), |ui: &mut Ui| ui.notices.push("saved"))?;
// Every 500 ms until `cursor` is dropped.
let cursor = handle.interval(Duration::from_millis(500), |ui: &mut Ui| ui.blinking = !ui.blinking)?;

// The host loop:
let mut ui = Ui { blinking: false, notices: Vec::new() };
main.drain(&mut ui, DrainBudget::default());
match main.time_until_next_timer() {
    Some(wait) => { /* ControlFlow::WaitUntil(now + wait) */ let _ = wait; }
    None => { /* ControlFlow::Wait */ }
}
drop((notice, cursor));
# Ok::<(), iron_engine_runtime::conductor::MailboxError>(())
```

```rust,no_run
use iron_engine_runtime::conductor::{Conductor, Overflow};
use std::time::Duration;

// Actor with a periodic task: the worker sleeps until the next deadline.
let (sync, _guard) = Conductor::spawn("sync", Vec::<u32>::new(), 32, Overflow::Fail)?;
let _beat = sync.interval(Duration::from_secs(30), |pending| pending.clear())?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

#### Firing accuracy

Each firing is measured on the conductor clock: `TimerFire { kind, period, scheduled, fired, coalesced }`, with `lateness() = fired − scheduled` (the instant the job starts minus the deadline) and `is_early()`, which can never be true because the queue only takes out expired timers. `kind` is `Once` (`run_after`), `Interval` or `Sleep` (a `timer::sleep` woken by the UI queue, like the waits of `retry_with_backoff`). `coalesced` counts the ticks of an `interval` that this firing replaces.

- `timer::current_fire()`, called from inside a timer job, returns the firing in progress (one thread-local write per firing, no allocation).
- `MainConductor::set_timer_observer(Some(observer))` and `ConductorHandle::set_timer_observer` call the observer once per firing, after the job. Without an observer the cost is an `Option` test; when idle, nothing runs.
- `timer::TimerStats` groups firings by (kind, requested period rounded to the ms) in 24 fixed slots plus one overflow slot, each with a count, grouped ticks, early firings and a fixed lateness histogram (`LATENESS_BUCKETS_US`, from 50 µs to 1 s). `LatenessHistogram::percentile` interpolates inside the bucket (maximum error: the bucket width) and respects the exact minimum and maximum. Recording does not allocate.

```rust
use iron_engine_runtime::conductor::timer::{current_fire, TimerFire, TimerStats};
use iron_engine_runtime::conductor::MainConductor;
use std::sync::{Arc, Mutex};
use std::time::Duration;

let main = MainConductor::<u32>::new(16);
let stats = Arc::new(Mutex::new(TimerStats::new()));
let sink = stats.clone();
main.set_timer_observer(Some(Arc::new(move |fire: &TimerFire| {
    if let Ok(mut stats) = sink.lock() {
        stats.record(fire);
    }
})));
let _tick = main.handle().interval(Duration::from_millis(16), |_: &mut u32| {
    let lateness = current_fire().map(|f| f.lateness());
    let _ = lateness;
})?;
# Ok::<(), iron_engine_runtime::conductor::MailboxError>(())
```

#### Retry with growing delay

`timer::retry_with_backoff(policy, token, operation)` calls `operation(attempt)` until it succeeds, the attempts run out or the token is cancelled. Between failures it waits `policy.delay_after(n) = min(max_delay, initial_delay × factor^(n-1))`. The jitter is deterministic (`Jitter { seed, ratio }`, SplitMix64, no random-number crate): the same seed always gives the same waits, and different seeds spread clients apart. Cancellation interrupts the attempt or the wait at once. `timer::retry_blocking` is the blocking form for a worker thread.

```rust,no_run
use iron_engine_runtime::conductor::timer::{retry_blocking, BackoffPolicy, Jitter, RetryError};
use iron_engine_runtime::conductor::CancellationToken;
use std::time::Duration;

fn download(_attempt: u32) -> Result<Vec<u8>, String> { Err("network down".into()) }

let policy = BackoffPolicy {
    initial_delay: Duration::from_millis(200),
    factor: 2.0,
    max_delay: Duration::from_secs(5),
    max_attempts: 5,
    jitter: Some(Jitter { seed: 42, ratio: 0.3 }),
};
let token = CancellationToken::new(); // cancel to give up in the middle of the wait
match retry_blocking(policy, token, download) {
    Ok(bytes) => println!("{} bytes", bytes.len()),
    Err(RetryError::Exhausted { attempts, last }) => println!("{attempts} attempts: {last}"),
    Err(RetryError::Cancelled { .. }) => println!("cancelled"),
    Err(other) => println!("{other}"),
}
```

### Channels

In `iron_engine_runtime::conductor::sync`, inspired by Embassy. They work between threads (`Send + Sync` when `T: Send`) and have bounded memory: one value (or `capacity` messages) plus one waker slot per live receiver.

| Type | Keeps | Who reads | Slow reader |
|---|---|---|---|
| `SignalCell<T>` | the most recent value; whoever reads, takes it | one | the old value is overwritten |
| `Watch<T>` | the most recent value; everyone reads | several; each sees every change it has not yet seen | jumps straight to the most recent |
| `PubSub<T>` | the last `capacity` messages | several; each sees all of them | receives `Lagged(n)` ("behind by n") and continues from the oldest kept; the publisher never blocks |

All have non-waiting methods (`try_take`, `try_changed`, `try_recv`) and asynchronous waits (`wait`, `changed`, `recv`) that work with `block_on`, `spawn_local` and the UI drain. The wait uses wakers registered under the same lock as the publisher: no wake-up is lost and nothing spins in a loop.

**Do not confuse with the UI's `Signal<T>`.** The reactive/graph `Signal<T>` of `iron-engine-core` is a UI-thread cell that redraws the widgets that read it. These channels carry values *between threads and tasks*; nothing redraws by itself. On the UI, hand the receiver to `MainHandle::listen(source, on_arrival)`: `on_arrival(ctx, value)` runs in the drain whenever something new arrives, from any thread, and may write a UI signal (a `graph::Signal`, which is `Send`, or a `RemoteSignal`). A burst of sends costs one host wake-up.

```rust,no_run
use iron_engine_runtime::conductor::sync::{PubSub, SignalCell, Watch};
use iron_engine_runtime::conductor::{DrainBudget, MainConductor};

struct Ui { progress: u32, log: Vec<String> }
let main = MainConductor::<Ui>::new(64);

// A worker publishes progress; the UI reads only the most recent, in the drain.
let progress = Watch::new();
let _listener = main.handle().listen(progress.subscribe(), |ui: &mut Ui, p| ui.progress = p);
let worker = progress.clone();
std::thread::spawn(move || for p in 0..=100 { worker.send(p) });

// Several listeners of the same event; the slow one is told how much it missed.
let events = PubSub::<String>::new(16);
let _log = main.handle().listen(events.subscribe(), |ui: &mut Ui, msg| match msg {
    Ok(text) => ui.log.push(text),
    Err(lag) => ui.log.push(format!("missed {} events", lag.0)),
});
events.publish("opened".to_owned());

// Only the newest command matters; an asynchronous task waits for it.
let command = SignalCell::new();
command.signal("stop");
let received = iron_engine_runtime::conductor::block_on(command.wait());

let mut ui = Ui { progress: 0, log: Vec::new() };
main.drain_until_idle(&mut ui, DrainBudget::default());
# let _ = received;
```

### Virtual clock

`TestRuntime::new()` enters a `VirtualClock` on the current thread while it lives: the clock starts at zero and only moves when the test calls `advance`. Everything created on that thread afterwards (the `MainConductor`, a `Conductor`, a `Deadline`, a `sleep`, a `recv_timeout`) relies on it. Other threads join the same clock with `rt.clock().enter()`. Dropping the runtime restores the thread's clock: a test never sees another test's time, and there is no mutable global state.

- `advance(d)` wakes exactly whoever was waiting for a deadline that was reached. No test really sleeps.
- `advance_and_drain(&main, &mut ctx, d)` advances and drains as the host would.
- `rt.block_on(future)`: when the future is pending and nobody woke it, time jumps to the nearest registered deadline. A "retry in 30 s" test finishes at once.
- `clock.wait_for_sleepers(n, real_limit)` and `clock.wait_for_deadline(t, real_limit)` wait, without polling in a loop, until a worker thread is really waiting, so time advances only afterwards.

```rust,no_run
use iron_engine_runtime::conductor::{MainConductor, TestRuntime};
use std::time::Duration;

let rt = TestRuntime::new();
let main = MainConductor::<Vec<u32>>::new(16);
let _t = main.handle().interval(Duration::from_millis(100), |v| v.push(1))?;
let mut v = Vec::new();
rt.advance_and_drain(&main, &mut v, Duration::from_millis(350)); // missed ticks: runs once
assert_eq!(v, [1]);
assert_eq!(main.next_deadline(), Some(Duration::from_millis(400))); // phase kept
# Ok::<(), iron_engine_runtime::conductor::MailboxError>(())
```

### Comparison with Embassy

Embassy is an asynchronous runtime for microcontrollers. This crate copies the ideas that suit a UI, without depending on it.

| Embassy | Here | Difference |
|---|---|---|
| `Timer::after`, `Timer::at` | `timer::sleep`, `Deadline::sleep` | There the driver is the hardware timer; here it is the virtual clock, `block_on` or the `MainConductor` queue. |
| `Ticker::every` | `MainHandle::interval`, `ConductorHandle::interval` | It is a callback in the queue, not a future. Missed ticks are grouped, keeping the phase; Embassy's `Ticker` tries to catch up, firing the missed ticks afterwards (until a `reset`). |
| `with_timeout` | `timer::timeout` | Same idea: `Err(Elapsed)` when the deadline expires first. |
| Executor that sleeps (WFE/WFI) | Host in `ControlFlow::Wait`/`WaitUntil`; a `setTimeout` on the web | Same rule: with no work, nothing runs. |
| `Signal` | `sync::SignalCell` | Same behavior; the name avoids confusion with the UI's `Signal<T>`. Clone instead of `static`. |
| `Watch` | `sync::Watch` | Number of receivers with no compile-time limit; each receiver takes a waker slot while it lives. When all senders are gone, receivers see `Closed`. |
| `PubSubChannel` | `sync::PubSub` | Capacity at run time. Only the never-blocking publish exists (the `publish_immediate` there); the slow subscriber receives `Lagged(n)`. With no subscribers, the message is discarded. |
| Simulated time (`mock-driver`) | `TestRuntime`, `VirtualClock` | Per thread and restored at the end, with no global driver. |
| n/a | `retry_with_backoff`, `MainHandle::listen`, `post_before`/`tell_before` | They do not exist in Embassy; they come from UI needs. |

What is left out: an executor with `'static` tasks in static memory, interrupt priorities and `no_std`. This crate uses `std` (threads, `Mutex`, `Condvar`).

### Why we do not use tokio/rayon

The crate brings no asynchronous runtime or parallelism library. The background executor, the timers and the channels are written here, on top of `std`, and the choice has concrete reasons:

- **Priorities by the nature of the work.** `Traits` says what the task is: `TaskKind::Io` (may block) or `TaskKind::Compute` (pure computation). `TaskPriority::UserVisible` (default, someone is waiting) goes before `TaskPriority::Background` (prefetch, indexing). To avoid starvation, a waiting `Background` job runs after at most `BACKGROUND_EVERY` (16) `UserVisible` jobs. The rule counts jobs, not time, so the test needs no clock. `SequenceKey` (`Traits::serial`) puts work in named queues: jobs of the same key run one at a time, in order; different keys run in parallel.
- **Zero idle work.** A worker with no job sleeps on a `Condvar` with no deadline. There is no timer thread or polling loop. The `MainConductor` is only drained when the host says so; between frames nothing runs. The host sleeps in `ControlFlow::Wait` or `WaitUntil` with the deadline of the next timer.
- **No runtime in the browser.** On `wasm32` there are no threads: `Compute` and `Io` run the job on the calling thread, and `spawn_local` uses the page's event loop through a `LocalSpawner` installed by the host. A multithreaded runtime would need a separate build path for the web; here the same code compiles for both targets.
- **Determinism.** `TestRuntime` installs a `VirtualClock` on the test thread: `advance` moves time, `rt.block_on` jumps to the next deadline, and no test really sleeps. The futures are hand-written (`timer::sleep`, `token.cancelled()`, `Reply`), so the wake-up order is that of the queue, not of an opaque scheduler. The backoff and interval tests check the exact instants (for example, `[(1, 0), (2, 100), (3, 300), (4, 700)]`).
- **No external dependencies.** The crate's `Cargo.toml` has no dependency, not even for random numbers: the backoff jitter uses a hand-written, deterministic SplitMix64. This keeps compile time and binary weight under control. The workspace's `release-min` profile (`opt-level = "z"`, full LTO, `codegen-units = 1`, `strip`) produces the smallest native binary.
- **Caveat.** `release-min` uses `panic = "abort"`. In that profile the `catch_unwind` that isolates a job's panic has no effect: a panic brings the process down. In the development and ordinary release profiles the containment works as described above.

### Integration

Implemented and tested, including timers, channels and the virtual clock. Integration with `iron-engine-ui`:

- `WinitApp` has a `MainConductor<dyn MainContext>` and drains with `drain_until_idle`; the `MainHandle` wakes the event loop (one user event per burst). `TaskQueue`, `TaskSender` and `AppTask` were removed; see the migration section in the `iron-engine-ui` README.
- `WinitApp` adds the deadline of the next timer to `ControlFlow::WaitUntil`; on the web, `iron-host-web` installs `WinitApp::with_timer_arm` with a single `setTimeout`.
- `RemoteSignal<T>` (in `iron_engine_ui::core::conductor`) lets a worker write to a UI signal without receiving the host.
- The three UI workers use these pieces: layout persistence (`spawn_blocking`, that is, the `iron-workspace-io` sequence of the I/O executor, + `Reply` + `TaskScope`), GPU initialization (`spawn_blocking_thread`, cancelled between adapter and device) and GPU completion (`Conductor` with a one-message inbox, `Overflow::DropNewest`).

Out of scope: a pluggable `ConductorRuntime` (tokio/web) and background work on the web.

### Browser (wasm32)

The crate compiles for `wasm32-unknown-unknown`. There are no threads there: use `Conductor::spawn_inline` (it runs the expired timers in `run_until_idle`; `next_deadline()` says when to call).

- **Clock.** The 2 ms budget, the timers and the deadlines read the clock from `set_clock`, which the host installs (`iron_engine_core::time` passes its clock source on to here). With no clock installed, native targets read the `std` monotonic clock; on `wasm32` the reading is zero. Only `clock.rs` touches `std::time::Instant` (ensured by `clippy.toml` and by `tests/portable_boundary.rs`).
- **Waits with a deadline.** `Mailbox::send_timeout`, `Mailbox::recv_timeout` and `Reply::recv_timeout` no longer use `std::time::Instant` and do not panic because of the clock. But they are blocking waits: the browser's main thread cannot block. There, use `try_*`, `Reply` as a future or `MainHandle::listen`.
- **Futures without `Send` and without a thread.** `spawn_local(future, then)` runs a future on the page's event loop and answers through a `Reply`. It needs a `LocalSpawner` installed with `set_local_spawner` (`iron-host-web` installs `wasm_bindgen_futures::spawn_local`); without it, it returns `NoLocalSpawner`. A `sleep` inside it is woken by the `MainConductor`'s timer queue.

## `observe` (formerly `iron-observe`)



One observability component for Iron Engine UI: debug and telemetry in the same place.

- Zero dependencies, no `unsafe`, no threads. Entry points take `f64` millisecond timestamps; `now_ms()` gives a shared monotonic clock (native: time since first call; wasm32: 0.0 unless `set_clock` installs one), so it builds for `wasm32-unknown-unknown`.
- Thread-safe (`Send + Sync`); conductor workers can record from any thread.
- Zero cost when disabled: each entry point does one relaxed `AtomicBool` load and returns.
- All buffers are bounded (percentile windows, 4096 trace events, 512 logs, 64 issues).

### What it tracks

System load (CPU % of one core and of the machine, RSS, threads, GPU time-on-GPU estimate and memory), frames (percentiles, fps, jank), action latency (received to presented), conductor queues (depth, throughput, drops, panics, stalls, job times), drains, timers, issues and logs.

`gpu_busy_percent` is an estimate: summed `gpu_frame_ms` from timestamp queries over the wall window, not vendor utilisation.

### Health checks

Each raises an `Issue` at most once per second of fed time per code: `jank`, `long_task`, `queue_stall`, `queue_saturated`, `queue_drops`, `worker_panic`, `input_latency`, `timer_late`, `gpu_memory_growth`, `gpu_over_budget`, `cpu_saturation`, `frame_pacing`.

### Use

```rust
use iron_engine_runtime::observe::{global, FrameRecord};

let obs = global();
obs.set_enabled(true);
obs.set_tracing(true);
obs.frame(FrameRecord { start_ms: 0.0, end_ms: 9.0, ..Default::default() });
let json = obs.to_json();            // schema "iron-observe/1"
let trace = obs.to_chrome_trace();   // open in ui.perfetto.dev
```

### Sources

The older recorders are thin feeders into this component; their own outputs are unchanged. Nothing is forwarded while the observer is disabled.

| Source | Feeds | Notes |
| --- | --- | --- |
| `iron-host-winit` `app/observe.rs` | frames, actions, queue samples, drains, process and GPU samples | The only source of frames and actions. |
| `TelemetryRecorder::record_issue` | `issue` | Severity `Info/Warn/Critical` maps 1:1; area `Performance/Usability/Stability` maps to `Frame/Input/Failure`. |
| `TelemetryRecorder::record_timer_fire` | `timer` | Lateness in ms by timer kind (`once`, `interval`, `sleep`). |
| `TelemetryRecorder::record_navigation`, `page_visibility` | `instant` (cat `app`) | Events `navigate`, `page_visible`, `page_hidden`. |
| `conductor` io and compute workers | `job("job", "io" or "compute", ...)` | Run time and queue wait of every job (a job a worker submitted to its own pool before the observer was enabled reports a zero wait); thread id is `1 + slot` (io) or `1001 + slot` (compute). |
| `conductor` mailbox overflow | `issue` `mailbox_drop` | Per dropped message under `DropNewest` and `DropOldest`. |
| `TelemetryRecorder` frame calls | not forwarded | Host already records frames; forwarding would double count. |
| `UiDiagnostics` (input timing, layout and paint counters) | not forwarded | Input timing is the host's `action`; layout and paint cost arrives in `FrameRecord`. |
| Motion trace (`motion_trace.rs`) | not forwarded | Per-sample spring data is too heavy for the shared rings. |

### Metrics in the model of OpenTelemetry

`Observer::metrics()` and `guardian_metrics()` give the same numbers as `Metric` values: a name with dots, a UCUM unit (`s`, `By`, `{frame}`), a kind (gauge, counter, up-down counter, histogram) and points with attributes. `MetricSet::to_otlp_json()` writes the OTLP/JSON a collector takes at `/v1/metrics`. Building it reads counters that exist anyway; with nobody asking, it costs nothing. `Observer::duration(name, ms)` adds an operation of your own under `iron.operation.duration`.

## `guardian` (formerly `iron-guardian`)


Central, application-wide cleanup guardian.


Components clean up through their own `Drop` (first safety factor). The guardian is the second factor: it keeps a record of every cleanup a component registered with `hold`, so when a component fails (panics) it runs whatever that component never released.

- `hold(owner, label, cleanup) -> Lease`: dropping the lease runs the cleanup once; `release` runs it now; `forget` unregisters without running.
- `guard(owner, label, f)`: runs `f`, catching a panic, then runs the owner's remaining cleanups and returns a `Failure`.
- `fail`, `release_owner`, `held`, `total_held`, `failures`, `on_failure`: sweep without a panic, quiet sweep, inspection and observers.
- `Cache` and `register_cache`: the inventory of caches. Each cache says what it holds, its limit and its hits, and gives memory back when asked; `caches` lists them and `report` adds what cleaning did.
- `memory_pressure(Moderate | Critical)`: the system is short of memory. Moderate frees what nobody shows, critical everything that can be made again. The host calls it for the notices of Windows, Android and iOS.

Resources are reclaimed in five layers, each one catching what the one before cannot: the owner's `Drop`; the guardian's leases (failures and orphans); the limit of each cache; the host, when a window is idle, hidden or suspended; and memory pressure.

State is thread-local (one guardian per UI thread). On `panic = "abort"` targets (typically wasm32) `guard` cannot catch; the process aborts, but leases still work.

## `common` (formerly `iron-common`)


Small, dependency-free helpers that several Iron Engine UI crates need. Each crate used to carry its own copy.

| Module | What it has |
| --- | --- |
| `json` | `JsonWriter` (commas and optional indentation), `escape_into`, `quote`, `format_number` |
| `base64` | Standard RFC 4648 base64 with padding: `encode`, and a strict, canonical-only `decode` |
| `stats` | `nearest_rank` percentile (integer percent, exact), `quantile_linear` (type 7, the NumPy and R default), `mean` |
| `panic` | `panic_text`: the `&str` or `String` message inside a panic payload |


It spawns no threads and keeps no state.
