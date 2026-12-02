use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use copythat::ocr::{OcrResult, OcrTask, spawn_ocr_worker};

#[test]
fn ocr_reads_text_from_screenshot() {
    let image_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ocr_sample.png");

    let (task_tx, task_rx) = mpsc::channel::<OcrTask>();
    let (result_tx, result_rx) = mpsc::channel::<OcrResult>();
    spawn_ocr_worker(task_rx, result_tx, || {});

    let id = uuid::Uuid::new_v4();
    task_tx
        .send(OcrTask {
            entry_id: id,
            image_path,
        })
        .unwrap();

    // Debug builds run tract unoptimized, so allow plenty of time.
    let result = result_rx
        .recv_timeout(Duration::from_secs(300))
        .expect("OCR result");
    assert_eq!(result.entry_id, id);
    let text = result.text.expect("OCR should succeed").to_lowercase();
    assert!(text.contains("tract"), "unexpected OCR text: {}", text);
    assert!(
        text.contains("binary size"),
        "unexpected OCR text: {}",
        text
    );
}
