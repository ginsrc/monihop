// One explicitly authorized HWND in, one application-owned HWND out. The UI
// thread owns all graphics resources. WGC worker callbacks only signal flags.
use std::ffi::c_void;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{DXGI_STATUS_OCCLUDED, HMODULE, HWND, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize,
        },
        UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetClientRect, GetWindowThreadProcessId, IsIconic, IsWindow,
            IsWindowVisible,
        },
    },
    core::{Error, HRESULT, IInspectable, Interface, Result as WinResult, factory},
};

fn error(code: u32) -> Error {
    Error::from_hresult(HRESULT(code as i32))
}

fn reason(e: Error) -> String {
    let code = e.code().0 as u32;
    let hint = match code {
        0x80070578 => "原窗口已关闭、隐藏或最小化，请重新选择",
        0x8007000d => "窗口尺寸或画面格式已改变，请重新预览",
        0x80070005 => "系统或应用拒绝捕获这个窗口",
        0x80070032 | 0x80004002 => "当前环境不支持窗口捕获",
        0x887a0005..=0x887a0007 => "图形设备已中断，请重新开始演示",
        0x80070057 => "当前窗口或画面尺寸不可用",
        _ => "无法继续处理演示画面，请重新选择",
    };
    format!("{hint} (0x{code:08X})")
}

struct Apartment(bool);
impl Apartment {
    fn enter() -> WinResult<Self> {
        // SAFETY: An STA may already exist. In an MTA we use its existing owner.
        match unsafe { RoInitialize(RO_INIT_SINGLETHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(e) if e.code().0 as u32 == 0x80010106 => Ok(Self(false)),
            Err(e) => Err(e),
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: All members of Engine are released before this field.
            unsafe { RoUninitialize() }
        }
    }
}

#[derive(Default)]
struct Signals {
    closed: AtomicBool,
    pending: AtomicBool,
}

struct Capture {
    runtime: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    listener: Option<i64>,
    session: Option<GraphicsCaptureSession>,
    resized_at: Option<Instant>,
}

impl Capture {
    fn start(
        device: &ID3D11Device,
        item: &GraphicsCaptureItem,
        size: windows::Graphics::SizeInt32,
        signals: Arc<Signals>,
    ) -> WinResult<Self> {
        // SAFETY: use the same valid D3D11 device as the renderer. The WinRT
        // objects take their own references, and do not outlive the apartment.
        let dxgi: IDXGIDevice = device.cast()?;
        let runtime: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &runtime,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            // The caller validated this snapshot. Querying the item again
            // during a drag could allocate a pool for a different size.
            size,
        )?;
        let mut live = Self {
            runtime,
            pool,
            listener: None,
            session: None,
            resized_at: None,
        };
        live.listener = Some(live.pool.FrameArrived(&TypedEventHandler::<
            Direct3D11CaptureFramePool,
            IInspectable,
        >::new(move |_, _| {
            signals.pending.store(true, Ordering::Release);
            Ok(())
        }))?);
        let session = live.pool.CreateCaptureSession(item)?;
        live.session = Some(session.clone());
        session.SetIsCursorCaptureEnabled(false)?;
        session.StartCapture()?;
        Ok(live)
    }

    fn resize(&mut self, size: windows::Graphics::SizeInt32) -> WinResult<()> {
        if !(1..=16384).contains(&size.Width) || !(1..=16384).contains(&size.Height) {
            return Err(error(0x80070057));
        }
        self.resized_at = Some(Instant::now());
        self.pool.Recreate(
            &self.runtime,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
    }

    // A successful WinRT call with a null frame is translated by windows-rs
    // into an empty Error. Never suppress an actual failing HRESULT.
    fn try_frame(&self) -> WinResult<Option<Direct3D11CaptureFrame>> {
        match self.pool.TryGetNextFrame() {
            Ok(f) => Ok(Some(f)),
            Err(e) if e.code().is_ok() => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn newest(&self) -> WinResult<Option<Direct3D11CaptureFrame>> {
        let Some(first) = self.try_frame()? else {
            return Ok(None);
        };
        // Bound work to pool depth to avoid starving blackout/close.
        match self.try_frame() {
            Ok(Some(newer)) => {
                first.Close()?;
                Ok(Some(newer))
            }
            Ok(None) => Ok(Some(first)),
            Err(e) => {
                let _ = first.Close();
                Err(e)
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(token) = self.listener.take() {
            let _ = self.pool.RemoveFrameArrived(token);
        }
        if let Some(session) = self.session.take() {
            let _ = session.Close();
        }
        let _ = self.pool.Close();
    }
}

struct Base {
    texture: ID3D11Texture2D,
    bitmap: ID2D1Bitmap1,
}

struct Pen {
    color: u32,
    large: bool,
    flash: Option<Instant>,
}

impl Pen {
    fn color(&self, alpha: f32) -> D2D1_COLOR_F {
        let channel = |shift: u32| ((self.color >> shift) & 255) as f32 / 255.;
        D2D1_COLOR_F {
            r: channel(16),
            g: channel(8),
            b: channel(0),
            a: alpha,
        }
    }
}

struct Pipeline {
    device: ID3D11Device,
    gpu: ID3D11DeviceContext,
    painter: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    chain: Option<IDXGISwapChain1>,
    extent: (u32, u32),
    front: Option<Base>,
    spare: Option<Base>,
    pending_copy: bool,
    pixel_match: bool,
}

fn bitmap_props(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.,
        dpiY: 96.,
        bitmapOptions: options,
        ..Default::default()
    }
}

fn draw_plan(
    output: (u32, u32),
    source: (i32, i32),
    pixel_match: bool,
) -> (D2D_RECT_F, f32, D2D1_INTERPOLATION_MODE) {
    let (ow, oh) = (output.0 as f32, output.1 as f32);
    let (sw, sh) = (source.0 as f32, source.1 as f32);
    let fit = (ow / sw).min(oh / sh);
    // Matching the screen alone would still enlarge a non-maximized window.
    let scale = if pixel_match { fit.min(1.) } else { fit };
    // Only pay for the 16-tap cubic filter on enlargement. For exact
    // size, pin the placement to physical pixels even with odd padding.
    let sampling = if scale > 1.0 {
        D2D1_INTERPOLATION_MODE_CUBIC
    } else if scale == 1.0 {
        D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
    } else {
        D2D1_INTERPOLATION_MODE_LINEAR
    };
    let center = |margin: f32| {
        if scale == 1.0 {
            (margin * 0.5).floor()
        } else {
            margin * 0.5
        }
    };
    let left = center(ow - sw * scale);
    let top = center(oh - sh * scale);
    let area = D2D_RECT_F {
        left,
        top,
        right: left + sw * scale,
        bottom: top + sh * scale,
    };

    (area, scale, sampling)
}

// Only an uncropped, live mirror can wait for a new texture. Never
// accept a truncated or padded texture, even for one transitional frame.
fn frame_ready(
    expected: (i32, i32),
    content: (i32, i32),
    desc: &D3D11_TEXTURE2D_DESC,
    mirror: bool,
) -> WinResult<bool> {
    if content != expected
        || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        || desc.MipLevels != 1
        || desc.ArraySize != 1
        || desc.SampleDesc.Count != 1
    {
        return Err(error(0x8007000d));
    }
    if (desc.Width, desc.Height) != (content.0 as u32, content.1 as u32) {
        if mirror {
            return Ok(false);
        }
        return Err(error(0x8007000d));
    }
    Ok(true)
}

impl Pipeline {
    fn create() -> WinResult<Self> {
        // SAFETY: COM out parameters point to owned local Options. No borrowed
        // object is kept after this call, all graphics calls stay on this thread.
        unsafe {
            let mut device = None;
            let mut gpu = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut gpu),
            )?;
            let device = device.ok_or_else(|| error(0x80004005))?;
            let gpu = gpu.ok_or_else(|| error(0x80004005))?;
            if let Ok(mt) = gpu.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let painter = factory
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            painter.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
            let brush = painter.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.,
                    g: 0.1,
                    b: 0.2,
                    a: 1.,
                },
                None,
            )?;
            Ok(Self {
                device,
                gpu,
                painter,
                brush,
                chain: None,
                extent: (0, 0),
                front: None,
                spare: None,
                pending_copy: false,
                pixel_match: false,
            })
        }
    }

    fn ensure_canvas(&mut self, target: HWND, width: u32, height: u32) -> WinResult<()> {
        if self.extent == (width, height) {
            return Ok(());
        }
        // SAFETY: target is owned by our caller. There is exactly one swap
        // chain per output HWND. Release all back-buffer views before resizing.
        unsafe {
            if let Some(chain) = &self.chain {
                // A failed resize unbinds the old surface too. Force a
                // rebind even if a later retry requests the previous size.
                self.extent = (0, 0);
                self.painter.SetTarget(None::<&ID2D1Image>);
                self.gpu.ClearState();
                self.gpu.Flush();
                chain.ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
            } else {
                let dxgi: IDXGIDevice1 = self.device.cast()?;
                let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: width,
                    Height: height,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                };
                self.chain = Some(factory.CreateSwapChainForHwnd(
                    &self.device,
                    target,
                    &desc,
                    None,
                    None,
                )?);
                factory.MakeWindowAssociation(target, DXGI_MWA_NO_ALT_ENTER)?;
                dxgi.SetMaximumFrameLatency(1)?;
            }
            let chain = self.chain.as_ref().ok_or_else(|| error(0x80004005))?;
            let back: IDXGISurface = chain.GetBuffer(0)?;
            let props = bitmap_props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
            let canvas = self
                .painter
                .CreateBitmapFromDxgiSurface(&back, Some(&props))?;
            self.painter.SetTarget(&canvas);
        }
        self.extent = (width, height);
        Ok(())
    }

    fn clear_window(&mut self, target: HWND, color: D2D1_COLOR_F) -> WinResult<()> {
        let mut rc = RECT::default();
        // SAFETY: owned window, valid stack RECT. Draw on this thread's
        // existing target and retry only transient presentation failures.
        unsafe {
            GetClientRect(target, &mut rc)?;
        }
        if rc.right <= 0 || rc.bottom <= 0 {
            return Err(error(0x80070057));
        }
        self.ensure_canvas(target, rc.right as u32, rc.bottom as u32)?;
        for _ in 0..8 {
            unsafe {
                let painter = &self.painter;
                painter.BeginDraw();
                painter.Clear(Some(&color));
                painter.EndDraw(None, None)?;
            }
            if self.present(false)? {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Err(error(0x80004005))
    }

    fn copy_frame(
        &mut self,
        frame: &Direct3D11CaptureFrame,
        expected: (i32, i32),
        crop: Option<&D3D11_BOX>,
        mirror: bool,
    ) -> WinResult<bool> {
        let size = frame.ContentSize()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the capture frame owns this texture through the GPU copy.
        // Reject any truncated or undefined margins after a source resize.
        unsafe {
            let texture: ID3D11Texture2D = access.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);

            if !frame_ready(
                expected,
                (size.Width, size.Height),
                &desc,
                mirror && crop.is_none(),
            )? {
                return Ok(false);
            }
            if self.spare.is_none() {
                // Keep only approved pixels in the replay and freeze textures.
                // Even bilinear sampling at an edge cannot reach a neighbour
                // outside the selection when the texture itself ends there.
                if let Some(r) = crop {
                    desc.Width = r.right - r.left;
                    desc.Height = r.bottom - r.top;
                }
                desc.Usage = D3D11_USAGE_DEFAULT;
                desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
                desc.CPUAccessFlags = 0;
                desc.MiscFlags = 0;
                let mut owned = None;
                self.device.CreateTexture2D(&desc, None, Some(&mut owned))?;
                let owned = owned.ok_or_else(|| error(0x80004005))?;
                let surface: IDXGISurface = owned.cast()?;
                let props = bitmap_props(D2D1_BITMAP_OPTIONS_NONE);
                let bitmap = self
                    .painter
                    .CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                self.spare = Some(Base {
                    texture: owned,
                    bitmap,
                });
            }
            let spare = self.spare.as_ref().ok_or_else(|| error(0x80004005))?;
            if let Some(r) = crop {
                // Set by set_crop and bounded by the checked full-frame size.
                self.gpu
                    .CopySubresourceRegion(&spare.texture, 0, 0, 0, 0, &texture, 0, Some(r));
            } else {
                self.gpu.CopyResource(&spare.texture, &texture);
            }
            self.pending_copy = true;
        }
        Ok(true)
    }

    fn draw(
        &mut self,
        pointer: Option<(f32, f32)>,
        source: (i32, i32),
        pen: &Pen,
        use_pending: bool,
    ) -> WinResult<()> {
        let base = if use_pending {
            &self.spare
        } else {
            &self.front
        };
        let base = base.as_ref().ok_or_else(|| error(0x80004005))?;
        let (sw, sh) = (source.0 as f32, source.1 as f32);
        let (area, scale, sampling) = draw_plan(self.extent, source, self.pixel_match);
        let (left, top) = (area.left, area.top);
        let painter = &self.painter;
        // SAFETY: all images belong to this device. No fallible early return
        // or resource acquisition between BeginDraw and EndDraw.
        unsafe {
            painter.BeginDraw();
            painter.Clear(Some(&D2D1_COLOR_F {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            }));
            painter.DrawBitmap(&base.bitmap, Some(&area), 1., sampling, None, None);
            if let Some((x, y)) = pointer {
                let radius =
                    (sw.min(sh) * scale * 0.009).clamp(4., 24.) * if pen.large { 1.65 } else { 1. };
                let mut shape = D2D1_ELLIPSE::default();
                shape.point.X = left + x * sw * scale;
                shape.point.Y = top + y * sh * scale;
                painter.PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
                if let Some(start) = pen.flash {
                    let t = (start.elapsed().as_secs_f32() / 0.32).min(1.);
                    shape.radiusX = radius * (1.8 + 3.5 * t);
                    shape.radiusY = shape.radiusX;
                    self.brush.SetColor(&pen.color(0.94 * (1. - t)));
                    painter.DrawEllipse(&shape, &self.brush, (radius * 0.35).max(2.), None);
                }
                for (r, color) in [
                    (radius * 2.1, pen.color(0.26)),
                    (
                        radius + 1.5,
                        D2D1_COLOR_F {
                            r: 1.,
                            g: 1.,
                            b: 1.,
                            a: 1.,
                        },
                    ),
                    (radius, pen.color(1.)),
                ] {
                    self.brush.SetColor(&color);
                    shape.radiusX = r;
                    shape.radiusY = r;
                    painter.FillEllipse(&shape, &self.brush);
                }
                painter.PopAxisAlignedClip();
            }
            painter.EndDraw(None, None)
        }
    }

    fn present(&mut self, use_pending: bool) -> WinResult<bool> {
        let chain = self.chain.as_ref().ok_or_else(|| error(0x80004005))?;
        // SAFETY: our chain belongs to a live target. DO_NOT_WAIT avoids a
        // GPU queue stall on the UI thread. Retry from tick, never in a loop.
        let hr = unsafe { chain.Present(0, DXGI_PRESENT_DO_NOT_WAIT) };
        self.finish_present(hr, use_pending)
    }

    fn finish_present(&mut self, hr: HRESULT, use_pending: bool) -> WinResult<bool> {
        if hr == DXGI_ERROR_WAS_STILL_DRAWING || hr == DXGI_STATUS_OCCLUDED {
            return Ok(false);
        }
        // A status other than S_OK is not a confirmed presentation.
        // Never retry a hard-failed copy or replace the last good texture.
        if hr.0 != 0 {
            self.pending_copy = false;
            self.spare = None;
            return Err(if hr.is_err() {
                Error::from_hresult(hr)
            } else {
                error(0x80004005)
            });
        }
        if use_pending {
            std::mem::swap(&mut self.front, &mut self.spare);
            self.pending_copy = false;
        }
        Ok(true)
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: release back-buffer references before reusing the HWND.
        unsafe {
            self.painter.SetTarget(None::<&ID2D1Image>);
            self.chain.take();
            self.gpu.ClearState();
            self.gpu.Flush();
        }
    }
}

pub struct Engine {
    source: HWND,
    destination: HWND,
    identity: (u32, u32),
    dimensions: (i32, i32),
    crop: Option<D3D11_BOX>,
    signals: Arc<Signals>,
    item: Option<GraphicsCaptureItem>,
    front_size: (i32, i32),
    awaiting: bool,
    closed: Option<i64>,
    capture: Option<Capture>,
    pipeline: Pipeline,
    pointer: Option<(f32, f32)>,
    pen: Pen,
    dirty: bool,
    // Fields drop top to bottom. WinRT uninitialization must happen last.
    _apartment: Apartment,
}

fn owner(window: HWND) -> WinResult<(u32, u32)> {
    let mut pid = 0;
    // SAFETY: the process out pointer is valid for this call. Do not read
    // window text or capture a substitute when the original disappears.
    let tid = unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if pid == 0 || tid == 0 {
        Err(error(0x80070578))
    } else {
        Ok((pid, tid))
    }
}

impl Engine {
    pub fn new(source: isize, destination: isize) -> Result<Self, String> {
        Self::open(
            HWND(source as *mut c_void),
            HWND(destination as *mut c_void),
        )
        .map_err(reason)
    }

    fn open(source: HWND, destination: HWND) -> WinResult<Self> {
        let apartment = Apartment::enter()?;
        let mut e = Self {
            source,
            destination,
            identity: (0, 0),
            dimensions: (0, 0),
            crop: None,
            signals: Arc::new(Signals::default()),
            item: None,
            closed: None,
            capture: None,
            pipeline: Pipeline::create()?,
            pointer: None,
            pen: Pen {
                color: 0xff142e,
                large: false,
                flash: None,
            },
            dirty: true,
            front_size: (0, 0),
            awaiting: false,
            _apartment: apartment,
        };
        e.attach(source)?;
        Ok(e)
    }

    fn attach(&mut self, source: HWND) -> WinResult<()> {
        let destination = self.destination;
        let identity = owner(source)?;
        // SAFETY: the caller supplies one selected top-level source and a
        // distinct, application-owned target HWND on this thread.
        unsafe {
            if source == destination
                || GetAncestor(source, GA_ROOT) != source
                || !IsWindowVisible(source).as_bool()
                || IsIconic(source).as_bool()
                || owner(destination)?.0 != std::process::id()
            {
                return Err(error(0x80070057));
            }
        }
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(error(0x80070032));
        }
        let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
        // SAFETY: CreateForWindow operates on the explicitly authorized HWND.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(source)? };
        let size = item.Size()?;
        if !(1..=16384).contains(&size.Width) || !(1..=16384).contains(&size.Height) {
            return Err(error(0x80070057));
        }

        // Each source has independent callbacks. Late notifications from
        // a retired frame pool must never confirm the new window.
        let state = Arc::new(Signals::default());
        self.signals = state.clone();
        self.closed = Some(item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                state.closed.store(true, Ordering::Release);
                Ok(())
            }),
        )?);
        self.source = source;
        self.identity = identity;
        self.dimensions = (size.Width, size.Height);
        self.item = Some(item);
        self.check_source()?;
        self.capture = Some(Capture::start(
            &self.pipeline.device,
            self.item.as_ref().ok_or_else(|| error(0x80004005))?,
            size,
            self.signals.clone(),
        )?);
        self.awaiting = true;
        Ok(())
    }

    /// Keep the last submitted texture but release all WGC references.
    /// Unlike stop_capture, this permits the old source to close or move.
    pub fn suspend(&mut self) {
        self.stop_capture();
        if let Some(item) = self.item.take()
            && let Some(token) = self.closed.take()
        {
            let _ = item.RemoveClosed(token);
        }
        self.crop = None;
        self.source = HWND::default();
        self.identity = (0, 0);
        self.dimensions = (0, 0);
        self.awaiting = false;
        self.dirty = false;
    }

    /// Reuse the destination and device. Only a successful tick commits
    /// this candidate. On failure leave the previous frame suspended.
    pub fn switch_source(&mut self, source: isize) -> Result<(), String> {
        self.suspend();
        if let Err(e) = self.attach(HWND(source as *mut c_void)) {
            self.suspend();
            return Err(reason(e));
        }
        Ok(())
    }

    /// Revoke all textures and clear the audience window. On error the
    /// caller must cover the window, since a black Present is unconfirmed.
    pub fn black(&mut self) -> Result<(), String> {
        self.suspend();
        self.pipeline.front = None;
        self.front_size = (0, 0);
        self.pipeline
            .clear_window(
                self.destination,
                D2D1_COLOR_F {
                    r: 0.,
                    g: 0.,
                    b: 0.,
                    a: 1.,
                },
            )
            .map_err(reason)
    }

    fn check_source(&self) -> WinResult<()> {
        self.can_draw(false).map(|_| ())
    }

    fn can_draw(&self, mirror: bool) -> WinResult<bool> {
        // SAFETY: read-only checks on handles. Check the item closure and
        // original owner too: a bare HWND may be reused.
        if self.signals.closed.load(Ordering::Acquire)
            || owner(self.source)? != self.identity
            || unsafe {
                !IsWindowVisible(self.source).as_bool()
                    || !IsWindow(Some(self.destination)).as_bool()
            }
        {
            return Err(error(0x80070578));
        }
        // SAFETY: query only the validated source. If it was minimized
        // while a live frame was in flight, never present that frame. The
        // owner stops capture, after which only the committed frame may draw.
        if unsafe { IsIconic(self.source).as_bool() } {
            if !mirror {
                return Err(error(0x80070578));
            }
            return Ok(self.capture.is_none());
        }
        Ok(true)
    }

    /// True only after presenting a newly captured frame. Replaying an
    /// existing texture or moving a pointer cannot confirm a switch.
    pub fn tick(&mut self) -> Result<bool, String> {
        self.render(true, false).map_err(reason)
    }

    /// Only live whole-window sharing can track a changing source size.
    /// A frozen mirror may replay the committed texture, never restart itself.
    pub fn tick_mirror(&mut self) -> Result<bool, String> {
        if self.crop.is_some() {
            return Err("框选后不能直接切换为整窗共享。".into());
        }
        self.render(true, true).map_err(reason)
    }

    /// Resume an explicitly restored whole window on the original WGC item.
    /// A fresh pool cannot deliver buffered frames from before minimization.
    pub fn restart_capture(&mut self) -> Result<(), String> {
        if self.crop.is_some() {
            return Err("请重新选择要共享的区域。".into());
        }
        self.fresh_session().map_err(reason)
    }

    fn fresh_session(&mut self) -> WinResult<()> {
        self.check_source()?;
        self.stop_capture();
        self.signals.pending.store(false, Ordering::Release);
        let item = self.item.as_ref().ok_or_else(|| error(0x80070578))?;
        let size = item.Size()?;
        if !(1..=16384).contains(&size.Width) || !(1..=16384).contains(&size.Height) {
            return Err(error(0x80070057));
        }
        let capture = Capture::start(&self.pipeline.device, item, size, self.signals.clone())?;
        self.check_source()?;
        self.dimensions = (size.Width, size.Height);
        self.capture = Some(capture);
        self.awaiting = true;
        Ok(())
    }

    pub fn set_pixel_match(&mut self, enabled: bool) {
        self.pipeline.pixel_match = enabled;
    }

    pub fn repaint(&mut self) -> Result<(), String> {
        // Refuse to hand off a stale whole-window preview after changing crop.
        if self.pipeline.front.is_none() {
            return Err("选定画面尚未完成预览，请稍后确认。".into());
        }
        // On preview → audience hand-off preserve the last successful preview
        // frame even if the swapchain was busy with a newer unpublished copy.
        self.dirty = true;
        self.render(false, false).map_err(reason)?;
        // The initial hidden surface was rendered at the old desktop
        // dimensions. Do not reveal it unless the resized frame committed.
        if self.pipeline.pixel_match && self.dirty {
            return Err("调整后的画面未就绪，请重试。".into());
        }
        Ok(())
    }

    pub fn stop_capture(&mut self) {
        self.capture.take();
        // Never freeze a texture copied but not yet successfully presented.
        self.pipeline.pending_copy = false;
        self.pipeline.spare.take();
        self.pointer = None;
        self.pen.flash = None;
        self.dirty = true;
    }

    /// Full WGC frame in physical pixels, including the non-client area.
    pub fn dimensions(&self) -> (i32, i32) {
        self.dimensions
    }

    /// Only change a private preview. Revoke its publish ticket before calling
    /// and wait for a successful tick before letting the user confirm it again.
    pub fn set_crop(&mut self, rect: Option<[f32; 4]>) -> Result<(), String> {
        if self.capture.is_none() {
            return Err("冻结后无法修改范围，请重新预览。".into());
        }
        self.check_source().map_err(reason)?;
        let (w, h) = self.dimensions();
        let crop = if let Some([l, t, r, b]) = rect {
            if ![l, t, r, b].iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err("所选区域超出窗口，请重新框选。".into());
            }
            // Include complete pixels only. Use f64 for the multiplication so
            // rounding cannot expand the user's f32 boundaries by one pixel.
            let region = D3D11_BOX {
                left: (f64::from(l) * f64::from(w)).ceil() as u32,
                top: (f64::from(t) * f64::from(h)).ceil() as u32,
                right: (f64::from(r) * f64::from(w)).floor() as u32,
                bottom: (f64::from(b) * f64::from(h)).floor() as u32,
                front: 0,
                back: 1,
            };
            if region.left >= region.right || region.top >= region.bottom {
                return Err("所选区域过小，请重新框选。".into());
            }
            Some(region)
        } else {
            None
        };
        if crop == self.crop {
            self.dirty = true;
            return Ok(());
        }
        // Neither the last submitted texture nor a not-yet-presented spare
        // may survive a change in the disclosure boundary.
        let restart = self.pipeline.front.is_some() || self.pipeline.pending_copy;
        self.crop = crop;
        self.pipeline.front = None;
        self.pipeline.spare = None;
        self.pipeline.pending_copy = false;
        self.pointer = None;
        self.pen.flash = None;
        self.dirty = true;
        if restart {
            // A static source may never produce another FrameArrived event.
            // Request a fresh initial frame from the same authorized item.
            self.capture.take();
            self.capture = Some(
                Capture::start(
                    &self.pipeline.device,
                    self.item.as_ref().ok_or("未选择窗口")?,
                    windows::Graphics::SizeInt32 {
                        Width: self.dimensions.0,
                        Height: self.dimensions.1,
                    },
                    self.signals.clone(),
                )
                .map_err(reason)?,
            );
        }
        Ok(())
    }

    /// Coordinates always refer to the whole source window. A pointer outside
    /// the selected pixels must disappear, not clamp to a visible edge.
    pub fn set_pointer(&mut self, point: Option<(f32, f32)>) {
        let point = point.filter(|(x, y)| {
            self.capture.is_some() && (0.0..1.0).contains(x) && (0.0..1.0).contains(y)
        });
        let point = match (point, &self.crop) {
            (Some((x, y)), Some(r)) => {
                let x = x * self.dimensions.0 as f32 - r.left as f32;
                let y = y * self.dimensions.1 as f32 - r.top as f32;
                let (w, h) = self.content_size();
                let (x, y) = (x / w as f32, y / h as f32);
                ((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y)).then_some((x, y))
            }
            _ => point,
        };
        if self.pointer != point {
            self.pointer = point;
            if point.is_none() {
                self.pen.flash = None;
            }
            self.dirty = true;
        }
    }

    /// Color is 0xRRGGBB, independent of Win32's COLORREF byte ordering.
    pub fn set_pen(&mut self, color: u32, large: bool) {
        let color = color & 0xffffff;
        if self.pen.color != color || self.pen.large != large {
            self.pen.color = color;
            self.pen.large = large;
            self.dirty |= self.pointer.is_some();
        }
    }

    /// Local visual feedback only. Does not send input to the source.
    pub fn flash_pointer(&mut self) {
        if self.pointer.is_some() && self.capture.is_some() {
            self.pen.flash = Some(Instant::now());
            self.dirty = true;
        }
    }

    fn content_size(&self) -> (i32, i32) {
        self.crop.map_or(self.dimensions, |r| {
            ((r.right - r.left) as i32, (r.bottom - r.top) as i32)
        })
    }

    /// Size of the last presented image, even while a different source warms up.
    pub fn size(&self) -> (i32, i32) {
        if self.pipeline.front.is_some() {
            self.front_size
        } else {
            (0, 0)
        }
    }

    fn render(&mut self, acquire: bool, mirror: bool) -> WinResult<bool> {
        if self.item.is_none() && acquire {
            return Ok(false);
        }
        if self.item.is_some() && !self.can_draw(mirror)? {
            return Ok(false);
        }
        if let Some(start) = self.pen.flash {
            self.dirty = true;
            if start.elapsed().as_millis() >= 320 {
                self.pen.flash = None;
            }
        }
        if acquire
            && let Some(capture) = &mut self.capture
            && self.signals.pending.swap(false, Ordering::AcqRel)
            && let Some(frame) = capture.newest()?
        {
            if mirror {
                let size = frame.ContentSize()?;
                let dims = (size.Width, size.Height);
                if dims != self.dimensions {
                    // WGC's first frame at the new size may be clipped by
                    // the previous pool. Drop it and all uncommitted copies
                    // before recreating. Never widen an approved crop.
                    frame.Close()?;
                    self.pipeline.spare = None;
                    self.pipeline.pending_copy = false;
                    capture.resize(size)?;
                    self.dimensions = dims;
                    self.awaiting = true;
                    return Ok(false);
                }
            }
            let copied =
                self.pipeline
                    .copy_frame(&frame, self.dimensions, self.crop.as_ref(), mirror);
            let closed = frame.Close();
            let complete = copied?;
            closed?;
            if complete {
                capture.resized_at = None;
            } else {
                // WGC may report the new content size with the old pool's
                // backing texture. Keep the approved front, drop stale work
                // and use the same bounded recovery as a normal resize.
                self.pipeline.spare = None;
                self.pipeline.pending_copy = false;
                self.awaiting = true;
                capture.resized_at.get_or_insert_with(Instant::now);
            }
        }
        // An already static window may send no additional frames after
        // Recreate. Request one fresh frame once, after drag traffic stops.
        if mirror
            && let Some(capture) = &mut self.capture
            && capture
                .resized_at
                .is_some_and(|start| start.elapsed().as_millis() >= 160)
        {
            self.fresh_session()?;
        }
        let use_pending = acquire && self.pipeline.pending_copy;
        if self.pipeline.front.is_none() && !use_pending {
            return Ok(false);
        }
        let mut rc = RECT::default();
        // SAFETY: owned window and live stack RECT for the duration of the call.
        unsafe {
            GetClientRect(self.destination, &mut rc)?;
        }
        if rc.right <= 0 || rc.bottom <= 0 {
            return Ok(false);
        }
        let dims = (rc.right as u32, rc.bottom as u32);
        if !self.dirty && !self.pipeline.pending_copy && dims == self.pipeline.extent {
            return Ok(false);
        }
        self.pipeline
            .ensure_canvas(self.destination, dims.0, dims.1)?;
        let size = if use_pending {
            self.content_size()
        } else {
            self.front_size
        };
        let pointer = if !use_pending && self.awaiting {
            None
        } else {
            self.pointer
        };
        self.pipeline.draw(pointer, size, &self.pen, use_pending)?;
        if self.item.is_some() && !self.can_draw(mirror)? {
            return Ok(false);
        }
        let presented = self.pipeline.present(use_pending)?;
        if presented && use_pending {
            // The old front has become the spare. It may have been
            // allocated for a different source aspect ratio or crop.
            if size != self.front_size {
                self.pipeline.spare = None;
            }
            self.front_size = size;
            self.awaiting = false;
        }
        self.dirty = !presented;
        Ok(presented && use_pending)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.suspend();
    }
}
