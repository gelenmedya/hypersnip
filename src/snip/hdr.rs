//! The pictures of monitors with HDR on, in the light values Windows composes them in (see `tone.rs` for why GDI's will not do): a
//! `Windows.Graphics.Capture` session of the monitor in half floats, on a device of its own.
//!
//! The capture service hands its frames to a thread of the system. Each is copied there at once and given back: a pool that nobody
//! empties drops the newer frames, and on a still desktop no other follows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::Interface;

use super::tone::Linear;
use crate::rect::Rect;

/// How long the first frame may take (it comes within a few refreshes of the display).
const FIRST_FRAME: Duration = Duration::from_millis(500);

/// A monitor with HDR on.
pub struct HdrMonitor {
    pub rect: Rect,
    handle: HMONITOR,
    adapter: IDXGIAdapter1,
    /// `\\.\DISPLAY1`, as GDI and the display configuration name it.
    name: [u16; 32],
}

/// The monitors that have HDR on now.
pub fn monitors() -> Vec<HdrMonitor> {
    let mut out = Vec::new();
    // (a factory keeps the state it was made in: a new one each time sees HDR switched on or off since)
    let factory = match unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
        Ok(f) => f,
        Err(e) => {
            log::warn!("hdr: the monitors cannot be asked: {e}");
            return out;
        }
    };
    for adapter in (0..).map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok()) {
        for output in (0..).map_while(|i| unsafe { adapter.EnumOutputs(i) }.ok()) {
            let Ok(d) = output.cast::<IDXGIOutput6>().and_then(|o| unsafe { o.GetDesc1() }) else { continue };
            if d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
                let r = d.DesktopCoordinates;
                out.push(HdrMonitor { rect: Rect::new(r.left, r.top, r.right, r.bottom), handle: d.Monitor, adapter: adapter.clone(), name: d.DeviceName });
            }
        }
    }
    out
}

/// What the white of ordinary windows is on the monitor, in scRGB: the "SDR content brightness" of the display settings.
fn sdr_white(name: &[u16; 32]) -> Result<f32, String> {
    let (mut paths, mut modes) = (Vec::new(), Vec::new());
    let (mut np, mut nm) = (0u32, 0u32);
    unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).ok().map_err(|e| format!("GetDisplayConfigBufferSizes: {e}"))?;
        paths.resize(np as usize, Default::default());
        modes.resize(nm as usize, Default::default());
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).ok().map_err(|e| format!("QueryDisplayConfig: {e}"))?;
    }
    for p in &paths[..np as usize] {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0 || source.viewGdiDeviceName != *name {
            continue;
        }
        let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                adapterId: p.targetInfo.adapterId,
                id: p.targetInfo.id,
            },
            ..Default::default()
        };
        let code = unsafe { DisplayConfigGetDeviceInfo(&mut level.header) };
        if code != 0 || level.SDRWhiteLevel == 0 {
            return Err(format!("the SDR white level cannot be read (error {code}, level {})", level.SDRWhiteLevel));
        }
        // (thousandths of 80 nits, which is what 1.0 is in scRGB)
        return Ok(level.SDRWhiteLevel as f32 / 1000.0);
    }
    Err("the display configuration does not have the monitor".to_string())
}

/// What the capture service's thread and ours share.
struct Shared {
    ctx: ID3D11DeviceContext,
    /// The newest frame's part, where the CPU can read it. Locked while it is written or read.
    held: Mutex<ID3D11Texture2D>,
    fresh: AtomicBool,
}

/// A capture of a part of one monitor. Dropping it ends it.
pub struct Session {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    arrived: i64,
    first: Receiver<Result<(), String>>,
    shared: Arc<Shared>,
    width: u32,
    height: u32,
    white: f32,
}

impl Session {
    /// Makes ready to capture `part` (virtual-screen pixels, inside the monitor) without the pointer. This is the slow half (a device is
    /// made); nothing is captured before [`Session::start`].
    pub fn open(m: &HdrMonitor, part: Rect) -> Result<Session, String> {
        let white = sdr_white(&m.name)?;
        let step = |what: &'static str| move |e: windows::core::Error| format!("{what}: {e}");
        let (width, height) = (part.width() as u32, part.height() as u32);
        let from = D3D11_BOX {
            left: (part.left - m.rect.left) as u32,
            top: (part.top - m.rect.top) as u32,
            front: 0,
            right: (part.right - m.rect.left) as u32,
            bottom: (part.bottom - m.rect.top) as u32,
            back: 1,
        };
        let (mut device, mut ctx) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
        unsafe {
            D3D11CreateDevice(
                &m.adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
        }
        .map_err(step("the device"))?;
        let (device, ctx) = device.zip(ctx).ok_or("no device")?;
        // (the capture service uses the device from its own thread)
        let _ = unsafe { ctx.cast::<ID3D11Multithread>().map_err(step("a device for threads"))?.SetMultithreadProtected(true) };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut held = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut held)) }.map_err(step("the texture"))?;
        let shared = Arc::new(Shared { ctx, held: Mutex::new(held.ok_or("no texture")?), fresh: AtomicBool::new(false) });

        let winrt: IDirect3DDevice = device
            .cast::<IDXGIDevice>()
            .and_then(|d| unsafe { CreateDirect3D11DeviceFromDXGIDevice(&d) })
            .and_then(|d| d.cast())
            .map_err(step("the WinRT view of the device"))?;
        let item: GraphicsCaptureItem = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .and_then(|f| unsafe { f.CreateForMonitor(m.handle) })
            .map_err(step("the monitor's capture item"))?;
        let size = item.Size().map_err(step("the capture item's size"))?;
        if (size.Width, size.Height) != (m.rect.width(), m.rect.height()) {
            return Err(format!("the capture is {} x {}, the monitor {} x {}", size.Width, size.Height, m.rect.width(), m.rect.height()));
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::R16G16B16A16Float, 2, size).map_err(step("the frame pool"))?;
        let session = pool.CreateCaptureSession(&item).map_err(step("the capture session"))?;
        let (tx, first) = sync_channel(1);
        let theirs = shared.clone();
        let handler = TypedEventHandler::<Direct3D11CaptureFramePool, windows::core::IInspectable>::new(move |pool, _| {
            let done = pool.ok().and_then(|p| keep_newest(p, &theirs, &from)).map_err(|e| format!("a frame: {e}"));
            // (only the first is waited for: later ones find the channel full)
            let _ = tx.try_send(done);
            Ok(())
        });
        let arrived = pool.FrameArrived(&handler).map_err(step("the frame handler"))?;
        // from here on a `?` drops the session, which closes everything
        let out = Session { pool, session, arrived, first, shared, width, height, white };
        out.session.SetIsCursorCaptureEnabled(false).map_err(step("leaving the pointer out"))?;
        // (Windows 10 has no such switch, and a policy may forbid it: a border that flashes is better than the wrong colours)
        if let Err(e) = out.session.SetIsBorderRequired(false) {
            log::info!("hdr: Windows draws its capture border: {e}");
        }
        Ok(out)
    }

    /// Starts the capture and waits for its first picture.
    pub fn start(&self) -> Result<(), String> {
        self.session.StartCapture().map_err(|e| format!("starting the capture: {e}"))?;
        self.first.recv_timeout(FIRST_FRAME).map_err(|_| "no frame came".to_string())?
    }

    /// One picture, the first.
    pub fn still(&self) -> Result<Linear, String> {
        self.start()?;
        self.take()?.ok_or_else(|| "no picture".to_string())
    }

    /// The newest picture; `None` when it is the one the last call gave.
    pub fn take(&self) -> Result<Option<Linear>, String> {
        let held = self.shared.held.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.shared.fresh.swap(false, Ordering::Relaxed) {
            return Ok(None);
        }
        let row = self.width as usize * 4;
        let mut rgba = Vec::with_capacity(row * self.height as usize);
        unsafe {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.shared.ctx.Map(&*held, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(|e| format!("reading a frame: {e}"))?;
            for y in 0..self.height as usize {
                let at = map.pData.cast::<u8>().add(y * map.RowPitch as usize).cast::<u16>();
                rgba.extend_from_slice(std::slice::from_raw_parts(at, row));
            }
            self.shared.ctx.Unmap(&*held, 0);
        }
        Ok(Some(Linear { width: self.width, height: self.height, white: self.white, rgba }))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Copies the wanted part of a frame that has arrived.
fn keep_newest(pool: &Direct3D11CaptureFramePool, shared: &Shared, from: &D3D11_BOX) -> windows::core::Result<()> {
    let frame = pool.TryGetNextFrame()?;
    let picture: ID3D11Texture2D = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
    let held = shared.held.lock().unwrap_or_else(PoisonError::into_inner);
    unsafe { shared.ctx.CopySubresourceRegion(&*held, 0, 0, 0, 0, &picture, 0, Some(from)) };
    shared.fresh.store(true, Ordering::Relaxed);
    drop(held);
    frame.Close()
}
