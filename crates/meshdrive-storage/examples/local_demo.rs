//! Phase 2 local storage engine demonstration example.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;

use meshdrive_core::{ByteCount, ChunkSize, FileId};
use meshdrive_storage::{LocalDevEngine, LocalPayloadStore};
use tempfile::TempDir;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let chunk_size = ChunkSize::for_testing(1024)?;
    let store = LocalPayloadStore::open_development(dir.path(), ByteCount::new(64 * 1024 * 1024))?;
    let mut engine = LocalDevEngine::new(store, chunk_size);

    // Deterministic sample with repeated blocks to demonstrate deduplication
    let mut sample = Vec::with_capacity(3500);
    sample.extend_from_slice(&[0x11_u8; 1024]);
    sample.extend_from_slice(&[0x22_u8; 1024]);
    sample.extend_from_slice(&[0x11_u8; 1024]);
    sample.extend_from_slice(b"meshdrive-phase-02-tail");

    let first = engine.ingest(FileId::new(), Cursor::new(&sample))?;
    let mut reconstructed = Vec::new();
    engine.reconstruct_to_writer(&first.manifest, &mut reconstructed)?;
    assert_eq!(reconstructed, sample);

    println!("MeshDrive Phase 2 local storage demonstration");
    println!("Input bytes: {}", first.logical_bytes);
    println!("Logical chunks: {}", first.logical_chunks);
    println!("New physical payloads: {}", first.new_physical_payloads);
    println!("Reused chunk references: {}", first.reused_chunk_references);
    println!("Whole-file BLAKE3: {}", first.file_digest);
    println!("Reconstruction: verified");
    Ok(())
}
