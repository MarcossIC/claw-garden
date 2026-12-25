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
use std::sync::atomic::{AtomicU8, Ordering};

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

const MODEL_DIR_VAR: &str = "CLAWG_E5_MODEL_DIR";
const TOKENIZER_FILE: &str = "tokenizer.json";
/// The saving a compact unigram has to reach to be worth keeping: 150 MiB.
const GATE_BYTES: i64 = 150 * 1024 * 1024;
/// The capacity `tokenizers` gives the empty cache of a unigram model.
const CACHE_CAPACITY: usize = 10_000;

/// What one structure held while it lived, and what was left after dropping it.
#[derive(Debug, Clone, Copy)]
struct Part {
    held: Count,
    left: Count,
}

fn measure<T>(build: impl FnOnce() -> T) -> Part {
    start();
    let value = black_box(build());
    let held = read();
    drop(value);
    let left = stop();
    Part { held, left }
}

/// The unigram model of the file, read with `serde_json` and not with
/// `tokenizers`, so the measured parse is the only one of its kind.
struct Unigram {
    pieces: Vec<(String, f64)>,
    unk_id: usize,
    byte_fallback: bool,
}

fn unigram_of(json: &[u8]) -> Unigram {
    let file: serde_json::Value = serde_json::from_slice(json).expect("tokenizer.json is JSON");
    let model = &file["model"];
    assert_eq!(model["type"], "Unigram", "the model of tokenizer.json is a unigram");
    let pieces = model["vocab"]
        .as_array()
        .expect("the model has a vocabulary")
        .iter()
        .map(|entry| {
            let piece = entry[0].as_str().expect("a piece is a string").to_owned();
            let score = entry[1].as_f64().expect("a score is a number");
            (piece, score)
        })
        .collect();
    let unk_id = model["unk_id"].as_u64().expect("the model names its unknown piece");
    Unigram {
        pieces,
        unk_id: usize::try_from(unk_id).expect("the unknown id fits in a usize"),
        byte_fallback: model["byte_fallback"].as_bool().unwrap_or(false),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn mib(bytes: i64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "a size printed with one decimal")]
    let mib = bytes as f64 / (1024.0 * 1024.0);
    format!("{mib:.1} MiB")
}

fn row(name: &str, bytes: i64, blocks: i64) {
    println!("| {name} | {bytes} | {} | {blocks} |", mib(bytes));
}

#[test]
#[ignore = "needs the model's tokenizer.json in CLAWG_E5_MODEL_DIR"]
fn the_parsed_tokenizer_is_measured_by_part() {
    let dir = std::env::var_os(MODEL_DIR_VAR)
        .unwrap_or_else(|| panic!("{MODEL_DIR_VAR} must name the directory that holds {TOKENIZER_FILE}"));
    let path = std::path::Path::new(&dir).join(TOKENIZER_FILE);
    let json = std::fs::read(&path).unwrap_or_else(|e| panic!("{} does not read: {e}", path.display()));
    let model = unigram_of(&json);
    let shape = trie_shape(model.pieces.iter().map(|(piece, _)| piece.as_bytes()));
    let piece_bytes: usize = model.pieces.iter().map(|(piece, _)| piece.len()).sum();

    // What the process sets up once on the first parse is not the tokenizer's.
    drop(tokenizers::Tokenizer::from_bytes(&json).expect("tokenizer.json parses"));

    let whole = measure(|| tokenizers::Tokenizer::from_bytes(&json).expect("tokenizer.json parses"));
    let unigram = measure(|| {
        tokenizers::models::unigram::Unigram::from(model.pieces.clone(), Some(model.unk_id), model.byte_fallback)
            .expect("the unigram model builds")
    });
    let vocab = measure(|| model.pieces.clone());
    let map = measure(|| {
        let mut ids = std::collections::HashMap::new();
        for (id, (piece, _)) in model.pieces.iter().enumerate() {
            ids.insert(piece.clone(), u32::try_from(id).expect("an id fits in a u32"));
        }
        ids
    });
    let cache = measure(|| std::collections::HashMap::<String, Vec<String>>::with_capacity(CACHE_CAPACITY));

    for (name, part) in [("tokenizer", whole), ("unigram", unigram), ("vocab", vocab), ("map", map), ("cache", cache)] {
        assert_eq!((part.left.bytes, part.left.blocks), (0, 0), "dropping the {name} gives back what it took");
    }
    let parts = vocab.held.bytes + map.held.bytes + cache.held.bytes;
    assert!(parts <= unigram.held.bytes, "the vocabulary, the map and the cache fit in the unigram model");

    let trie_bytes = unigram.held.bytes - parts;
    let trie_blocks = unigram.held.blocks - vocab.held.blocks - map.held.blocks - cache.held.blocks;
    let estimate = size(compact_estimate(model.pieces.len(), piece_bytes, shape.nodes));
    let saving = unigram.held.bytes - estimate;

    println!("tokenizer.json: {} bytes, sha256 {}", json.len(), sha256_hex(&json));
    println!(
        "pieces: {}, piece bytes: {piece_bytes}, trie nodes: {} without the root, {} with children",
        model.pieces.len(),
        shape.nodes,
        shape.with_children
    );
    println!("| Part | Bytes | | Blocks |");
    println!("|---|---|---|---|");
    row("Tokenizer", whole.held.bytes, whole.held.blocks);
    row("Unigram", unigram.held.bytes, unigram.held.blocks);
    row("Vocabulary", vocab.held.bytes, vocab.held.blocks);
    row("Map", map.held.bytes, map.held.blocks);
    row("Cache", cache.held.bytes, cache.held.blocks);
    row("Trie (unigram - vocabulary - map - cache)", trie_bytes, trie_blocks);
    row("Rest (tokenizer - unigram)", whole.held.bytes - unigram.held.bytes, whole.held.blocks - unigram.held.blocks);
    println!("peak while parsing: {} bytes ({})", whole.held.peak, mib(whole.held.peak));
    println!("compact estimate: {estimate} bytes ({})", mib(estimate));
    println!("saving: {saving} bytes ({}), gate {GATE_BYTES} bytes ({})", mib(saving), mib(GATE_BYTES));
    println!("gate: {}", if saving >= GATE_BYTES { "passes" } else { "does not pass" });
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

/// Waits without asking for memory: where the standard library builds its locks
/// on pthread, as on macOS, the first use of a `Mutex`, a `Condvar` or a
/// `Barrier` allocates, and the thread that counts would count it.
fn wait_for(step: &AtomicU8, value: u8) {
    while step.load(Ordering::Acquire) != value {
        std::thread::yield_now();
    }
}

#[test]
fn the_counter_ignores_other_threads() {
    const COUNTING: u8 = 1;
    const ALLOCATED: u8 = 2;
    const COUNTED: u8 = 3;

    let step = std::sync::Arc::new(AtomicU8::new(0));
    let other = {
        let step = step.clone();
        std::thread::spawn(move || {
            wait_for(&step, COUNTING);
            let buffer: Vec<u8> = black_box(Vec::with_capacity(1000));
            step.store(ALLOCATED, Ordering::Release);
            wait_for(&step, COUNTED);
            drop(buffer);
        })
    };

    start();
    step.store(COUNTING, Ordering::Release);
    wait_for(&step, ALLOCATED);
    let seen = stop();
    step.store(COUNTED, Ordering::Release);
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
