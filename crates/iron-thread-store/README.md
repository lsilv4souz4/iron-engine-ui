# iron-thread-store

**Depends on:** no other workspace crate.

Per-thread values for the crates of Iron Engine UI, kept behind **one**
operating system thread-local key on Android, and as standard thread-locals
everywhere else.

On Android the standard library implements each `thread_local!` static with
its own `pthread` key, created the first time the static is used, and bionic
allows 128 keys per process, shared with the system and every other library.
A UI library with many per-thread statics runs out of keys when the app
touches enough of it, and the process aborts with "out of TLS keys". On
Android this crate keeps every value in one per-thread table, so the whole
library uses a single key.

The other platforms have no such limit, and there each value is a standard
`thread_local!` underneath, with its direct access. The code that declares and uses a value is the same on
both. The `single-key` feature puts the table on any platform, to test that
path off Android.

```rust
use std::cell::Cell;

iron_thread_store::thread_store! {
    static COUNTER: Cell<u32> = const { Cell::new(0) };
}

COUNTER.set(COUNTER.get() + 1);
assert_eq!(COUNTER.get(), 1);
```

`thread_store!` takes the same input as `thread_local!` and gives a
`StoreKey<T>` with the `LocalKey` methods the library uses: `with`,
`try_with`, and, for `Cell` and `RefCell`, `get`, `set`, `take`, `replace`,
`with_borrow` and `with_borrow_mut`.

Each value is created on its first use in a thread, as with `thread_local!`.
A value is dropped when its thread ends. Once the thread has destroyed a
value, `with` hands its closure a fresh one that lives only for that call, so
a destructor that reaches another per-thread value does not abort the thread.

A caller with a hot loop on the table path can put one `with` around the
whole loop: the lookup is paid once.

A guard in `iron-engine-ui` (`tests/thread_store_only.rs`) fails when a
library crate declares a `thread_local!` of its own.
