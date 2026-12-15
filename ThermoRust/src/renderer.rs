use crate::sensors::HardwareReading;
use crate::settings::{DockSection, DockSettings, DockSide, DockSize, MetricKind};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain1,
};
use windows::core::{BOOL, Interface, w};
use windows_numerics::Vector2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    Metric(MetricKind),
    AddButton(DockSection),
}

#[derive(Debug, Clone)]
pub struct HitRect {
    pub target: HitTarget,
    pub rect: D2D_RECT_F,
}

pub struct RenderState {
    pub is_light: bool,
    pub is_edit_mode: bool,
    pub hovered: Option<HitTarget>,
    pub pressed: Option<HitTarget>,
    pub dragging_metric: Option<MetricKind>,
    pub drag_cursor: Option<(f32, f32)>,
}

pub struct D2DRenderer {
    hwnd: HWND,
    _d3d_device: ID3D11Device,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    d2d_ctx: ID2D1DeviceContext,
    swap_chain: IDXGISwapChain1,
    dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    dwrite: IDWriteFactory,
    title_fmt: IDWriteTextFormat,
    subtitle_fmt: IDWriteTextFormat,
    icon_fmt: IDWriteTextFormat,
    center_fmt: IDWriteTextFormat,
    right_fmt: IDWriteTextFormat,
    width_px: u32,
    height_px: u32,
    dpi: f32,
}

impl D2DRenderer {
    pub fn new(hwnd: HWND, width_px: u32, height_px: u32, dpi: u32) -> windows::core::Result<Self> {
        unsafe {
            let mut d3d_device: Option<ID3D11Device> = None;
            let levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            )?;
            let d3d_device = d3d_device.unwrap();
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let d2d_ctx = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = adapter.GetParent()?;

            let w = width_px.max(1);
            let h = height_px.max(1);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: BOOL(0),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            let swap_chain = dxgi_factory.CreateSwapChainForComposition(&dxgi_device, &desc, None)?;

            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dcomp_target = dcomp_device.CreateTargetForHwnd(hwnd, true)?;
            let dcomp_visual = dcomp_device.CreateVisual()?;
            dcomp_visual.SetContent(&swap_chain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp_device.Commit()?;

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let title_fmt = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("en-US"),
            )?;
            title_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            title_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            title_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let subtitle_fmt = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                10.0,
                w!("en-US"),
            )?;
            subtitle_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            subtitle_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            subtitle_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let icon_fmt = dwrite.CreateTextFormat(
                w!("Segoe Fluent Icons"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.0,
                w!("en-US"),
            )?;
            icon_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            icon_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            icon_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let center_fmt = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.0,
                w!("en-US"),
            )?;
            center_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            center_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            center_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let right_fmt = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("en-US"),
            )?;
            right_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            right_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            right_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let mut renderer = Self {
                hwnd,
                _d3d_device: d3d_device,
                _d2d_factory: d2d_factory,
                _d2d_device: d2d_device,
                d2d_ctx,
                swap_chain,
                dcomp_device,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                dwrite,
                title_fmt,
                subtitle_fmt,
                icon_fmt,
                center_fmt,
                right_fmt,
                width_px: w,
                height_px: h,
                dpi: dpi.max(96) as f32,
            };
            renderer.bind_target_bitmap()?;
            Ok(renderer)
        }
    }

    pub fn recreate(&mut self) -> windows::core::Result<()> {
        let fresh = Self::new(self.hwnd, self.width_px, self.height_px, self.dpi as u32)?;
        *self = fresh;
        Ok(())
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi: u32) -> windows::core::Result<()> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        self.dpi = dpi.max(96) as f32;

        if w == self.width_px && h == self.height_px {
            unsafe {
                self.d2d_ctx.SetDpi(self.dpi, self.dpi);
            }
            return Ok(());
        }

        self.width_px = w;
        self.height_px = h;
        let res = unsafe {
            self.d2d_ctx.SetTarget(None);
            self.swap_chain.ResizeBuffers(
                0,
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )
        };
        if res.is_err() || self.bind_target_bitmap().is_err() {
            return self.recreate();
        }
        Ok(())
    }

    fn bind_target_bitmap(&mut self) -> windows::core::Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = self.d2d_ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.d2d_ctx.SetTarget(&bitmap);
            self.d2d_ctx.SetDpi(self.dpi, self.dpi);
            Ok(())
        }
    }

    pub fn render(
        &mut self,
        settings: &DockSettings,
        reading: &HardwareReading,
        state: &RenderState,
    ) -> Vec<HitRect> {
        let mut hits = Vec::new();
        let dip_w = self.width_px as f32 * 96.0 / self.dpi;
        let dip_h = self.height_px as f32 * 96.0 / self.dpi;
        let is_vertical = matches!(settings.side, DockSide::Left | DockSide::Right);
        let is_compact = settings.dock_size == DockSize::Compact && !is_vertical;
        let show_subtitles = settings.show_subtitles && !is_compact;

        unsafe {
            let ctx = &self.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

            let (fg, sub_fg, hover_bg, press_bg, zone_bg, zone_border, accent) = if state.is_light {
                (
                    rgba(0.08, 0.08, 0.08, 0.96),
                    rgba(0.28, 0.28, 0.28, 0.78),
                    rgba(0.0, 0.0, 0.0, 0.06),
                    rgba(0.0, 0.0, 0.0, 0.11),
                    rgba(1.0, 1.0, 1.0, 0.45),
                    rgba(0.0, 0.0, 0.0, 0.18),
                    rgba(0.0, 0.40, 0.75, 0.85),
                )
            } else {
                (
                    rgba(1.0, 1.0, 1.0, 0.95),
                    rgba(1.0, 1.0, 1.0, 0.62),
                    rgba(1.0, 1.0, 1.0, 0.08),
                    rgba(1.0, 1.0, 1.0, 0.15),
                    rgba(1.0, 1.0, 1.0, 0.05),
                    rgba(1.0, 1.0, 1.0, 0.16),
                    rgba(0.38, 0.80, 1.0, 0.85),
                )
            };

            let warm = if state.is_light { rgba(0.75, 0.42, 0.0, 0.98) } else { rgba(0.99, 0.88, 0.20, 0.96) };
            let hot = if state.is_light { rgba(0.78, 0.12, 0.16, 0.98) } else { rgba(1.0, 0.56, 0.60, 0.98) };

            if let (
                Ok(fg_brush),
                Ok(sub_brush),
                Ok(hover_brush),
                Ok(press_brush),
                Ok(zone_bg_brush),
                Ok(zone_border_brush),
                Ok(accent_brush),
                Ok(warm_brush),
                Ok(hot_brush),
            ) = (
                ctx.CreateSolidColorBrush(&fg, None),
                ctx.CreateSolidColorBrush(&sub_fg, None),
                ctx.CreateSolidColorBrush(&hover_bg, None),
                ctx.CreateSolidColorBrush(&press_bg, None),
                ctx.CreateSolidColorBrush(&zone_bg, None),
                ctx.CreateSolidColorBrush(&zone_border, None),
                ctx.CreateSolidColorBrush(&accent, None),
                ctx.CreateSolidColorBrush(&warm, None),
                ctx.CreateSolidColorBrush(&hot, None),
            ) {
                let mut items: Vec<PreparedItem> = settings
                    .metrics
                    .iter()
                    .filter(|m| m.visible)
                    .map(|m| self.prepare_item(m.kind, reading, show_subtitles, is_compact, is_vertical, dip_w))
                    .collect();

                let brushes = BrushSet {
                    fg: &fg_brush,
                    sub_fg: &sub_brush,
                    hover_bg: &hover_brush,
                    press_bg: &press_brush,
                    zone_bg: &zone_bg_brush,
                    zone_border: &zone_border_brush,
                    accent: &accent_brush,
                    warm: &warm_brush,
                    hot: &hot_brush,
                };

                if is_vertical {
                    hits = self.layout_and_draw_vertical(settings, &mut items, dip_w, dip_h, state, &brushes);
                } else {
                    hits = self.layout_and_draw_horizontal(settings, &mut items, dip_w, dip_h, is_compact, state, &brushes);
                }

                let border_line_color = if state.is_light {
                    rgba(0.0, 0.0, 0.0, 0.09)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08)
                };
                if let Ok(line_brush) = ctx.CreateSolidColorBrush(&border_line_color, None) {
                    match settings.side {
                        DockSide::Top => ctx.DrawLine(
                            Vector2 { X: 0.0, Y: dip_h - 0.5 },
                            Vector2 { X: dip_w, Y: dip_h - 0.5 },
                            &line_brush,
                            1.0,
                            None,
                        ),
                        DockSide::Bottom => ctx.DrawLine(
                            Vector2 { X: 0.0, Y: 0.5 },
                            Vector2 { X: dip_w, Y: 0.5 },
                            &line_brush,
                            1.0,
                            None,
                        ),
                        DockSide::Left => ctx.DrawLine(
                            Vector2 { X: dip_w - 0.5, Y: 0.0 },
                            Vector2 { X: dip_w - 0.5, Y: dip_h },
                            &line_brush,
                            1.0,
                            None,
                        ),
                        DockSide::Right => ctx.DrawLine(
                            Vector2 { X: 0.5, Y: 0.0 },
                            Vector2 { X: 0.5, Y: dip_h },
                            &line_brush,
                            1.0,
                            None,
                        ),
                    }
                }
            }

            let end_ok = ctx.EndDraw(None, None).is_ok();
            let pres_ok = self.swap_chain.Present(1, DXGI_PRESENT(0)).is_ok();
            let comp_ok = self.dcomp_device.Commit().is_ok();
            if !end_ok || !pres_ok || !comp_ok {
                let _ = self.recreate();
            }
        }

        hits
    }

    /// Renders the sleek interactive Acrylic Details Flyout popup card; returns the optional "Enable Helper" button rect.
    pub fn render_flyout(
        &mut self,
        reading: &HardwareReading,
        is_light: bool,
        btn_hovered: bool,
    ) -> Option<D2D_RECT_F> {
        let mut enable_rect = None;
        let dip_w = self.width_px as f32 * 96.0 / self.dpi;
        let dip_h = self.height_px as f32 * 96.0 / self.dpi;

        unsafe {
            let ctx = &self.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

            let (fg, sub_fg, border, pill_bg, badge_ok, badge_warn) = if is_light {
                (
                    rgba(0.08, 0.08, 0.08, 0.96),
                    rgba(0.32, 0.32, 0.32, 0.80),
                    rgba(0.0, 0.0, 0.0, 0.14),
                    if btn_hovered { rgba(0.0, 0.40, 0.75, 0.18) } else { rgba(0.0, 0.0, 0.0, 0.06) },
                    rgba(0.06, 0.52, 0.24, 0.95),
                    rgba(0.75, 0.42, 0.0, 0.95),
                )
            } else {
                (
                    rgba(1.0, 1.0, 1.0, 0.96),
                    rgba(1.0, 1.0, 1.0, 0.65),
                    rgba(1.0, 1.0, 1.0, 0.14),
                    if btn_hovered { rgba(0.38, 0.80, 1.0, 0.22) } else { rgba(1.0, 1.0, 1.0, 0.09) },
                    rgba(0.42, 0.86, 0.54, 0.95),
                    rgba(0.99, 0.78, 0.25, 0.95),
                )
            };

            if let (Ok(fg_b), Ok(sub_b), Ok(border_b), Ok(pill_b), Ok(ok_b), Ok(warn_b)) = (
                ctx.CreateSolidColorBrush(&fg, None),
                ctx.CreateSolidColorBrush(&sub_fg, None),
                ctx.CreateSolidColorBrush(&border, None),
                ctx.CreateSolidColorBrush(&pill_bg, None),
                ctx.CreateSolidColorBrush(&badge_ok, None),
                ctx.CreateSolidColorBrush(&badge_warn, None),
            ) {
                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: 0.5, top: 0.5, right: dip_w - 0.5, bottom: dip_h - 0.5 },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                ctx.DrawRoundedRectangle(&outer, &border_b, 1.0, None);

                let pad = 14.0;
                draw_str(ctx, &self.title_fmt, "Thermo · Hardware Telemetry", pad, 10.0, dip_w - pad, 30.0, &fg_b);
                let status_str = if reading.helper_connected { "Helper Active" } else { "Helper Offline" };
                let status_brush = if reading.helper_connected { &ok_b } else { &warn_b };
                draw_str(ctx, &self.right_fmt, status_str, pad, 10.0, dip_w - pad, 30.0, status_brush);

                ctx.DrawLine(
                    Vector2 { X: pad, Y: 36.0 },
                    Vector2 { X: dip_w - pad, Y: 36.0 },
                    &border_b,
                    1.0,
                    None,
                );

                let rows = [
                    ("CPU Core Temp", reading.fmt_cpu_package()),
                    ("CPU Avg Temp", reading.fmt_cpu_avg()),
                    ("CPU Clock", reading.fmt_cpu_clock()),
                    ("CPU Fan Speed", reading.fmt_cpu_fan()),
                    ("GPU Core Temp", reading.fmt_gpu_core()),
                    ("GPU Core Clock", reading.fmt_gpu_clock()),
                    ("GPU Fan Speed", reading.fmt_gpu_fan()),
                    ("CPU Load", reading.fmt_cpu_usage()),
                    ("GPU Load", reading.fmt_gpu_usage()),
                    ("Memory (RAM)", reading.fmt_mem_detailed()),
                    ("Memory (VRAM)", reading.fmt_vram_detailed()),
                    ("Net Download", reading.fmt_net_down()),
                    ("Net Upload", reading.fmt_net_up()),
                    ("Max Down (15m)", reading.fmt_net_down_max()),
                    ("Max Up (15m)", reading.fmt_net_up_max()),
                ];

                let mut y = 44.0;
                for (label, val) in rows {
                    draw_str(ctx, &self.subtitle_fmt, label, pad, y, dip_w * 0.55, y + 18.0, &sub_b);
                    draw_str(ctx, &self.right_fmt, &val, dip_w * 0.45, y, dip_w - pad, y + 18.0, &fg_b);
                    y += 20.0;
                }

                if !reading.helper_connected {
                    let br = D2D_RECT_F { left: pad, top: y + 6.0, right: dip_w - pad, bottom: y + 34.0 };
                    let rr = D2D1_ROUNDED_RECT { rect: br, radiusX: 5.0, radiusY: 5.0 };
                    ctx.FillRoundedRectangle(&rr, &pill_b);
                    ctx.DrawRoundedRectangle(&rr, &border_b, 1.0, None);
                    draw_str(ctx, &self.center_fmt, "Enable Elevated CPU / Fan Helper", br.left, br.top, br.right, br.bottom, &fg_b);
                    enable_rect = Some(br);
                }
            }

            let end_ok = ctx.EndDraw(None, None).is_ok();
            let pres_ok = self.swap_chain.Present(1, DXGI_PRESENT(0)).is_ok();
            let comp_ok = self.dcomp_device.Commit().is_ok();
            if !end_ok || !pres_ok || !comp_ok {
                let _ = self.recreate();
            }
        }

        enable_rect
    }

    fn prepare_item(
        &self,
        kind: MetricKind,
        reading: &HardwareReading,
        show_subtitles: bool,
        is_compact: bool,
        is_vertical: bool,
        dip_w: f32,
    ) -> PreparedItem {
        let (title, subtitle, temp_val) = match kind {
            MetricKind::CpuCore => (
                format!("CPU Core: {}", reading.fmt_cpu_package()),
                reading.fmt_cpu_core_subtitle(),
                reading.cpu_package,
            ),
            MetricKind::CpuAvg => (
                format!("CPU Avg: {}", reading.fmt_cpu_avg()),
                reading.fmt_cpu_avg_subtitle(),
                reading.cpu_average,
            ),
            MetricKind::GpuCore => (
                format!("GPU Core: {}", reading.fmt_gpu_core()),
                reading.fmt_gpu_core_subtitle(),
                reading.gpu_core,
            ),
            MetricKind::CpuUsage => (
                format!("CPU Usage: {}", reading.fmt_cpu_usage()),
                reading.fmt_cpu_usage_subtitle(),
                None,
            ),
            MetricKind::GpuUsage => (
                format!("GPU Usage: {}", reading.fmt_gpu_usage()),
                reading.fmt_gpu_usage_subtitle(),
                None,
            ),
            MetricKind::Memory => (
                format!("RAM: {}", reading.fmt_mem_dock()),
                reading.fmt_mem_subtitle(),
                None,
            ),
            MetricKind::Download => (
                format!("Down: {}", reading.fmt_net_down()),
                format!("Max: {}", reading.fmt_net_down_max()),
                None,
            ),
            MetricKind::Upload => (
                format!("Up: {}", reading.fmt_net_up()),
                format!("Max: {}", reading.fmt_net_up_max()),
                None,
            ),
            MetricKind::Unknown => (String::new(), String::new(), None),
        };

        let pad_x = if is_compact { 6.0 } else { 8.0 };
        let icon_w = if is_compact { 14.0 } else { 18.0 };
        let gap = if is_compact { 4.0 } else { 6.0 };

        let title_layout = create_layout(&self.dwrite, &title, &self.title_fmt);
        let subtitle_layout = if show_subtitles {
            create_layout(&self.dwrite, &subtitle, &self.subtitle_fmt)
        } else {
            None
        };

        let title_w = title_layout.as_ref().map_or(48.0, measure_width);
        let sub_w = subtitle_layout.as_ref().map_or(0.0, measure_width);
        let text_w = title_w.max(sub_w);

        let width = if is_vertical {
            (dip_w - 8.0).max(40.0)
        } else {
            (pad_x * 2.0 + icon_w + gap + text_w).ceil()
        };

        let height = if is_vertical {
            if show_subtitles { 38.0 } else { 26.0 }
        } else if is_compact {
            22.0
        } else {
            34.0
        };

        let temp_severity = match temp_val {
            Some(t) if t >= 92.0 => TempSeverity::Hot,
            Some(t) if t >= 80.0 => TempSeverity::Warm,
            _ => TempSeverity::Normal,
        };

        PreparedItem {
            kind,
            glyph: kind.glyph(),
            title_layout,
            subtitle_layout,
            width,
            height,
            pad_x,
            icon_w,
            gap,
            temp_severity,
        }
    }

    fn layout_and_draw_horizontal(
        &self,
        settings: &DockSettings,
        items: &mut [PreparedItem],
        dip_w: f32,
        dip_h: f32,
        is_compact: bool,
        state: &RenderState,
        b: &BrushSet<'_>,
    ) -> Vec<HitRect> {
        let mut hits = Vec::new();
        let outer_margin = if is_compact { 4.0 } else { 8.0 };
        let item_gap = 2.0;
        let btn_w = if state.is_edit_mode { 26.0 } else { 0.0 };
        let btn_h = if is_compact { 20.0 } else { 26.0 };

        let mut start_idxs = Vec::new();
        let mut center_idxs = Vec::new();
        let mut end_idxs = Vec::new();
        let mut free_idxs = Vec::new();

        for (i, item) in items.iter().enumerate() {
            if let Some(m) = settings.metrics.iter().find(|p| p.kind == item.kind) {
                match m.section {
                    DockSection::Start => start_idxs.push((i, m.order)),
                    DockSection::Center => center_idxs.push((i, m.order)),
                    DockSection::End => end_idxs.push((i, m.order)),
                    DockSection::Free => free_idxs.push((i, m.order, m.free_position_ratio as f32)),
                }
            }
        }
        start_idxs.sort_by_key(|x| x.1);
        center_idxs.sort_by_key(|x| x.1);
        end_idxs.sort_by_key(|x| x.1);
        free_idxs.sort_by_key(|x| x.1);

        let start_items_w: f32 = start_idxs.iter().map(|(i, _)| items[*i].width).sum::<f32>()
            + (start_idxs.len().saturating_sub(1) as f32 * item_gap);
        let end_items_w: f32 = end_idxs.iter().map(|(i, _)| items[*i].width).sum::<f32>()
            + (end_idxs.len().saturating_sub(1) as f32 * item_gap);
        let center_items_w: f32 = center_idxs.iter().map(|(i, _)| items[*i].width).sum::<f32>()
            + (center_idxs.len().saturating_sub(1) as f32 * item_gap);

        let start_zone_w = start_items_w + if state.is_edit_mode { btn_w + 8.0 } else { 0.0 };
        let end_zone_w = end_items_w + if state.is_edit_mode { btn_w + 8.0 } else { 0.0 };
        let center_zone_w = center_items_w + if state.is_edit_mode { btn_w + 10.0 } else { 0.0 };

        let start_x0 = outer_margin;
        let end_x0 = (dip_w - outer_margin - end_zone_w).max(outer_margin);
        let center_x0 = ((dip_w - center_zone_w) * 0.5).clamp(start_x0, dip_w - outer_margin - center_zone_w);

        if state.is_edit_mode {
            let zy0 = 2.0;
            let zy1 = dip_h - 2.0;
            self.draw_zone_box(start_x0, zy0, start_x0 + start_zone_w.max(30.0), zy1, b.zone_bg, b.zone_border);
            self.draw_zone_box(center_x0, zy0, center_x0 + center_zone_w.max(36.0), zy1, b.zone_bg, b.zone_border);
            self.draw_zone_box(end_x0, zy0, end_x0 + end_zone_w.max(30.0), zy1, b.zone_bg, b.zone_border);
        }

        let mut x = start_x0 + if state.is_edit_mode { 2.0 } else { 0.0 };
        for (idx, _) in &start_idxs {
            let item = &items[*idx];
            let y = (dip_h - item.height) * 0.5;
            let r = D2D_RECT_F { left: x, top: y, right: x + item.width, bottom: y + item.height };
            self.draw_item(item, r, state, b);
            hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            x += item.width + item_gap;
        }
        if state.is_edit_mode {
            let y = (dip_h - btn_h) * 0.5;
            let r = D2D_RECT_F { left: x + 2.0, top: y, right: x + 2.0 + btn_w, bottom: y + btn_h };
            self.draw_add_button(DockSection::Start, r, state, b);
            hits.push(HitRect { target: HitTarget::AddButton(DockSection::Start), rect: r });
        }

        let mut cx = center_x0 + if state.is_edit_mode { 4.0 } else { 0.0 };
        for (idx, _) in &center_idxs {
            let item = &items[*idx];
            let y = (dip_h - item.height) * 0.5;
            let r = D2D_RECT_F { left: cx, top: y, right: cx + item.width, bottom: y + item.height };
            self.draw_item(item, r, state, b);
            hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            cx += item.width + item_gap;
        }
        if state.is_edit_mode {
            let y = (dip_h - btn_h) * 0.5;
            let r = D2D_RECT_F { left: cx + 2.0, top: y, right: cx + 2.0 + btn_w, bottom: y + btn_h };
            self.draw_add_button(DockSection::Center, r, state, b);
            hits.push(HitRect { target: HitTarget::AddButton(DockSection::Center), rect: r });
        }

        let mut ex = end_x0 + if state.is_edit_mode { 2.0 } else { 0.0 };
        if state.is_edit_mode {
            let y = (dip_h - btn_h) * 0.5;
            let r = D2D_RECT_F { left: ex, top: y, right: ex + btn_w, bottom: y + btn_h };
            self.draw_add_button(DockSection::End, r, state, b);
            hits.push(HitRect { target: HitTarget::AddButton(DockSection::End), rect: r });
            ex += btn_w + 4.0;
        }
        for (idx, _) in &end_idxs {
            let item = &items[*idx];
            let y = (dip_h - item.height) * 0.5;
            let r = D2D_RECT_F { left: ex, top: y, right: ex + item.width, bottom: y + item.height };
            self.draw_item(item, r, state, b);
            hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            ex += item.width + item_gap;
        }

        if !free_idxs.is_empty() {
            let min_b = if start_zone_w > 0.0 { start_x0 + start_zone_w + 4.0 } else { outer_margin };
            let max_b = if end_zone_w > 0.0 { end_x0 - 4.0 } else { dip_w - outer_margin };
            let free_avail = (dip_w - outer_margin * 2.0).max(1.0);
            let mut entries: Vec<(usize, f32, f32, i32)> = free_idxs
                .iter()
                .map(|&(idx, ord, ratio)| {
                    let w = items[idx].width;
                    let desired = outer_margin + (free_avail - w).max(0.0) * ratio.clamp(0.0, 1.0);
                    (idx, desired, w, ord)
                })
                .collect();
            entries.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.3.cmp(&b.3)));

            let mut positions = vec![0.0f32; entries.len()];
            resolve_range(&entries, min_b, max_b.max(min_b + 1.0), item_gap, &mut positions);
            for (k, &(idx, _, _, _)) in entries.iter().enumerate() {
                let item = &items[idx];
                let y = (dip_h - item.height) * 0.5;
                let r = D2D_RECT_F {
                    left: positions[k],
                    top: y,
                    right: positions[k] + item.width,
                    bottom: y + item.height,
                };
                self.draw_item(item, r, state, b);
                hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            }
        }

        if let (Some(kind), Some((drag_x, drag_y))) = (state.dragging_metric, state.drag_cursor) {
            if let Some(item) = items.iter().find(|it| it.kind == kind) {
                let r = D2D_RECT_F {
                    left: (drag_x - item.width * 0.5).clamp(0.0, (dip_w - item.width).max(0.0)),
                    top: (drag_y - item.height * 0.5).clamp(0.0, (dip_h - item.height).max(0.0)),
                    right: (drag_x + item.width * 0.5).clamp(item.width, dip_w),
                    bottom: (drag_y + item.height * 0.5).clamp(item.height, dip_h),
                };
                self.draw_item(item, r, state, b);
                unsafe {
                    self.d2d_ctx.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: r, radiusX: 4.0, radiusY: 4.0 },
                        b.accent,
                        1.2,
                        None,
                    );
                }
            }
        }

        hits
    }

    fn layout_and_draw_vertical(
        &self,
        settings: &DockSettings,
        items: &mut [PreparedItem],
        dip_w: f32,
        dip_h: f32,
        state: &RenderState,
        b: &BrushSet<'_>,
    ) -> Vec<HitRect> {
        let mut hits = Vec::new();
        let outer_margin = 6.0;
        let item_gap = 4.0;
        let btn_h = if state.is_edit_mode { 24.0 } else { 0.0 };

        let mut start_idxs = Vec::new();
        let mut center_idxs = Vec::new();
        let mut end_idxs = Vec::new();
        let mut free_idxs = Vec::new();

        for (i, item) in items.iter().enumerate() {
            if let Some(m) = settings.metrics.iter().find(|p| p.kind == item.kind) {
                match m.section {
                    DockSection::Start => start_idxs.push((i, m.order)),
                    DockSection::Center => center_idxs.push((i, m.order)),
                    DockSection::End => end_idxs.push((i, m.order)),
                    DockSection::Free => free_idxs.push((i, m.order, m.free_position_ratio as f32)),
                }
            }
        }
        start_idxs.sort_by_key(|x| x.1);
        center_idxs.sort_by_key(|x| x.1);
        end_idxs.sort_by_key(|x| x.1);
        free_idxs.sort_by_key(|x| x.1);

        let sum_h = |idxs: &[(usize, i32)]| -> f32 {
            idxs.iter().map(|(i, _)| items[*i].height).sum::<f32>()
                + (idxs.len().saturating_sub(1) as f32 * item_gap)
        };

        let start_zone_h = sum_h(&start_idxs) + if state.is_edit_mode { btn_h + 6.0 } else { 0.0 };
        let end_zone_h = sum_h(&end_idxs) + if state.is_edit_mode { btn_h + 6.0 } else { 0.0 };
        let center_zone_h = sum_h(&center_idxs) + if state.is_edit_mode { btn_h + 8.0 } else { 0.0 };

        let start_y0 = outer_margin;
        let end_y0 = (dip_h - outer_margin - end_zone_h).max(outer_margin);
        let center_y0 = ((dip_h - center_zone_h) * 0.5).clamp(start_y0, dip_h - outer_margin - center_zone_h);

        if state.is_edit_mode {
            self.draw_zone_box(2.0, start_y0, dip_w - 2.0, start_y0 + start_zone_h.max(28.0), b.zone_bg, b.zone_border);
            self.draw_zone_box(2.0, center_y0, dip_w - 2.0, center_y0 + center_zone_h.max(30.0), b.zone_bg, b.zone_border);
            self.draw_zone_box(2.0, end_y0, dip_w - 2.0, end_y0 + end_zone_h.max(28.0), b.zone_bg, b.zone_border);
        }

        let mut y = start_y0 + 2.0;
        for (idx, _) in &start_idxs {
            let item = &items[*idx];
            let r = D2D_RECT_F { left: 4.0, top: y, right: dip_w - 4.0, bottom: y + item.height };
            self.draw_item(item, r, state, b);
            hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            y += item.height + item_gap;
        }
        if state.is_edit_mode {
            let r = D2D_RECT_F { left: 4.0, top: y, right: dip_w - 4.0, bottom: y + btn_h };
            self.draw_add_button(DockSection::Start, r, state, b);
            hits.push(HitRect { target: HitTarget::AddButton(DockSection::Start), rect: r });
        }

        let mut cy = center_y0 + 2.0;
        for (idx, _) in &center_idxs {
            let item = &items[*idx];
            let r = D2D_RECT_F { left: 4.0, top: cy, right: dip_w - 4.0, bottom: cy + item.height };
            self.draw_item(item, r, state, b);
            hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            cy += item.height + item_gap;
        }
        if state.is_edit_mode {
            let r = D2D_RECT_F { left: 4.0, top: cy, right: dip_w - 4.0, bottom: cy + btn_h };
            self.draw_add_button(DockSection::Center, r, state, b);
            hits.push(HitRect { target: HitTarget::AddButton(DockSection::Center), rect: r });
        }

        let mut ey = end_y0 + 2.0;
        if state.is_edit_mode {
            let r = D2D_RECT_F { left: 4.0, top: ey, right: dip_w - 4.0, bottom: ey + btn_h };
            self.draw_add_button(DockSection::End, r, state, b);
            hits.push(HitRect { target: HitTarget::AddButton(DockSection::End), rect: r });
            ey += btn_h + 4.0;
        }
        for (idx, _) in &end_idxs {
            let item = &items[*idx];
            let r = D2D_RECT_F { left: 4.0, top: ey, right: dip_w - 4.0, bottom: ey + item.height };
            self.draw_item(item, r, state, b);
            hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            ey += item.height + item_gap;
        }

        if !free_idxs.is_empty() {
            let min_b = if start_zone_h > 0.0 { start_y0 + start_zone_h + 4.0 } else { outer_margin };
            let max_b = if end_zone_h > 0.0 { end_y0 - 4.0 } else { dip_h - outer_margin };
            let free_avail = (dip_h - outer_margin * 2.0).max(1.0);
            let mut entries: Vec<(usize, f32, f32, i32)> = free_idxs
                .iter()
                .map(|&(idx, ord, ratio)| {
                    let h = items[idx].height;
                    let desired = outer_margin + (free_avail - h).max(0.0) * ratio.clamp(0.0, 1.0);
                    (idx, desired, h, ord)
                })
                .collect();
            entries.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.3.cmp(&b.3)));

            let mut positions = vec![0.0f32; entries.len()];
            resolve_range(&entries, min_b, max_b.max(min_b + 1.0), item_gap, &mut positions);
            for (k, &(idx, _, _, _)) in entries.iter().enumerate() {
                let item = &items[idx];
                let r = D2D_RECT_F {
                    left: 4.0,
                    top: positions[k],
                    right: dip_w - 4.0,
                    bottom: positions[k] + item.height,
                };
                self.draw_item(item, r, state, b);
                hits.push(HitRect { target: HitTarget::Metric(item.kind), rect: r });
            }
        }

        if let (Some(kind), Some((drag_x, drag_y))) = (state.dragging_metric, state.drag_cursor) {
            if let Some(item) = items.iter().find(|it| it.kind == kind) {
                let r = D2D_RECT_F {
                    left: (drag_x - item.width * 0.5).clamp(0.0, (dip_w - item.width).max(0.0)),
                    top: (drag_y - item.height * 0.5).clamp(0.0, (dip_h - item.height).max(0.0)),
                    right: (drag_x + item.width * 0.5).clamp(item.width, dip_w),
                    bottom: (drag_y + item.height * 0.5).clamp(item.height, dip_h),
                };
                self.draw_item(item, r, state, b);
                unsafe {
                    self.d2d_ctx.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: r, radiusX: 4.0, radiusY: 4.0 },
                        b.accent,
                        1.2,
                        None,
                    );
                }
            }
        }

        hits
    }

    fn draw_zone_box(
        &self,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        bg: &ID2D1SolidColorBrush,
        border: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left, top, right, bottom },
                radiusX: 4.0,
                radiusY: 4.0,
            };
            self.d2d_ctx.FillRoundedRectangle(&rr, bg);
            self.d2d_ctx.DrawRoundedRectangle(&rr, border, 1.0, None);
        }
    }

    fn draw_add_button(
        &self,
        section: DockSection,
        rect: D2D_RECT_F,
        state: &RenderState,
        b: &BrushSet<'_>,
    ) {
        unsafe {
            let target = HitTarget::AddButton(section);
            let rr = D2D1_ROUNDED_RECT { rect, radiusX: 4.0, radiusY: 4.0 };
            let drag_over = state.dragging_metric.is_some()
                && state.drag_cursor.is_some_and(|(cx, cy)| {
                    cx >= rect.left && cx <= rect.right && cy >= rect.top && cy <= rect.bottom
                });

            if drag_over {
                self.d2d_ctx.FillRoundedRectangle(&rr, b.press_bg);
                self.d2d_ctx.DrawRoundedRectangle(&rr, b.accent, 1.5, None);
            } else if state.pressed == Some(target) {
                self.d2d_ctx.FillRoundedRectangle(&rr, b.press_bg);
            } else if state.hovered == Some(target) {
                self.d2d_ctx.FillRoundedRectangle(&rr, b.hover_bg);
            }
            self.d2d_ctx.DrawText(
                &"+".encode_utf16().collect::<Vec<u16>>(),
                &self.center_fmt,
                &rect,
                if drag_over { b.accent } else { b.fg },
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn draw_item(&self, item: &PreparedItem, rect: D2D_RECT_F, state: &RenderState, b: &BrushSet<'_>) {
        unsafe {
            let target = HitTarget::Metric(item.kind);
            let rr = D2D1_ROUNDED_RECT { rect, radiusX: 4.0, radiusY: 4.0 };
            if state.pressed == Some(target) {
                self.d2d_ctx.FillRoundedRectangle(&rr, b.press_bg);
            } else if state.hovered == Some(target) {
                self.d2d_ctx.FillRoundedRectangle(&rr, b.hover_bg);
            }

            let fg_brush = match item.temp_severity {
                TempSeverity::Normal => b.fg,
                TempSeverity::Warm => b.warm,
                TempSeverity::Hot => b.hot,
            };

            let icon_rect = D2D_RECT_F {
                left: rect.left + item.pad_x,
                top: rect.top,
                right: rect.left + item.pad_x + item.icon_w,
                bottom: rect.bottom,
            };
            let glyph_u16: Vec<u16> = item.glyph.encode_utf16().collect();
            self.d2d_ctx.DrawText(
                &glyph_u16,
                &self.icon_fmt,
                &icon_rect,
                fg_brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            let text_x = icon_rect.right + item.gap;
            if let Some(ref sub_layout) = item.subtitle_layout {
                if let Some(ref title_layout) = item.title_layout {
                    let mid_y = (rect.top + rect.bottom) * 0.5;
                    self.d2d_ctx.DrawTextLayout(
                        Vector2 { X: text_x, Y: mid_y - 14.0 },
                        title_layout,
                        fg_brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                    self.d2d_ctx.DrawTextLayout(
                        Vector2 { X: text_x, Y: mid_y + 1.0 },
                        sub_layout,
                        b.sub_fg,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            } else if let Some(ref title_layout) = item.title_layout {
                let h = measure_height(title_layout);
                let y = (rect.top + rect.bottom - h) * 0.5;
                self.d2d_ctx.DrawTextLayout(
                    Vector2 { X: text_x, Y: y },
                    title_layout,
                    fg_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
    }
}

struct BrushSet<'a> {
    fg: &'a ID2D1SolidColorBrush,
    sub_fg: &'a ID2D1SolidColorBrush,
    hover_bg: &'a ID2D1SolidColorBrush,
    press_bg: &'a ID2D1SolidColorBrush,
    zone_bg: &'a ID2D1SolidColorBrush,
    zone_border: &'a ID2D1SolidColorBrush,
    accent: &'a ID2D1SolidColorBrush,
    warm: &'a ID2D1SolidColorBrush,
    hot: &'a ID2D1SolidColorBrush,
}

#[derive(Clone, Copy)]
enum TempSeverity {
    Normal,
    Warm,
    Hot,
}

struct PreparedItem {
    kind: MetricKind,
    glyph: &'static str,
    title_layout: Option<IDWriteTextLayout>,
    subtitle_layout: Option<IDWriteTextLayout>,
    width: f32,
    height: f32,
    pad_x: f32,
    icon_w: f32,
    gap: f32,
    temp_severity: TempSeverity,
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

unsafe fn draw_str(
    ctx: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let rect = D2D_RECT_F { left, top, right, bottom };
    unsafe {
        ctx.DrawText(
            &utf16,
            fmt,
            &rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

fn create_layout(dwrite: &IDWriteFactory, text: &str, fmt: &IDWriteTextFormat) -> Option<IDWriteTextLayout> {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    unsafe { dwrite.CreateTextLayout(&utf16, fmt, 400.0, 20.0).ok() }
}

fn measure_width(layout: &IDWriteTextLayout) -> f32 {
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            metrics.widthIncludingTrailingWhitespace.ceil()
        } else {
            48.0
        }
    }
}

fn measure_height(layout: &IDWriteTextLayout) -> f32 {
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            metrics.height
        } else {
            14.0
        }
    }
}

fn resolve_range(
    items: &[(usize, f32, f32, i32)],
    min_bound: f32,
    max_bound: f32,
    gap: f32,
    positions: &mut [f32],
) {
    for i in 0..items.len() {
        let mut pos = items[i].1.clamp(min_bound, (max_bound - items[i].2).max(min_bound));
        if i > 0 {
            let prev_end = positions[i - 1] + items[i - 1].2 + gap;
            if pos < prev_end {
                pos = prev_end;
            }
        }
        positions[i] = pos;
    }

    for i in (0..items.len()).rev() {
        let limit = if i == items.len() - 1 {
            (max_bound - items[i].2).max(min_bound)
        } else {
            positions[i + 1] - items[i].2 - gap
        };
        if positions[i] > limit {
            positions[i] = limit.max(min_bound);
        }
    }
}
