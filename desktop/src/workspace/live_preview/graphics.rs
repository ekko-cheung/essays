use document_graphics::{RasterOptions, mermaid, worker};
use gpui_kit::{
    App, Asset, Bounds, Hsla, Pixels, RenderImage, SharedString, Window, base::input::RopeExt,
    component::input::TextareaState, point, px, size,
};
use image::{Frame, RgbaImage};
use std::{
    ops::Range,
    sync::{Arc, OnceLock, atomic::AtomicBool},
    time::Duration,
};

const WORKER_ARGUMENT: &str = "--markdown-diagram-worker";
const RASTER_SCALE: f32 = 2.;

pub(super) fn worker_main() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(WORKER_ARGUMENT)) {
        return false;
    }
    if let Err(error) = worker::worker_main() {
        eprintln!("{error}");
        std::process::exit(1);
    }
    true
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum GraphicKind {
    Math,
    Mermaid,
}

impl GraphicKind {
    pub(super) fn accepts(self, source: &str) -> bool {
        match self {
            Self::Math => !source.trim().is_empty() && source.len() <= 4096,
            Self::Mermaid => mermaid::admissible(source),
        }
    }
}

#[derive(Hash, PartialEq, Eq)]
pub(super) struct MarkdownGraphic {
    pub(super) kind: GraphicKind,
    pub(super) markup: SharedString,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) struct GraphicTheme {
    light: bool,
    foreground: [u8; 3],
}

impl GraphicTheme {
    pub(super) fn new(light: bool, foreground: Hsla) -> Self {
        let rgb = foreground.to_rgb();
        Self {
            light,
            foreground: [rgb.r, rgb.g, rgb.b].map(|component| (255. * component).round() as u8),
        }
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) struct GraphicRequest {
    graphic: Arc<MarkdownGraphic>,
    theme: GraphicTheme,
}

impl GraphicRequest {
    pub(super) fn new(graphic: Arc<MarkdownGraphic>, theme: GraphicTheme) -> Self {
        Self { graphic, theme }
    }

    fn render(&self) -> Option<Arc<RenderImage>> {
        let source = &self.graphic.markup;
        let (width, height, mut rgba) = match self.graphic.kind {
            GraphicKind::Math => {
                let raster = render_math(source, self.theme.foreground)?;
                (raster.width, raster.height, raster.rgba)
            }
            GraphicKind::Mermaid => {
                let raster = render_mermaid(source, self.theme.light)?;
                (raster.width, raster.height, raster.rgba)
            }
        };
        // GPUI expects the frame bytes in BGRA order.
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let frame = Frame::new(RgbaImage::from_raw(width, height, rgba)?);
        Some(Arc::new(RenderImage::new([frame])))
    }
}

fn render_math(source: &str, [r, g, b]: [u8; 3]) -> Option<katex_native::raster::Raster> {
    use katex_native::{Color, katex, layout_with, raster};
    static CONTEXT: OnceLock<katex::KatexContext> = OnceLock::new();
    let settings = katex::Settings::builder()
        .display_mode(true)
        .max_size(12.)
        .build();
    let layout = layout_with(
        CONTEXT.get_or_init(katex::KatexContext::default),
        source,
        &settings,
    )
    .ok()?;
    let em = 16. * f64::from(RASTER_SCALE);
    let rate = em
        .min(1600. / layout.width)
        .min(400. / (layout.height + layout.depth));
    if rate < 1. || !rate.is_finite() {
        return None;
    }
    raster::rasterize(&layout, rate, Color { r, g, b, a: 255 })
}

fn render_mermaid(source: &str, light: bool) -> Option<document_graphics::Raster> {
    let executable = std::env::current_exe().ok()?;
    let mut worker = worker::Worker::spawn(&executable, WORKER_ARGUMENT).ok()?;
    let options = RasterOptions {
        bounds: (1600, 800),
        scale: f64::from(RASTER_SCALE),
    };
    worker
        .render_with_background(
            source,
            light,
            mermaid::Background::Transparent,
            options,
            Duration::from_secs(2),
            &AtomicBool::new(false),
        )
        .ok()
        .flatten()
}

pub(super) struct GraphicAsset;

impl Asset for GraphicAsset {
    type Source = GraphicRequest;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        source: Self::Source,
        _: &mut App,
    ) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        async move { source.render() }
    }
}

pub(in crate::workspace) struct GraphicPlacement {
    pub(super) source: Range<usize>,
    pub(super) request: GraphicRequest,
}

impl GraphicPlacement {
    pub(in crate::workspace) fn start(&self) -> usize {
        self.source.start
    }

    pub(in crate::workspace) fn end(&self) -> usize {
        self.source.end
    }

    pub(in crate::workspace) fn image(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        window
            .use_asset::<GraphicAsset>(&self.request, cx)
            .flatten()
    }

    pub(super) fn paint(
        &self,
        editor: &TextareaState,
        visible: &Range<usize>,
        input: Bounds<Pixels>,
        image: Arc<RenderImage>,
        window: &mut Window,
    ) {
        let text = editor.text();
        let first = text.offset_to_point(self.source.start).row;
        let last = text.offset_to_point(self.source.end.saturating_sub(1)).row;
        let anchor = first.max(visible.start);
        if anchor > last {
            return;
        }
        let start = text.line_start_offset(anchor);
        let Some(row) = editor.range_to_bounds(&(start..start)) else {
            return;
        };
        let line_height = row.size.height;
        let top = row.top() - line_height * (anchor - first) as f32;
        let height = line_height * (last - first + 1) as f32;
        let width = input.size.width;
        let image_size = image.size(0);
        let image_w = image_size.width.0 as f32;
        let image_h = image_size.height.0 as f32;
        if image_w <= 0. || image_h <= 0. || width <= px(0.) || height <= px(0.) {
            return;
        }
        let scale = (f32::from(width) / image_w)
            .min(f32::from(height) / image_h)
            .min(1. / RASTER_SCALE);
        let size = size(px(image_w * scale), px(image_h * scale));
        let bounds = Bounds::new(
            point(
                input.left() + (width - size.width) / 2.,
                top + (height - size.height) / 2.,
            ),
            size,
        );
        let _ = window.paint_image(bounds, bounds, Default::default(), image, 0, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_a_display_formula() {
        let raster = render_math(r"\frac{a}{b}", [220, 230, 240]).unwrap();
        assert!(raster.width > 0 && raster.height > 0);
        assert!(raster.rgba.chunks_exact(4).any(|pixel| pixel[3] > 200));
    }

    #[test]
    fn invalid_formula_falls_back_to_source() {
        assert!(render_math(r"\frac{a}", [12, 13, 14]).is_none());
    }
}
