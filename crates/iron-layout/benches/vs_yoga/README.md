# iron-layout against Taffy and Yoga

The same trees and scenarios as `benches/vs_taffy.rs` (they live in
`benches/common/`), with [Yoga](https://github.com/facebook/yoga) as a third
engine.

This folder is a standalone package with its own `[workspace]`: the
repository's `cargo build` / `cargo test` / `cargo bench` never touch it.
Yoga is C++ and is compiled here from its source, so running this needs what
building the engine does not: a C++20 compiler and a checkout of Yoga.

## Running

```sh
cd crates/iron-layout/benches/vs_yoga
git clone --depth 1 --branch v3.2.2 https://github.com/facebook/yoga yoga
cargo run --release                     # times, and the node check
cargo run --release --features memory   # what each engine allocates
```

The checkout goes in `./yoga` (ignored by git), or anywhere else with
`YOGA_DIR` pointing at it. Yoga is always compiled optimized.

## How Yoga is called

`src/main.rs` declares by hand the part of Yoga's C API it uses (about
twenty functions of `yoga/Yoga.h`). The Rust bindings on crates.io generate
theirs with bindgen, which needs libclang installed; this does not.

Yoga runs with its web defaults (`YGConfigSetUseWebDefaults`): row direction,
`flex-shrink: 1` and stretched content, as CSS and the other two engines.

## Reading the tables

**Times.** One column per engine, then iron-layout's time over each of the
others'. Yoga has no grid: its column shows a dash on the grid scenarios.

**Building the tree.** What creating and linking the nodes costs, with no
layout. Dropping the tree is not timed.

**Nodes placed more than one point away from iron-layout's.** Whether the
engines laid out the same thing. One point is what two ways of rounding the
same layout differ by, so it does not count. Set `IRON_DIFF=1` to see the
first few nodes that differ. In the last run, Taffy differed on no node in any
scenario. Yoga agreed on the boxes, the texts and the chain, and placed most
nodes elsewhere on the nested widgets and the list: its times there are for
another layout. Yoga has no automatic minimum size and no min-content
sizing, which is the likely reason (not traced).

**Memory** (`--features memory`). What each engine keeps allocated for a
laid-out tree and the most it had allocated on the way, with the bytes kept
per node. Every allocation of the process is counted: Rust's by a counting
global allocator, Yoga's by `src/alloc_shim.cpp`, which sends C++ `new` and
`delete` to the same allocator. The timed build has neither, so counting
never disturbs the times.

The times of iron-layout and Taffy match `cargo bench --bench vs_taffy` to
within the noise of the machine (1 to 2% on most scenarios; the list varied
by 15% between two executions).
