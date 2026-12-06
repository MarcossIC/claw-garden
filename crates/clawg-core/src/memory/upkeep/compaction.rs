//! Compaction of the `vec0` tables.
//!
//! sqlite-vec 0.1.9 inserts only into the newest chunk of a partition and
//! frees a chunk only once every slot of it is empty, so the slot a delete
//! leaves in an older chunk is never used again. Moving the live rows of such
//! a chunk into the newest one empties it, and sqlite-vec frees it: its pages
//! go to SQLite's free list, which the writes after it reuse.

/// One chunk of a `vec0` partition: its id in `<table>_chunks`, how many
/// slots it has and how many of them hold a live row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub id: i64,
    pub size: i64,
    pub live: i64,
}

/// The chunks of one partition whose rows a compaction moves, oldest first:
/// every chunk with an empty slot except the newest, which is where the rows
/// go, and only once the empty slots outside the newest add up to a whole
/// chunk, the least a compaction can give back.
pub(crate) fn chunks_to_move(chunks: &[Chunk]) -> Vec<i64> {
    let Some(newest) = chunks.iter().max_by_key(|c| c.id) else {
        return Vec::new();
    };
    let mut older: Vec<&Chunk> = chunks.iter().filter(|c| c.id != newest.id).collect();
    let holes: i64 = older.iter().map(|c| c.size - c.live).sum();
    if holes < newest.size {
        return Vec::new();
    }
    older.retain(|c| c.live < c.size);
    older.sort_by_key(|c| c.id);
    older.iter().map(|c| c.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: i64, live: i64) -> Chunk {
        Chunk { id, size: 1024, live }
    }

    #[test]
    fn fewer_holes_than_a_chunk_move_nothing() {
        let chunks = [chunk(1, 1000), chunk(2, 600), chunk(3, 10)];
        assert_eq!(chunks_to_move(&chunks), Vec::<i64>::new());
    }

    #[test]
    fn a_chunk_of_holes_moves_every_chunk_with_holes_but_the_newest() {
        let chunks = [chunk(7, 400), chunk(2, 1024), chunk(9, 3), chunk(4, 400)];
        assert_eq!(chunks_to_move(&chunks), [4, 7]);
    }

    #[test]
    fn a_full_chunk_stays() {
        let chunks = [chunk(1, 1024), chunk(2, 0), chunk(3, 1024), chunk(4, 500)];
        assert_eq!(chunks_to_move(&chunks), [2]);
    }

    #[test]
    fn a_partition_of_one_chunk_moves_nothing() {
        assert_eq!(chunks_to_move(&[chunk(1, 3)]), Vec::<i64>::new());
        assert_eq!(chunks_to_move(&[]), Vec::<i64>::new());
    }
}
