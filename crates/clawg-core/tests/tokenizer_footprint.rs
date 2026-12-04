//! What the parsed tokenizer of the embedding model holds, part by part, and
//! what a compact unigram model would hold instead.
//!
//! The measurement needs the model's `tokenizer.json`: `CLAWG_E5_MODEL_DIR` is
//! the directory that holds it, as for `e5_golden`. It prints a table:
//! `CLAWG_E5_MODEL_DIR=<dir> cargo test -p clawg-core --test tokenizer_footprint -- --ignored --nocapture`
//!
//! The counts are the bytes Rust asks for, without what the system allocator
//! adds to each block. The allocator below counts only the thread that turned
//! counting on, so the other tests of this binary never reach the counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

/// What one thread asked for since it started counting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Count {
    bytes: i64,
    blocks: i64,
    peak: i64,
}

thread_local! {
    static COUNT: Cell<Option<Count>> = const { Cell::new(None) };
}

fn record(bytes: i64, blocks: i64) {
    // `try_with`, because a thread that is ending still frees memory.
    let _ = COUNT.try_with(|c| {
        if let Some(mut count) = c.get() {
            count.bytes += bytes;
            count.blocks += blocks;
            count.peak = count.peak.max(count.bytes);
            c.set(Some(count));
        }
    });
}

struct Counting;

// SAFETY: every call is forwarded to `System` with the caller's own arguments;
// counting only reads and writes a `Cell` without a destructor.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(size(layout.size()), 1);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(size(layout.size()), 1);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        record(-size(layout.size()), -1);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            record(size(new_size) - size(layout.size()), 0);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn size(bytes: usize) -> i64 {
    i64::try_from(bytes).expect("an allocation fits in an i64")
}

fn start() {
    COUNT.with(|c| c.set(Some(Count::default())));
}

fn read() -> Count {
    COUNT.with(Cell::get).expect("counting is on")
}

fn stop() -> Count {
    let count = read();
    COUNT.with(|c| c.set(None));
    count
}

/// The nodes of a byte trie holding `pieces`: every distinct prefix is a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrieShape {
    /// Nodes without the root.
    nodes: usize,
    /// Nodes that have at least one child, the root included.
    with_children: usize,
}

fn trie_shape<'a>(pieces: impl Iterator<Item = &'a [u8]>) -> TrieShape {
    let mut prefixes = std::collections::HashSet::new();
    let mut inner = std::collections::HashSet::new();
    for piece in pieces {
        for end in 1..=piece.len() {
            prefixes.insert(&piece[..end]);
            if end < piece.len() {
                inner.insert(&piece[..end]);
            }
        }
    }
    let root = usize::from(!prefixes.is_empty());
    TrieShape { nodes: prefixes.len(), with_children: inner.len() + root }
}

/// Bytes of a unigram model with every piece in one buffer, its bounds as
/// `u32`, its scores as `f64` and the trie as flat arrays of 12 bytes a node
/// (the byte, the first child and the piece id), the root included. A piece's
/// id is found by walking the trie, so there is no map.
fn compact_estimate(pieces: usize, piece_bytes: usize, nodes: usize) -> usize {
    piece_bytes + 4 * (pieces + 1) + 8 * pieces + 12 * (nodes + 1)
}

#[test]
fn the_counter_sees_one_allocation_of_its_thread() {
    start();
    let buffer: Vec<u8> = black_box(Vec::with_capacity(1000));
    let held = read();
    drop(buffer);
    let after = stop();

    assert_eq!((held.bytes, held.blocks), (1000, 1));
    assert_eq!((after.bytes, after.blocks), (0, 0));
    assert_eq!(after.peak, 1000);
}

#[test]
fn the_counter_ignores_other_threads() {
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let other = {
        let barrier = barrier.clone();
        std::thread::spawn(move || {
            barrier.wait();
            let buffer: Vec<u8> = black_box(Vec::with_capacity(1000));
            barrier.wait();
            barrier.wait();
            drop(buffer);
        })
    };

    start();
    barrier.wait();
    barrier.wait();
    let seen = stop();
    barrier.wait();
    other.join().expect("the other thread ends");

    assert_eq!(seen, Count::default());
}

#[test]
fn the_trie_nodes_are_the_distinct_byte_prefixes() {
    let pieces = ["a", "ab", "b"];

    let shape = trie_shape(pieces.iter().map(|p| p.as_bytes()));

    assert_eq!(shape, TrieShape { nodes: 3, with_children: 2 });
}

#[test]
fn the_compact_estimate_follows_its_formula() {
    // 4 bytes of text, 4 bounds of 4 bytes, 3 scores of 8 and 4 nodes of 12.
    assert_eq!(compact_estimate(3, 4, 3), 4 + 16 + 24 + 48);
}
