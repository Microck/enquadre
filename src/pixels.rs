use image::RgbaImage;
use std::{mem::size_of, ptr::{NonNull, null, null_mut}};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SIZE},
    Graphics::Gdi::*,
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::WindowsAndMessaging::*,
};

/// A GDI surface whose already-drawn pixels become the layered window's content in one call.
pub struct CaptureFrame {
    pub dc: HDC,
    bitmap: HBITMAP,
    bytes: *mut u8,
    len: usize,
}

impl CaptureFrame {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info(width, height), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let frame = Self { dc, bitmap, bytes: bits.cast(), len: width as usize * height as usize * 4 };
            if frame.bytes.is_null() || bitmap.is_null() || SelectObject(dc, bitmap).is_null() {
                return None;
            }
            Some(frame)
        }
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        // The DIB owns this mapping. Finish any drawing queued against it before writing.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bytes, self.len)
        }
    }
}

impl Drop for CaptureFrame {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

pub fn present_capture_frame(hwnd: HWND, dc: HDC, bounds: RECT, dirty: Option<&RECT>) -> bool {
    let at = POINT { x: bounds.left, y: bounds.top };
    let origin = POINT::default();
    let size = SIZE { cx: bounds.right - bounds.left, cy: bounds.bottom - bounds.top };
    let update = UPDATELAYEREDWINDOWINFO {
        cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
        pptDst: if dirty.is_some() { null() } else { &at },
        psize: if dirty.is_some() { null() } else { &size },
        hdcSrc: dc,
        pptSrc: &origin,
        dwFlags: ULW_OPAQUE,
        prcDirty: dirty.map_or(null(), std::ptr::from_ref),
        ..Default::default()
    };
    unsafe { UpdateLayeredWindowIndirect(hwnd, &update) != 0 }
}

const CF_DIB: u32 = 8;

fn info(width: u32, height: u32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Owns the DIB section after capture. GDI has finished writing before the pixels are exposed.
pub struct Screenshot {
    bitmap: HBITMAP,
    bytes: NonNull<u8>,
    len: usize,
}

impl std::ops::Deref for Screenshot {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // The bitmap owns this mapping and is never selected into another DC.
        unsafe { std::slice::from_raw_parts(self.bytes.as_ptr(), self.len) }
    }
}

impl Drop for Screenshot {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.bitmap) };
    }
}

/// Captures the whole virtual desktop as BGRA, with the mouse pointer drawn in when `cursor`.
pub fn capture(cursor: bool) -> Option<(RECT, Screenshot)> {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 0 || height <= 0 {
            return None;
        }
        let desktop = GetDC(null_mut());
        if desktop.is_null() {
            return None;
        }
        let memory = CreateCompatibleDC(desktop);
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(
            desktop,
            &info(width as u32, height as u32),
            DIB_RGB_COLORS,
            &mut bits,
            null_mut(),
            0,
        );
        let mut captured = None;
        if !memory.is_null() && !bitmap.is_null() {
            let old = SelectObject(memory, bitmap);
            if !old.is_null() {
                let blit_span = crate::debug::span("win.capture_bitblt");
                let copied = BitBlt(
                    memory,
                    0,
                    0,
                    width,
                    height,
                    desktop,
                    x,
                    y,
                    SRCCOPY | CAPTUREBLT,
                ) != 0;
                drop(blit_span);
                if copied {
                    let len = width as usize * height as usize * 4;
                    let bounds = RECT {
                        left: x,
                        top: y,
                        right: x + width,
                        bottom: y + height,
                    };
                    // QueryDisplayConfig lives in user32.dll so SDR-only systems never load
                    // delay-loaded dxgi.dll or d3d11.dll.
                    let hdr_displays = detect_hdr_displays();
                    if !hdr_displays.is_empty() {
                        // Finish GDI's BitBlt before writing tone-mapped HDR monitors into the DIB.
                        GdiFlush();
                        let dib = std::slice::from_raw_parts_mut(bits.cast::<u8>(), len);
                        capture_hdr_monitors(bounds, dib, &hdr_displays);
                    }
                    if cursor {
                        draw_cursor(memory, x, y);
                    }
                    let _flush_span = crate::debug::span("win.capture_gdi_flush");
                    GdiFlush();
                    let pixels = Screenshot {
                        bitmap,
                        bytes: std::ptr::NonNull::new(bits.cast()).expect("a DIB section has pixels"),
                        len,
                    };
                    captured = Some((bounds, pixels));
                }
                SelectObject(memory, old);
            }
        }
        if captured.is_none() && !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !memory.is_null() {
            DeleteDC(memory);
        }
        ReleaseDC(null_mut(), desktop);
        captured
    }
}

struct HdrDisplay {
    device_name: [u16; 32],
    sdr_scale: f32,
}

// Win11 24H2 (SDK 26100) DisplayConfig extension that separates true HDR from SDR Auto Color
// Management (WCG). Older Windows builds return an error and fall back to GET_ADVANCED_COLOR_INFO.
const DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2: i32 = 15;
const DISPLAYCONFIG_ADVANCED_COLOR_MODE_HDR: u32 = 2;
const DISPLAYCONFIG_PATH_ACTIVE: u32 = 1;

#[repr(C)]
struct DisplayConfigGetAdvancedColorInfo2 {
    header: windows_sys::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: DISPLAYCONFIG_COLOR_ENCODING,
    bits_per_color_channel: u32,
    active_color_mode: u32,
}

fn wide_name_eq(a: &[u16; 32], b: &[u16; 32]) -> bool {
    let a_end = a.iter().position(|&c| c == 0).unwrap_or(a.len());
    let b_end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    a[..a_end] == b[..b_end]
}

/// Returns active monitors currently running in Windows HDR mode along with their SDR content
/// white-level multiplier (1.0 = 80 nits, up to 6.0 = 480 nits on the Windows slider).
fn detect_hdr_displays() -> Vec<HdrDisplay> {
    use windows_sys::Win32::{
        Devices::Display::*,
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    };
    unsafe {
        let mut paths = Vec::new();
        let mut modes = Vec::new();
        let mut ok = false;
        for _ in 0..4 {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
                != ERROR_SUCCESS
            {
                return Vec::new();
            }
            paths.resize(path_count as usize, DISPLAYCONFIG_PATH_INFO::default());
            modes.resize(mode_count as usize, DISPLAYCONFIG_MODE_INFO::default());
            let status = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                null_mut(),
            );
            if status == ERROR_SUCCESS {
                paths.truncate(path_count as usize);
                ok = true;
                break;
            }
            if status != ERROR_INSUFFICIENT_BUFFER {
                return Vec::new();
            }
        }
        if !ok {
            return Vec::new();
        }

        let mut displays: Vec<HdrDisplay> = Vec::new();
        for path in &paths {
            if path.flags & DISPLAYCONFIG_PATH_ACTIVE == 0 {
                continue;
            }
            let target_adapter = path.targetInfo.adapterId;
            let target_id = path.targetInfo.id;

            let mut info2 = DisplayConfigGetAdvancedColorInfo2 {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2,
                    size: size_of::<DisplayConfigGetAdvancedColorInfo2>() as u32,
                    adapterId: target_adapter,
                    id: target_id,
                },
                value: 0,
                color_encoding: 0,
                bits_per_color_channel: 0,
                active_color_mode: 0,
            };
            let is_hdr = if DisplayConfigGetDeviceInfo(&mut info2.header) == ERROR_SUCCESS as i32 {
                info2.active_color_mode == DISPLAYCONFIG_ADVANCED_COLOR_MODE_HDR
            } else {
                let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
                info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
                info.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
                info.header.adapterId = target_adapter;
                info.header.id = target_id;
                if DisplayConfigGetDeviceInfo(&mut info.header) != ERROR_SUCCESS as i32 {
                    false
                } else {
                    // Bit 1: advancedColorEnabled, Bit 2: wideColorEnforced (SDR ACM).
                    let bits = info.Anonymous.value;
                    (bits & 0x2) != 0 && (bits & 0x4) == 0
                }
            };
            if !is_hdr {
                continue;
            }

            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
            white.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
            white.header.size = size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32;
            white.header.adapterId = target_adapter;
            white.header.id = target_id;
            let sdr_scale = if DisplayConfigGetDeviceInfo(&mut white.header) == ERROR_SUCCESS as i32
                && white.SDRWhiteLevel > 0
            {
                (white.SDRWhiteLevel as f32 / 1000.0).clamp(0.5, 125.0)
            } else {
                1.0
            };

            let mut source_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source_name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source_name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source_name.header.adapterId = path.sourceInfo.adapterId;
            source_name.header.id = path.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source_name.header) != ERROR_SUCCESS as i32 {
                continue;
            }

            if !displays.iter().any(|d| wide_name_eq(&d.device_name, &source_name.viewGdiDeviceName))
            {
                displays.push(HdrDisplay {
                    device_name: source_name.viewGdiDeviceName,
                    sdr_scale,
                });
            }
        }
        displays
    }
}

/// Captures every HDR monitor in `hdr_displays` via DXGI Desktop Duplication in FP16 scRGB and
/// overwrites its slice of `dib` with tone-mapped sRGB BGRA. Any monitor whose duplication fails
/// keeps the GDI `BitBlt` fallback pixels already in `dib`.
fn capture_hdr_monitors(bounds: RECT, dib: &mut [u8], hdr_displays: &[HdrDisplay]) {
    use windows::{
        Win32::{
            Foundation::HMODULE,
            Graphics::{
                Direct3D::{
                    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
                },
                Direct3D11::{
                    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ,
                    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
                    ID3D11Texture2D,
                },
                Dxgi::{
                    Common::{
                        DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709,
                        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
                        DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_MODE_ROTATION_ROTATE90,
                        DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
                    },
                    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT,
                    DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter, IDXGIFactory1, IDXGIOutput5,
                    IDXGIOutput6,
                },
            },
        },
        core::Interface,
    };

    let _span = crate::debug::span("win.hdr_capture");
    let desktop_width = (bounds.right - bounds.left) as u32;
    let desktop_height = (bounds.bottom - bounds.top) as u32;

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return;
    };

    let mut adapter_index = 0u32;
    loop {
        let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(a) => a,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(_) => break,
        };
        adapter_index += 1;

        // Collect HDR outputs attached to this adapter before creating a D3D11 device on it.
        let mut adapter_outputs = Vec::new();
        let mut output_index = 0u32;
        loop {
            let output = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(o) => o,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => break,
            };
            output_index += 1;

            let Ok(output6) = output.cast::<IDXGIOutput6>() else {
                continue;
            };
            let Ok(desc) = (unsafe { output6.GetDesc1() }) else {
                continue;
            };
            if !desc.AttachedToDesktop.as_bool() {
                continue;
            }
            if desc.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                && desc.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709
            {
                continue;
            }
            if let Some(hdr) = hdr_displays.iter().find(|d| wide_name_eq(&d.device_name, &desc.DeviceName)) {
                adapter_outputs.push((output, desc, hdr.sdr_scale));
            }
        }
        if adapter_outputs.is_empty() {
            continue;
        }

        let Ok(adapter_base) = adapter.cast::<IDXGIAdapter>() else {
            continue;
        };
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let created = unsafe {
            D3D11CreateDevice(
                &adapter_base,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        let (Some(device), Some(context)) = (created.ok().and(device), context) else {
            continue;
        };

        for (output, desc, sdr_scale) in adapter_outputs {
            let Ok(output5) = output.cast::<IDXGIOutput5>() else {
                continue;
            };
            let Ok(dupl) = (unsafe {
                output5.DuplicateOutput1(&device, 0, &[DXGI_FORMAT_R16G16B16A16_FLOAT])
            }) else {
                continue;
            };

            let dupl_desc = unsafe { dupl.GetDesc() };
            let rotation = match dupl_desc.Rotation {
                DXGI_MODE_ROTATION_ROTATE90 => crate::hdr::Rotation::Rotate90,
                DXGI_MODE_ROTATION_ROTATE180 => crate::hdr::Rotation::Rotate180,
                DXGI_MODE_ROTATION_ROTATE270 => crate::hdr::Rotation::Rotate270,
                _ => crate::hdr::Rotation::Identity,
            };

            let coords = desc.DesktopCoordinates;
            if coords.right <= coords.left || coords.bottom <= coords.top {
                continue;
            }
            let region = crate::hdr::TargetRegion {
                desktop_left: bounds.left,
                desktop_top: bounds.top,
                desktop_width,
                desktop_height,
                monitor_left: coords.left,
                monitor_top: coords.top,
                monitor_width: (coords.right - coords.left) as u32,
                monitor_height: (coords.bottom - coords.top) as u32,
            };

            // AcquireNextFrame can return an initial pointer-only update (LastPresentTime == 0)
            // before DWM presents the desktop texture; retry until a real frame arrives.
            for _ in 0..10 {
                let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut resource = None;
                match unsafe { dupl.AcquireNextFrame(50, &mut frame_info, &mut resource) } {
                    Ok(()) => {
                        let has_image =
                            frame_info.LastPresentTime != 0 || frame_info.AccumulatedFrames > 0;
                        if has_image && let Some(res) = resource {
                            if let Ok(tex) = res.cast::<ID3D11Texture2D>() {
                                let mut tex_desc = D3D11_TEXTURE2D_DESC::default();
                                unsafe { tex.GetDesc(&mut tex_desc) };
                                if tex_desc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT {
                                    let staging_desc = D3D11_TEXTURE2D_DESC {
                                        Width: tex_desc.Width,
                                        Height: tex_desc.Height,
                                        MipLevels: 1,
                                        ArraySize: 1,
                                        Format: tex_desc.Format,
                                        SampleDesc: tex_desc.SampleDesc,
                                        Usage: D3D11_USAGE_STAGING,
                                        BindFlags: 0,
                                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                                        MiscFlags: 0,
                                    };
                                    let mut staging: Option<ID3D11Texture2D> = None;
                                    if unsafe {
                                        device.CreateTexture2D(
                                            &staging_desc,
                                            None,
                                            Some(&mut staging),
                                        )
                                    }
                                    .is_ok()
                                        && let Some(staging) = staging
                                    {
                                        unsafe { context.CopyResource(&staging, &tex) };
                                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                                        if unsafe {
                                            context.Map(
                                                &staging,
                                                0,
                                                D3D11_MAP_READ,
                                                0,
                                                Some(&mut mapped),
                                            )
                                        }
                                        .is_ok()
                                        {
                                            if !mapped.pData.is_null() && tex_desc.Height > 0 {
                                                let pitch = mapped.RowPitch as usize;
                                                let row_bytes = (tex_desc.Width as usize).checked_mul(8);
                                                let total = row_bytes.and_then(|rb| {
                                                    (tex_desc.Height as usize - 1)
                                                        .checked_mul(pitch)
                                                        .and_then(|head| head.checked_add(rb))
                                                });
                                                if let Some(total) = total {
                                                    let bytes = unsafe {
                                                        std::slice::from_raw_parts(
                                                            mapped.pData.cast::<u8>(),
                                                            total,
                                                        )
                                                    };
                                                    crate::hdr::tonemap_scrgb_into_bgra(
                                                        bytes,
                                                        pitch,
                                                        tex_desc.Width,
                                                        tex_desc.Height,
                                                        rotation,
                                                        sdr_scale,
                                                        region,
                                                        dib,
                                                    );
                                                }
                                            }
                                            unsafe { context.Unmap(&staging, 0) };
                                        }
                                    }
                                }
                            }
                            let _ = unsafe { dupl.ReleaseFrame() };
                            break;
                        }
                        let _ = unsafe { dupl.ReleaseFrame() };
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                    Err(_) => break,
                }
            }
        }
    }
}

/// Draws an overlay-relative rectangle from the top-down screenshot, including across display devices.
pub fn draw_region(dc: HDC, area: RECT, stride_pixels: u32, pixels: &Screenshot) {
    let stride = stride_pixels as usize * 4;
    let rows = &pixels[area.top as usize * stride..area.bottom as usize * stride];
    let width = (area.right - area.left) as u32;
    let height = (area.bottom - area.top) as u32;
    unsafe {
        SetDIBitsToDevice(
            dc,
            area.left,
            area.top,
            width,
            height,
            area.left,
            0,
            0,
            height,
            rows.as_ptr().cast(),
            &info(stride_pixels, height),
            DIB_RGB_COLORS,
        );
    }
}

pub fn draw(dc: HDC, bounds: RECT, width: u32, height: u32, pixels: &[u8]) {
    unsafe {
        StretchDIBits(
            dc,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            0,
            0,
            width as i32,
            height as i32,
            pixels.as_ptr().cast(),
            &info(width, height),
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

pub fn copy(owner: HWND, image: &RgbaImage) -> bool {
    unsafe {
        let mut header = info(image.width(), image.height()).bmiHeader;
        header.biHeight = image.height() as i32;
        let header_size = size_of::<BITMAPINFOHEADER>();
        let memory = GlobalAlloc(
            GMEM_MOVEABLE | GMEM_ZEROINIT,
            header_size + image.as_raw().len(),
        );
        if memory.is_null() {
            return false;
        }
        let dest = GlobalLock(memory).cast::<u8>();
        if dest.is_null() {
            windows_sys::Win32::Foundation::GlobalFree(memory);
            return false;
        }
        dest.cast::<BITMAPINFOHEADER>().write(header);
        let stride = image.width() as usize * 4;
        let destination =
            std::slice::from_raw_parts_mut(dest.add(header_size), image.as_raw().len());
        for (input, output) in image
            .as_raw()
            .chunks_exact(stride)
            .rev()
            .zip(destination.chunks_exact_mut(stride))
        {
            for (rgba, bgra) in input.chunks_exact(4).zip(output.chunks_exact_mut(4)) {
                bgra.copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
            }
        }
        GlobalUnlock(memory);
        let copied = if OpenClipboard(owner) != 0 {
            // CF_DIB transfers ownership to Windows immediately.
            let success = EmptyClipboard() != 0 && !SetClipboardData(CF_DIB, memory).is_null();
            if success {
                set_png(image);
            }
            CloseClipboard();
            success
        } else {
            false
        };
        if !copied {
            windows_sys::Win32::Foundation::GlobalFree(memory);
        }
        copied
    }
}

/// The clipboard's bitmap, if it holds one. Windows synthesizes CF_DIB from other bitmap formats,
/// so this covers screenshots copied from most apps.
pub fn paste(owner: HWND) -> Option<RgbaImage> {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_DIB);
        let bytes = if handle.is_null() {
            None
        } else {
            let data = GlobalLock(handle).cast::<u8>();
            let bytes = (!data.is_null())
                .then(|| std::slice::from_raw_parts(data, GlobalSize(handle)).to_vec());
            GlobalUnlock(handle);
            bytes
        };
        CloseClipboard();
        decode_dib(bytes.as_deref()?).ok()
    }
}

fn decode_dib(bytes: &[u8]) -> image::ImageResult<RgbaImage> {
    use image::ImageDecoder;
    let mut decoder = image::codecs::bmp::BmpDecoder::new_without_file_header(std::io::Cursor::new(bytes))?;
    // Apply the same allocation limit as ImageReader::decode before allocating the output.
    let mut limits = image::Limits::default();
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let mut image = image::DynamicImage::from_decoder(decoder)?.into_rgba8();
    // 32-bit clipboard bitmaps usually leave alpha at zero; treat them as opaque.
    if image.pixels().all(|p| p.0[3] == 0) {
        image.pixels_mut().for_each(|p| p.0[3] = 255);
    }
    Ok(image)
}

#[cfg(test)]
#[test]
fn clipboard_bitmaps_use_their_palette_or_channel_masks() {
    for (bits, compression, palette, masks_or_colors, row) in [
        (1u16, 0u32, 2u32, vec![0x00ff0000u32, 0x0000ff00], [0x40, 0, 0, 0]),
        (16, 3, 0, vec![0xf800, 0x07e0, 0x001f], [0, 0xf8, 0xe0, 0x07]),
    ] {
        let mut dib = vec![0; 40];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&bits.to_le_bytes());
        dib[16..20].copy_from_slice(&compression.to_le_bytes());
        dib[32..36].copy_from_slice(&palette.to_le_bytes());
        for entry in masks_or_colors { dib.extend_from_slice(&entry.to_le_bytes()); }
        dib.extend_from_slice(&row);
        assert_eq!(decode_dib(&dib).unwrap().as_raw(), &[255, 0, 0, 255, 0, 255, 0, 255]);
    }
}

/// Adds the registered "PNG" clipboard format next to CF_DIB. Apps that read it (browsers,
/// chat apps, Office) keep transparency, such as a frame's rounded corners; the rest use the
/// bitmap. Must run while the clipboard is open.
unsafe fn set_png(image: &RgbaImage) {
    let mut bytes = Vec::new();
    if crate::render::write_png(image, &mut bytes).is_err() {
        return;
    }
    unsafe {
        let format = RegisterClipboardFormatW(windows_sys::w!("PNG"));
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if format == 0 || memory.is_null() {
            return;
        }
        let dest = GlobalLock(memory).cast::<u8>();
        if dest.is_null() {
            windows_sys::Win32::Foundation::GlobalFree(memory);
            return;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
        GlobalUnlock(memory);
        if SetClipboardData(format, memory).is_null() {
            windows_sys::Win32::Foundation::GlobalFree(memory);
        }
    }
}

/// Draws a premultiplied RGBA sprite at (x, y) with per-pixel alpha.
pub fn blend(dc: HDC, x: i32, y: i32, sprite: &crate::chrome::Sprite) {
    let (x, y) = (x - sprite.inset, y - sprite.inset);
    unsafe {
        let mut bits = null_mut();
        let header = info(sprite.width, sprite.height);
        let bitmap = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            return;
        }
        // AlphaBlend wants premultiplied BGRA; the sprite is premultiplied RGBA.
        let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), sprite.rgba.len());
        for (dst, src) in out.chunks_exact_mut(4).zip(sprite.rgba.chunks_exact(4)) {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        let source = CreateCompatibleDC(dc);
        let previous = SelectObject(source, bitmap);
        let (w, h) = (sprite.width as i32, sprite.height as i32);
        let function = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let span = crate::debug::span("win.blend_sprite");
        let drawn = GdiAlphaBlend(dc, x, y, w, h, source, 0, 0, w, h, function);
        SelectObject(source, previous);
        DeleteDC(source);
        DeleteObject(bitmap);
        span.finish_with(|| {
            let center = ((sprite.height / 2 * sprite.width + sprite.width / 2) * 4) as usize;
            let mut clip = RECT::default();
            let clip_kind = GetClipBox(dc, &mut clip);
            format!(
                "at={x},{y} size={w},{h} drawn={drawn} source={:?} destination={} clip_kind={clip_kind} clip={},{},{},{}",
                &sprite.rgba[center..center + 4], GetPixel(dc, x + w / 2, y + h / 2),
                clip.left, clip.top, clip.right, clip.bottom,
            )
        });
    }
}

/// Draws the current mouse pointer into `dc`, whose origin is the screen point (`x`, `y`).
fn draw_cursor(dc: HDC, x: i32, y: i32) {
    unsafe {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut info) == 0 || info.flags & CURSOR_SHOWING == 0 || info.hCursor.is_null() {
            return;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(info.hCursor, &mut icon) == 0 {
            return;
        }
        DrawIconEx(
            dc,
            info.ptScreenPos.x - x - icon.xHotspot as i32,
            info.ptScreenPos.y - y - icon.yHotspot as i32,
            info.hCursor,
            0,
            0,
            0,
            null_mut(),
            DI_NORMAL,
        );
        // GetIconInfo hands over copies of the cursor's bitmaps.
        if !icon.hbmMask.is_null() {
            DeleteObject(icon.hbmMask);
        }
        if !icon.hbmColor.is_null() {
            DeleteObject(icon.hbmColor);
        }
    }
}

/// Puts `text` on the clipboard as Unicode text.
pub fn copy_text(owner: HWND, text: &str) -> bool {
    if owner.is_null() {
        // EmptyClipboard would throw away the previous contents without assigning an owner.
        return false;
    }
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if memory.is_null() {
            return false;
        }
        let dest = GlobalLock(memory).cast::<u16>();
        if dest.is_null() {
            windows_sys::Win32::Foundation::GlobalFree(memory);
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dest, wide.len());
        GlobalUnlock(memory);
        // CF_UNICODETEXT = 13.
        let copied = OpenClipboard(owner) != 0 && {
            let ok = EmptyClipboard() != 0 && !SetClipboardData(13, memory).is_null();
            CloseClipboard();
            ok
        };
        if !copied {
            windows_sys::Win32::Foundation::GlobalFree(memory);
        }
        copied
    }
}

/// The after-capture worker can finish after its originating window has closed.
pub fn copy_text_from_worker(text: &str) -> bool {
    unsafe {
        let owner = CreateWindowExW(
            0, windows_sys::w!("STATIC"), null(), 0, 0, 0, 0, 0,
            HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null(),
        );
        if owner.is_null() {
            return false;
        }
        let copied = copy_text(owner, text);
        DestroyWindow(owner);
        copied
    }
}

/// Shows `sprite` as the whole content of the layered window `hwnd`, its content's top-left at
/// `(x, y)` on screen. Layered windows are composited by Windows with per-pixel alpha, so the
/// sprite's rounded corners and shadow blend with whatever is beneath.
pub fn show_layered(hwnd: HWND, x: i32, y: i32, sprite: &crate::chrome::Sprite) {
    use windows_sys::Win32::{
        Foundation::{POINT, SIZE},
        UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
    };
    unsafe {
        let screen = GetDC(null_mut());
        let mut bits = null_mut();
        let header = info(sprite.width, sprite.height);
        let bitmap = CreateDIBSection(screen, &header, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !bitmap.is_null() {
            // UpdateLayeredWindow wants premultiplied BGRA; the sprite is premultiplied RGBA.
            let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), sprite.rgba.len());
            for (dst, src) in out.chunks_exact_mut(4).zip(sprite.rgba.chunks_exact(4)) {
                dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
            }
            let source = CreateCompatibleDC(screen);
            let previous = SelectObject(source, bitmap);
            let at = POINT { x: x - sprite.inset, y: y - sprite.inset };
            let size = SIZE { cx: sprite.width as i32, cy: sprite.height as i32 };
            let origin = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(hwnd, screen, &at, &size, source, &origin, 0, &blend, ULW_ALPHA);
            SelectObject(source, previous);
            DeleteDC(source);
            DeleteObject(bitmap);
        }
        ReleaseDC(null_mut(), screen);
    }
}
