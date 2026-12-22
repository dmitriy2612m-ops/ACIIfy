use std::path::PathBuf;

use asciify_media::{MediaSource, SourceKind};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn static_images_decode_to_rgba_and_restart() {
    for name in ["still.png", "still.jpg", "still.webp"] {
        let mut source = MediaSource::open(&fixture(name)).unwrap();
        assert_eq!(source.kind(), SourceKind::Image);
        assert!(source.is_static());
        let mut pixels = Vec::new();
        let meta = source.decode_into(&mut pixels).unwrap().unwrap();
        assert_eq!((meta.width, meta.height), (64, 36));
        assert_eq!(pixels.len(), 64 * 36 * 4);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
        assert!(source.decode_into(&mut pixels).unwrap().is_none());
        source.restart().unwrap();
        assert!(source.decode_into(&mut pixels).unwrap().is_some());
    }
}

#[test]
fn gif_decodes_timestamps_restarts_and_keeps_looping_finite() {
    let mut source = MediaSource::open(&fixture("animated.gif")).unwrap();
    assert_eq!(source.kind(), SourceKind::Gif);
    let mut pixels = Vec::new();
    let mut timestamps = Vec::new();
    let mut durations = Vec::new();
    while let Some(meta) = source.decode_into(&mut pixels).unwrap() {
        assert_eq!((meta.width, meta.height), (32, 24));
        assert_eq!(pixels.len(), 32 * 24 * 4);
        timestamps.push(meta.pts_ms);
        durations.push(meta.duration_ms);
    }
    assert_eq!(timestamps, vec![0, 40, 120, 160]);
    assert_eq!(durations, vec![40, 80, 40, 120]);
    assert!(source.decode_into(&mut pixels).unwrap().is_none());

    source.restart().unwrap();
    let first = source.decode_into(&mut pixels).unwrap().unwrap();
    assert_eq!(first.pts_ms, 0);
    assert_eq!(first.duration_ms, 40);
}

#[test]
fn missing_and_unknown_sources_fail_cleanly() {
    assert!(MediaSource::open(&fixture("does-not-exist.png")).is_err());
    assert!(MediaSource::open(&fixture("unsupported.txt")).is_err());
}

#[test]
fn gif_seek_into_restores_exact_frame_timestamp() {
    let mut source = MediaSource::open(&fixture("animated.gif")).unwrap();
    let mut pixels = Vec::new();
    let meta = source.seek_into(120, &mut pixels).unwrap().unwrap();
    assert_eq!(meta.pts_ms, 120);
    assert_eq!(meta.duration_ms, 40);
    let next = source.decode_into(&mut pixels).unwrap().unwrap();
    assert_eq!(next.pts_ms, 160);
    let end = source.decode_into(&mut pixels).unwrap();
    assert!(end.is_none());

    let mut reopened = MediaSource::open(&fixture("animated.gif")).unwrap();
    let meta = reopened.seek_into(100, &mut pixels).unwrap().unwrap();
    assert_eq!(
        meta.pts_ms, 120,
        "seek returns the first frame at or after the target"
    );
}
