//! Background OCR for screenshot clipboard entries using PP-OCRv6 Tiny models.
//!
//! The pipeline has two stages: text detection (finds bounding boxes) and text
//! recognition (reads characters from each box). Both run as ONNX models via
//! the `tract` crate (pure Rust, no external runtime). The character dictionary
//! is embedded alongside the models.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};

use tract_onnx::prelude::*;
use uuid::Uuid;

// Embedded model weights and dictionary.
const DET_MODEL: &[u8] = include_bytes!("../assets/models/ppocr_v6/det.onnx");
const REC_MODEL: &[u8] = include_bytes!("../assets/models/ppocr_v6/rec.onnx");
const KEYS_TXT: &str = include_str!("../assets/models/ppocr_v6/ppocr_keys.txt");
const DET_SIZE: usize = 960;

/// Sent from the UI thread to the OCR worker.
pub struct OcrTask {
    pub entry_id: Uuid,
    pub image_path: PathBuf,
}

/// Sent from the OCR worker back to the UI thread.
pub struct OcrResult {
    pub entry_id: Uuid,
    /// None when OCR failed; empty when the image has no text.
    pub text: Option<String>,
}

// ------------------------------------------------------------------ engine

type RunnableModel = TypedRunnableModel<TypedModel>;

struct OcrEngine {
    det_proto: tract_onnx::pb::ModelProto,
    det_cache: Option<(usize, usize, RunnableModel)>,
    rec: RunnableModel,
    keys: Vec<String>,
}

/// Strip complex dim_param expressions (e.g. `floor(...)`) from an ONNX proto model.
/// Tract's TDim parser can't handle `floor()`. Clearing them lets tract infer shapes
/// from concrete input dimensions instead.
fn sanitize_dim_params(proto: &mut tract_onnx::pb::ModelProto, clear_all: bool) {
    use tract_onnx::pb::tensor_shape_proto::dimension::Value;
    if let Some(graph) = proto.graph.as_mut() {
        let all_values = graph
            .input
            .iter_mut()
            .chain(graph.output.iter_mut())
            .chain(graph.value_info.iter_mut());
        for vi in all_values {
            if let Some(tp) = vi.r#type.as_mut() {
                if let Some(tract_onnx::pb::type_proto::Value::TensorType(tt)) = tp.value.as_mut() {
                    if let Some(shape) = tt.shape.as_mut() {
                        for dim in &mut shape.dim {
                            if let Some(Value::DimParam(ref s)) = dim.value {
                                if clear_all || s.contains("floor") || s.contains("ceil") {
                                    dim.value = None;
                                } else if s.contains('.') {
                                    dim.value = Some(Value::DimParam(s.replace('.', "_")));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn build_det_for_size(
    proto: &tract_onnx::pb::ModelProto,
    h: usize,
    w: usize,
) -> TractResult<RunnableModel> {
    let onnx = tract_onnx::onnx();
    let mut model = onnx.model_for_proto_model(proto)?;
    let dims: Vec<TDim> = [1, 3, h, w].iter().map(|&d| d.into()).collect();
    model.set_input_fact(0, InferenceFact::dt_shape(f32::datum_type(), &dims))?;
    model.into_typed()?.into_runnable()
}

fn load_rec_model(data: &[u8]) -> TractResult<RunnableModel> {
    let onnx = tract_onnx::onnx();
    let mut proto = onnx.proto_model_for_read(&mut std::io::Cursor::new(data))?;
    sanitize_dim_params(&mut proto, false);
    onnx.model_for_proto_model(&proto)?
        .into_optimized()?
        .into_runnable()
}

fn load_det_proto() -> TractResult<tract_onnx::pb::ModelProto> {
    let onnx = tract_onnx::onnx();
    let mut proto = onnx.proto_model_for_read(&mut std::io::Cursor::new(DET_MODEL))?;
    sanitize_dim_params(&mut proto, true);
    Ok(proto)
}

impl OcrEngine {
    fn new() -> TractResult<Self> {
        let det_proto = load_det_proto()?;
        let rec = load_rec_model(REC_MODEL)?;

        // CTC blank (index 0) + characters + space (last).
        let mut keys = Vec::with_capacity(6906);
        keys.push(String::new()); // blank
        for line in KEYS_TXT.lines() {
            keys.push(line.to_string());
        }
        keys.push(" ".to_string()); // space

        Ok(Self {
            det_proto,
            det_cache: None,
            rec,
            keys,
        })
    }

    fn det_model(
        &mut self,
        h: usize,
        w: usize,
    ) -> Result<&RunnableModel, Box<dyn std::error::Error>> {
        if let Some((ch, cw, _)) = &self.det_cache {
            if *ch == h && *cw == w {
                return Ok(&self.det_cache.as_ref().unwrap().2);
            }
        }
        tracing::debug!("building det model for {}x{}", h, w);
        let model = build_det_for_size(&self.det_proto, h, w)?;
        self.det_cache = Some((h, w, model));
        Ok(&self.det_cache.as_ref().unwrap().2)
    }

    fn recognize(&mut self, image_path: &Path) -> Result<String, Box<dyn std::error::Error>> {
        let img = image::open(image_path)?.into_rgb8();
        let boxes = self.detect(&img)?;
        tracing::debug!("detected {} text boxes", boxes.len());
        if boxes.is_empty() {
            return Ok(String::new());
        }

        let mut lines: Vec<String> = Vec::new();
        for b in &boxes {
            let cropped = crop_box(&img, b);
            if let Ok(text) = self.recognize_one(&cropped) {
                let text = text.trim().to_string();
                if !text.is_empty() {
                    lines.push(text);
                }
            }
        }
        Ok(lines.join(" "))
    }

    // ---- detection

    fn detect(
        &mut self,
        img: &image::RgbImage,
    ) -> Result<Vec<[f32; 4]>, Box<dyn std::error::Error>> {
        let (orig_w, orig_h) = (img.width(), img.height());
        let (data, new_w, new_h, pad_w, pad_h) = preprocess_det(img);

        let arr =
            tract_ndarray::Array4::from_shape_vec((1, 3, pad_h as usize, pad_w as usize), data)?;
        let input = Tensor::from(arr);
        let det = self.det_model(pad_h as usize, pad_w as usize)?;
        let outputs = det.run(tvec![input.into()])?;
        let out_view = outputs[0].to_array_view::<f32>()?;
        let shape = out_view.shape();

        // shape: [1, 1, H, W] — a probability map.
        let h = shape[2];
        let w = shape[3];
        let thresh = 0.2_f32;
        let box_thresh = 0.4_f32;

        let flat = out_view.as_slice().unwrap();

        // Build binary mask and find connected components.
        let mut mask = vec![false; h * w];
        for y in 0..h {
            for x in 0..w {
                if flat[y * w + x] > thresh {
                    mask[y * w + x] = true;
                }
            }
        }

        let raw_boxes = find_boxes(&mask, w, h, box_thresh, flat);

        // Split tall boxes into horizontal text-line strips using the mask's
        // row projections.  A text line in the det output is typically <30px.
        let max_line_h = 40usize;
        let mut boxes: Vec<[f32; 4]> = Vec::new();
        for [bx1, by1, bx2, by2] in &raw_boxes {
            let bh = (*by2 - *by1) as usize;
            if bh <= max_line_h {
                boxes.push([*bx1, *by1, *bx2, *by2]);
                continue;
            }
            // Project mask onto Y axis within this box to find text rows.
            let ix1 = (*bx1 as usize).min(w - 1);
            let ix2 = (*bx2 as usize).min(w);
            let iy1 = (*by1 as usize).min(h - 1);
            let iy2 = (*by2 as usize).min(h);
            let mut in_line = false;
            let mut line_start = iy1;
            for y in iy1..=iy2 {
                let has_text = if y < iy2 {
                    (ix1..ix2).any(|x| mask[y * w + x])
                } else {
                    false
                };
                if has_text && !in_line {
                    line_start = y;
                    in_line = true;
                } else if !has_text && in_line {
                    let expand = 2.0_f32;
                    boxes.push([
                        (*bx1 - expand).max(0.0),
                        (line_start as f32 - expand).max(0.0),
                        (*bx2 + expand).min(w as f32),
                        (y as f32 + expand).min(h as f32),
                    ]);
                    in_line = false;
                }
            }
        }

        // Scale boxes back to original image coordinates.
        let sx = orig_w as f32 / new_w as f32;
        let sy = orig_h as f32 / new_h as f32;
        let boxes: Vec<[f32; 4]> = boxes
            .into_iter()
            .map(|[x1, y1, x2, y2]| {
                [
                    (x1 * sx).max(0.0),
                    (y1 * sy).max(0.0),
                    (x2 * sx).min(orig_w as f32),
                    (y2 * sy).min(orig_h as f32),
                ]
            })
            .collect();

        Ok(boxes)
    }

    // ---- recognition

    fn recognize_one(&self, img: &image::RgbImage) -> Result<String, Box<dyn std::error::Error>> {
        let (data, target_h, pad_w) = preprocess_rec(img);
        let arr =
            tract_ndarray::Array4::from_shape_vec((1, 3, target_h as usize, pad_w as usize), data)?;
        let input = Tensor::from(arr);
        let outputs = self.rec.run(tvec![input.into()])?;
        let out_view = outputs[0].to_array_view::<f32>()?;
        let shape = out_view.shape();

        // shape: [1, seq_len, num_classes]
        let seq_len = shape[1];
        let num_classes = shape[2];
        let flat = out_view.as_slice().unwrap();

        let mut result = String::new();
        let mut prev_idx: usize = 0;
        for t in 0..seq_len {
            let row = &flat[t * num_classes..(t + 1) * num_classes];
            let mut best_idx = 0usize;
            let mut best_val = f32::NEG_INFINITY;
            for (c, &v) in row.iter().enumerate() {
                if v > best_val {
                    best_val = v;
                    best_idx = c;
                }
            }
            // CTC decode: skip blanks (0) and repeated characters.
            if best_idx != 0 && best_idx != prev_idx {
                if let Some(ch) = self.keys.get(best_idx) {
                    result.push_str(ch);
                }
            }
            prev_idx = best_idx;
        }
        Ok(result)
    }
}

// ------------------------------------------------------------------ preprocessing

/// Detection preprocessing: resize to max 960, pad to multiples of 32,
/// normalize with ImageNet stats (BGR order), convert to NCHW flat vec.
fn preprocess_det(img: &image::RgbImage) -> (Vec<f32>, u32, u32, u32, u32) {
    let (w, h) = (img.width(), img.height());
    let max_side = DET_SIZE as u32;
    let ratio = if w.max(h) > max_side {
        max_side as f32 / w.max(h) as f32
    } else {
        1.0
    };
    let new_w = ((w as f32 * ratio) as u32).max(32);
    let new_h = ((h as f32 * ratio) as u32).max(32);
    let pad_w = ((new_w + 31) / 32) * 32;
    let pad_h = ((new_h + 31) / 32) * 32;

    let resized = image::imageops::resize(img, new_w, new_h, image::imageops::FilterType::Triangle);

    // BGR order: mean/std from config are for B, G, R channels.
    let mean = [0.485_f32, 0.456, 0.406];
    let std = [0.229_f32, 0.224, 0.225];
    let bgr: [usize; 3] = [2, 1, 0];

    let plane = pad_h as usize * pad_w as usize;
    let mut data = vec![0.0_f32; 3 * plane];
    // Fill padding with normalized-zero (pixel 0 → (0-mean)/std), not raw 0.0.
    for c in 0..3 {
        let fill = -mean[c] / std[c];
        for i in 0..plane {
            data[c * plane + i] = fill;
        }
    }
    for y in 0..new_h as usize {
        for x in 0..new_w as usize {
            let px = resized.get_pixel(x as u32, y as u32);
            for c in 0..3 {
                let idx = c * plane + y * pad_w as usize + x;
                data[idx] = (px[bgr[c]] as f32 / 255.0 - mean[c]) / std[c];
            }
        }
    }

    (data, new_w, new_h, pad_w, pad_h)
}

/// Recognition preprocessing: resize to height 48 keeping aspect ratio,
/// normalize with PaddleOCR rec formula (BGR order), convert to NCHW flat vec.
fn preprocess_rec(img: &image::RgbImage) -> (Vec<f32>, u32, u32) {
    let (w, h) = (img.width(), img.height());
    let target_h = 48u32;
    let new_w = ((w as f32 * target_h as f32 / h as f32).round() as u32).max(1);
    let pad_w = new_w.max(320);

    let resized =
        image::imageops::resize(img, new_w, target_h, image::imageops::FilterType::Triangle);

    // PaddleOCR rec normalization: (pixel/255 - 0.5) / 0.5, BGR order.
    let bgr: [usize; 3] = [2, 1, 0];

    let plane = target_h as usize * pad_w as usize;
    // Rec normalization: (0/255 - 0.5)/0.5 = -1.0 for padding pixels.
    let mut data = vec![-1.0_f32; 3 * plane];
    for y in 0..target_h as usize {
        for x in 0..new_w as usize {
            let px = resized.get_pixel(x as u32, y as u32);
            for c in 0..3 {
                let idx = c * plane + y * pad_w as usize + x;
                data[idx] = (px[bgr[c]] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
    }

    (data, target_h, pad_w)
}

// ------------------------------------------------------------------ postprocessing

/// Crop a bounding box [x1, y1, x2, y2] from the image.
fn crop_box(img: &image::RgbImage, b: &[f32; 4]) -> image::RgbImage {
    let x1 = (b[0] as u32).min(img.width().saturating_sub(1));
    let y1 = (b[1] as u32).min(img.height().saturating_sub(1));
    let x2 = (b[2].ceil() as u32).min(img.width());
    let y2 = (b[3].ceil() as u32).min(img.height());
    let w = x2.saturating_sub(x1).max(1);
    let h = y2.saturating_sub(y1).max(1);
    image::imageops::crop_imm(img, x1, y1, w, h).to_image()
}

/// Simple connected-component bounding box extraction from the binary mask.
fn find_boxes(
    mask: &[bool],
    w: usize,
    h: usize,
    box_thresh: f32,
    score_data: &[f32],
) -> Vec<[f32; 4]> {
    let mut visited = vec![false; h * w];
    let mut boxes = Vec::new();

    for start_y in 0..h {
        for start_x in 0..w {
            let idx = start_y * w + start_x;
            if !mask[idx] || visited[idx] {
                continue;
            }
            let mut stack = vec![(start_x, start_y)];
            let mut min_x = start_x;
            let mut min_y = start_y;
            let mut max_x = start_x;
            let mut max_y = start_y;
            let mut score_sum = 0.0_f32;
            let mut count = 0usize;

            while let Some((cx, cy)) = stack.pop() {
                let ci = cy * w + cx;
                if visited[ci] {
                    continue;
                }
                visited[ci] = true;
                if !mask[ci] {
                    continue;
                }
                min_x = min_x.min(cx);
                min_y = min_y.min(cy);
                max_x = max_x.max(cx);
                max_y = max_y.max(cy);
                score_sum += score_data[ci];
                count += 1;

                if cx > 0 {
                    stack.push((cx - 1, cy));
                }
                if cx + 1 < w {
                    stack.push((cx + 1, cy));
                }
                if cy > 0 {
                    stack.push((cx, cy - 1));
                }
                if cy + 1 < h {
                    stack.push((cx, cy + 1));
                }
            }

            let avg_score = score_sum / count.max(1) as f32;
            let bw = max_x - min_x;
            let bh = max_y - min_y;
            if avg_score >= box_thresh && bw >= 2 && bh >= 2 {
                let expand = ((bw + bh) as f32 * 0.1).max(1.0);
                boxes.push([
                    (min_x as f32 - expand).max(0.0),
                    (min_y as f32 - expand).max(0.0),
                    (max_x as f32 + expand).min(w as f32),
                    (max_y as f32 + expand).min(h as f32),
                ]);
            }
        }
    }
    boxes
}

// ------------------------------------------------------------------ worker

/// Spawn the background OCR thread. Lazily initializes the engine on first task.
pub fn spawn_ocr_worker(
    task_rx: Receiver<OcrTask>,
    result_tx: Sender<OcrResult>,
    wake: impl Fn() + Send + 'static,
) {
    std::thread::Builder::new()
        .name("ocr-worker".into())
        .spawn(move || {
            tracing::info!("OCR worker thread started");
            let mut engine: Option<OcrEngine> = None;

            while let Ok(task) = task_rx.recv() {
                let entry_id = task.entry_id;
                // Lazy init; a failed init is retried with the next task.
                if engine.is_none() {
                    tracing::info!("initializing OCR engine (tract)...");
                    match std::panic::catch_unwind(OcrEngine::new) {
                        Ok(Ok(e)) => {
                            tracing::info!(
                                "OCR engine ready ({} chars in dictionary)",
                                e.keys.len()
                            );
                            engine = Some(e);
                        }
                        Ok(Err(e)) => tracing::error!("OCR engine init failed: {e}"),
                        Err(_) => tracing::error!("OCR engine init panicked"),
                    }
                }
                // None = failed (retried at the next start), Some("") = no text.
                let text = engine.as_mut().and_then(|eng| {
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        eng.recognize(&task.image_path)
                    })) {
                        Ok(Ok(text)) => {
                            let preview: String = text.chars().take(80).collect();
                            tracing::info!(
                                "OCR for {entry_id}: {} chars — \"{preview}\"",
                                text.len()
                            );
                            Some(text)
                        }
                        Ok(Err(e)) => {
                            tracing::warn!("OCR failed for {entry_id}: {e}");
                            None
                        }
                        Err(_) => {
                            tracing::error!("OCR panicked for {entry_id}");
                            None
                        }
                    }
                });
                let _ = result_tx.send(OcrResult { entry_id, text });
                wake();
            }
            tracing::info!("OCR worker thread exiting");
        })
        .ok();
}
