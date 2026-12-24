#![cfg(not(target_arch = "wasm32"))]

use gcad::host;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

fn directory() -> TempDir {
    tempfile::Builder::new()
        .prefix("input-recording-")
        .tempdir()
        .unwrap()
}

#[test]
fn concurrent_tests_never_share_a_directory() {
    let threads = std::thread::available_parallelism().map_or(2, usize::from);
    let arrived = std::sync::atomic::AtomicUsize::new(0);
    let made: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    (1..=200)
                        .map(|round| {
                            arrived.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            while arrived.load(std::sync::atomic::Ordering::SeqCst)
                                < round * threads
                            {
                                std::thread::yield_now();
                            }
                            directory()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap())
            .collect()
    });
    let distinct: std::collections::BTreeSet<_> = made.iter().map(TempDir::path).collect();
    assert_eq!(distinct.len(), made.len(), "directories handed out twice");
}

#[test]
fn consumed_bytes_and_missing_observations_survive_later_file_changes() {
    let root = directory();
    let source = root.path().join("source.bin");
    let optional = root.path().join("optional.bin");
    std::fs::write(&source, b"consumed").unwrap();
    let (_, reads) = host::recording(|| {
        let read = host::read(&source);
        assert_eq!(
            read.as_deref().ok(),
            Some(&b"consumed"[..]),
            "read {read:?} of {} on {:?}, on disk {:?}, covered by snapshot {}",
            source.display(),
            std::thread::current().id(),
            std::fs::read(&source),
            host::covering(&source).is_some()
        );
        assert!(host::is_file(&source));
        assert!(!host::is_file(&optional));
        assert!(host::read(&optional).is_err());
    });
    assert!(reads.unchanged());
    assert_eq!(reads.files().count(), 2);
    let consumed: [u8; 32] = Sha256::digest(b"consumed").into();
    let before = reads.contents();
    assert!(before.contains(&(source.clone(), Some(consumed), true)));
    assert!(before.contains(&(optional.clone(), None, false)));
    std::fs::write(&source, b"a new and longer version").unwrap();
    std::fs::write(&optional, b"now present").unwrap();
    assert!(!reads.unchanged());
    assert_eq!(reads.contents(), before);
}

#[test]
fn nested_and_worker_merges_keep_conflicts_and_deduplicate_identical_reads() {
    let root = directory();
    let source = root.path().join("source.bin");
    std::fs::write(&source, b"first").unwrap();
    let (_, mut reads) = host::recording(|| {
        host::read(&source).unwrap();
        std::fs::write(&source, b"other").unwrap();
        host::recording(|| host::read(&source).unwrap());
    });
    let first: [u8; 32] = Sha256::digest(b"first").into();
    let other: [u8; 32] = Sha256::digest(b"other").into();
    assert!(
        reads
            .contents()
            .contains(&(source.clone(), Some(first), true))
    );
    assert!(
        reads
            .contents()
            .contains(&(source.clone(), Some(other), true))
    );
    assert!(!reads.unchanged());
    let worker_path = source.clone();
    let worker = std::thread::spawn(move || {
        host::recording(|| {
            std::fs::remove_file(&worker_path).unwrap();
            assert!(!host::is_file(&worker_path));
        })
        .1
    })
    .join()
    .unwrap();
    reads.merge(worker.clone());
    let (_, outer) = host::recording(|| host::observe_reads(reads.clone()));
    assert_eq!(outer.contents(), reads.contents());
    assert!(!outer.unchanged());
    let once = reads.contents();
    reads.merge(worker);
    assert_eq!(reads.contents(), once);
    assert!(once.contains(&(source, None, false)));
    assert_eq!(reads.files().count(), 1);
    assert!(!reads.unchanged());
}
