#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
use crate::{Globals, WaylandClientStatePtr};
#[cfg(all(not(target_os = "windows"), feature = "x11"))]
use std::rc::Rc;
#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
use std::{
    fs::File,
    os::fd::{AsFd, FromRawFd},
    os::unix::{ffi::OsStrExt, fs::FileExt},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
use wayland_client::{
    Connection as WaylandConnection, Dispatch, QueueHandle,
    protocol::{wl_buffer, wl_shm, wl_surface},
};
#[cfg(all(not(target_os = "windows"), feature = "x11"))]
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::xproto::{self, ConnectionExt},
    xcb_ffi::XCBConnection,
};

pub(crate) enum Surface {
    #[cfg(target_os = "windows")]
    Windows(windows::Win32::Foundation::HWND),
    #[cfg(all(not(target_os = "windows"), feature = "x11"))]
    X11 {
        connection: Rc<XCBConnection>,
        window: u32,
        gc: u32,
        depth: u8,
    },
    #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
    Wayland {
        globals: Globals,
        surface: wl_surface::WlSurface,
        slots: Vec<ShmSlot>,
    },
}

impl Surface {
    #[cfg(all(not(target_os = "windows"), feature = "x11"))]
    pub(crate) fn x11(
        connection: Rc<XCBConnection>,
        window: u32,
        depth: u8,
        visual_id: u32,
    ) -> anyhow::Result<Self> {
        let setup = connection.setup();
        let visual = setup
            .roots
            .iter()
            .flat_map(|s| &s.allowed_depths)
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == visual_id)
            .ok_or_else(|| anyhow::anyhow!("Unknown X11 visual {visual_id}"))?;
        anyhow::ensure!(
            cfg!(target_endian = "little")
                && setup.image_byte_order == xproto::ImageOrder::LSB_FIRST
                && setup
                    .pixmap_formats
                    .iter()
                    .any(|f| f.depth == depth && f.bits_per_pixel == 32)
                && visual.red_mask == 0xff0000
                && visual.green_mask == 0xff00
                && visual.blue_mask == 0xff,
            "Software rendering requires an X11 ARGB8888 or XRGB8888 visual"
        );
        let gc = connection.generate_id()?;
        connection
            .create_gc(
                gc,
                window,
                &xproto::CreateGCAux::new().graphics_exposures(0),
            )?
            .check()?;
        Ok(Self::X11 {
            connection,
            window,
            gc,
            depth,
        })
    }

    #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
    pub(crate) fn wayland(globals: Globals, surface: wl_surface::WlSurface) -> Self {
        Self::Wayland {
            globals,
            surface,
            slots: Vec::new(),
        }
    }

    pub(crate) fn present(
        &mut self,
        pixels: &[u32],
        width: usize,
        height: usize,
    ) -> anyhow::Result<()> {
        #[cfg(not(target_os = "windows"))]
        let bytes: &[u8] = bytemuck::cast_slice(pixels);
        match self {
            #[cfg(target_os = "windows")]
            Self::Windows(window) => {
                use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, GetDC, ReleaseDC, SetDIBitsToDevice};
                let width = i32::try_from(width)?;
                let height = i32::try_from(height)?;
                let bitmap = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                unsafe {
                    let dc = GetDC(Some(*window));
                    anyhow::ensure!(!dc.is_invalid(), "Could not get the window drawing context");
                    let rows = SetDIBitsToDevice(
                        dc, 0, 0, width as u32, height as u32, 0, 0, 0, height as u32,
                        pixels.as_ptr().cast(), &bitmap, DIB_RGB_COLORS,
                    );
                    ReleaseDC(Some(*window), dc);
                    anyhow::ensure!(rows != 0 && rows != -1, "Could not present the software bitmap");
                }
            }
            #[cfg(all(not(target_os = "windows"), feature = "x11"))]
            Self::X11 {
                connection,
                window,
                gc,
                depth,
            } => {
                // PutImage requests must fit the server's negotiated maximum. Sending
                // complete rows preserves scanline padding and physical window coordinates.
                let stride = width * 4;
                let max_bytes = connection.maximum_request_bytes().saturating_sub(32);
                anyhow::ensure!(
                    stride <= max_bytes,
                    "X11 frame row exceeds maximum request size"
                );
                let rows = (max_bytes / stride).min(u16::MAX as usize);
                for (i, chunk) in bytes.chunks(rows * stride).enumerate() {
                    connection
                        .put_image(
                            xproto::ImageFormat::Z_PIXMAP,
                            *window,
                            *gc,
                            u16::try_from(width)?,
                            u16::try_from(chunk.len() / stride)?,
                            0,
                            i16::try_from(i * rows)?,
                            0,
                            *depth,
                            chunk,
                        )?
                        .ignore_error();
                }
                connection.flush()?;
            }
            #[cfg(all(not(target_os = "windows"), feature = "wayland"))]
            Self::Wayland {
                globals,
                surface,
                slots,
            } => {
                // A compositor owns each submitted buffer until wl_buffer.release.
                // Keep one spare at the current size; discard other released storage.
                let mut spare = false;
                slots.retain(|slot| {
                    if slot.busy.load(Ordering::Acquire) {
                        return true;
                    }
                    if !spare && slot.width == width && slot.height == height {
                        spare = true;
                        true
                    } else {
                        false
                    }
                });
                let index = if let Some(index) =
                    slots.iter().position(|s| !s.busy.load(Ordering::Acquire))
                {
                    index
                } else {
                    slots.push(ShmSlot::new(globals, width, height)?);
                    slots.len() - 1
                };
                let slot = &slots[index];
                slot.file.write_all_at(bytes, 0)?;
                slot.busy.store(true, Ordering::Release);
                surface.attach(Some(&slot.buffer), 0, 0);
                // Damage the whole logical surface, including fractional-scale viewports.
                surface.damage(0, 0, i32::MAX, i32::MAX);
                // The window's completed_frame commits this attachment along with its viewport.
            }
        }
        Ok(())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        #[cfg(all(not(target_os = "windows"), feature = "x11"))]
        if let Self::X11 { connection, gc, .. } = self {
            let _ = connection.free_gc(*gc);
        }
    }
}

#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
pub(crate) struct ShmSlot {
    file: File,
    buffer: wl_buffer::WlBuffer,
    busy: Arc<AtomicBool>,
    width: usize,
    height: usize,
}

#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
impl ShmSlot {
    fn new(globals: &Globals, width: usize, height: usize) -> anyhow::Result<Self> {
        let len = i32::try_from(
            width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(4))
                .ok_or_else(|| anyhow::anyhow!("Wayland frame dimensions overflow"))?,
        )?;
        let path = std::env::temp_dir().join("gpui-frame-XXXXXX");
        let mut name = std::ffi::CString::new(path.as_os_str().as_bytes())?.into_bytes_with_nul();
        // mkstemp creates an exclusive owner-only file. Unlink immediately so all
        // storage disappears when the client and compositor close their descriptors.
        let fd = unsafe { libc::mkstemp(name.as_mut_ptr().cast()) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        unsafe {
            libc::unlink(name.as_ptr().cast());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        file.set_len(len as u64)?;
        let pool = globals.shm.create_pool(file.as_fd(), len, &globals.qh, ());
        let busy = Arc::new(AtomicBool::new(false));
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Argb8888,
            &globals.qh,
            busy.clone(),
        );
        pool.destroy();
        Ok(Self {
            file,
            buffer,
            busy,
            width,
            height,
        })
    }
}

#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
impl Drop for ShmSlot {
    fn drop(&mut self) {
        self.buffer.destroy()
    }
}

#[cfg(all(not(target_os = "windows"), feature = "wayland"))]
impl Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        busy: &Arc<AtomicBool>,
        _: &WaylandConnection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            busy.store(false, Ordering::Release)
        }
    }
}
