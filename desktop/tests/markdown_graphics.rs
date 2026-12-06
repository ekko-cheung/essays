use document_graphics::{RasterOptions, mermaid::Background, worker::Worker};
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

#[test]
fn essays_worker_renders_mermaid_without_opening_the_workspace() {
    let mut worker = Worker::spawn(
        Path::new(env!("CARGO_BIN_EXE_essays")),
        "--markdown-diagram-worker",
    )
    .unwrap();
    let raster = worker
        .render_with_background(
            "flowchart LR\nA[Markdown] --> B[Preview]",
            true,
            Background::Transparent,
            RasterOptions::fit((400, 200)),
            Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .unwrap()
        .expect("basic flowchart");
    assert!(raster.width > 100 && raster.height > 20);
    assert!(raster.rgba.chunks_exact(4).any(|pixel| pixel[3] > 200));
}
