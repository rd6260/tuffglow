//! Screen capture through the wlr-screencopy Wayland protocol, which Hyprland
//! and other wlroots-style compositors provide. Frames are copied into a
//! shared memory buffer and only ever sampled in memory.

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;
use tuffglow_core::{Monitor, Rgb};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_output::{self, WlOutput},
    wl_registry::{self, WlRegistry},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

/// How long to wait for the compositor before giving up on a frame.
const TIMEOUT: Duration = Duration::from_secs(2);

pub struct Screen {
    connection: Connection,
    queue: EventQueue<Globals>,
    globals: Globals,
    buffer: Option<ShmBuffer>,
}

#[derive(Default)]
struct Globals {
    outputs: Vec<Output>,
    shm: Option<WlShm>,
    manager: Option<ZwlrScreencopyManagerV1>,
    frame: FrameState,
    outputs_changed: bool,
}

struct Output {
    global: u32,
    proxy: WlOutput,
    name: Option<String>,
    model: String,
    ready: bool,
}

#[derive(Default)]
struct FrameState {
    shm_format: Option<BufferFormat>,
    buffer_done: bool,
    ready: bool,
    failed: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct BufferFormat {
    format: wl_shm::Format,
    width: u32,
    height: u32,
    stride: u32,
}

/// A captured frame, valid until the next capture.
pub struct Frame<'a> {
    data: &'a [u8],
    format: BufferFormat,
    /// Whether bytes are stored red first (XBGR) rather than blue first (XRGB).
    red_first: bool,
}

impl Screen {
    pub fn connect() -> Result<Screen, String> {
        let connection = Connection::connect_to_env()
            .map_err(|err| format!("can't connect to the Wayland compositor: {err}"))?;
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        connection.display().get_registry(&handle, ());
        let mut globals = Globals::default();
        // The first roundtrip binds the globals, the second collects the
        // outputs' names and models.
        for _ in 0..2 {
            queue
                .roundtrip(&mut globals)
                .map_err(|err| format!("talking to the compositor: {err}"))?;
        }
        if globals.manager.is_none() {
            return Err(
                "the compositor doesn't offer wlr-screencopy, which ambient mode needs".to_owned(),
            );
        }
        if globals.shm.is_none() {
            return Err("the compositor doesn't offer shared memory buffers".to_owned());
        }
        globals.outputs_changed = false;
        Ok(Screen {
            connection,
            queue,
            globals,
            buffer: None,
        })
    }

    pub fn monitors(&self) -> Vec<Monitor> {
        self.globals
            .outputs
            .iter()
            .filter(|output| output.ready)
            .filter_map(|output| {
                Some(Monitor {
                    name: output.name.clone()?,
                    model: output.model.clone(),
                })
            })
            .collect()
    }

    /// Whether monitors were connected or disconnected since the last call.
    pub fn take_monitors_changed(&mut self) -> bool {
        std::mem::take(&mut self.globals.outputs_changed)
    }

    /// Handles events that arrived since the last call, such as monitors
    /// being plugged in, without waiting.
    pub fn poll(&mut self) -> Result<(), String> {
        self.dispatch(Duration::ZERO).map(|_| ())
    }

    pub fn capture(&mut self, monitor: &str) -> Result<Frame<'_>, String> {
        let handle = self.queue.handle();
        let output = self
            .globals
            .outputs
            .iter()
            .find(|output| output.ready && output.name.as_deref() == Some(monitor))
            .ok_or_else(|| format!("monitor {monitor} isn't connected"))?
            .proxy
            .clone();
        let manager = self.globals.manager.clone().expect("checked in connect");

        self.globals.frame = FrameState::default();
        let frame = manager.capture_output(0, &output, &handle, ());
        let result = self.copy(&frame, manager.version());
        frame.destroy();
        let format = result?;
        let buffer = self.buffer.as_ref().expect("copy allocated it");
        Ok(Frame {
            data: buffer.bytes(),
            format,
            red_first: matches!(format.format, wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888),
        })
    }

    fn copy(&mut self, frame: &ZwlrScreencopyFrameV1, version: u32) -> Result<BufferFormat, String> {
        // Wait for the buffer parameters. Version 3 marks their end with
        // buffer_done; older versions send a single buffer event.
        while !self.globals.frame.failed
            && !self.globals.frame.buffer_done
            && !(version < 3 && self.globals.frame.shm_format.is_some())
        {
            self.wait()?;
        }
        if self.globals.frame.failed {
            return Err("the compositor couldn't capture the monitor".to_owned());
        }
        let format = self
            .globals
            .frame
            .shm_format
            .ok_or("the compositor offered no shared memory buffer for capture")?;
        if !matches!(
            format.format,
            wl_shm::Format::Xrgb8888
                | wl_shm::Format::Argb8888
                | wl_shm::Format::Xbgr8888
                | wl_shm::Format::Abgr8888
        ) {
            return Err(format!("unsupported capture format {:?}", format.format));
        }

        if self.buffer.as_ref().is_none_or(|buffer| buffer.format != format) {
            let shm = self.globals.shm.as_ref().expect("checked in connect");
            self.buffer = Some(ShmBuffer::new(shm, format, &self.queue.handle())?);
        }
        frame.copy(&self.buffer.as_ref().expect("just made").buffer);
        while !self.globals.frame.ready && !self.globals.frame.failed {
            self.wait()?;
        }
        if self.globals.frame.failed {
            return Err("the compositor couldn't capture the monitor".to_owned());
        }
        Ok(format)
    }

    fn wait(&mut self) -> Result<(), String> {
        if self.dispatch(TIMEOUT)? {
            Ok(())
        } else {
            Err("the compositor didn't answer".to_owned())
        }
    }

    /// Dispatches queued events, waiting up to `timeout` for new ones.
    /// Returns whether any were handled.
    fn dispatch(&mut self, timeout: Duration) -> Result<bool, String> {
        let error = |err: &dyn std::fmt::Display| format!("talking to the compositor: {err}");
        self.connection.flush().map_err(|err| error(&err))?;
        if self.queue.dispatch_pending(&mut self.globals).map_err(|err| error(&err))? > 0 {
            return Ok(true);
        }
        let Some(guard) = self.queue.prepare_read() else {
            return Ok(self.queue.dispatch_pending(&mut self.globals).map_err(|err| error(&err))? > 0);
        };
        let mut fds = libc::pollfd {
            fd: guard.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `fds` is a valid pollfd for the duration of the call.
        let ready = unsafe { libc::poll(&mut fds, 1, timeout.as_millis() as libc::c_int) };
        if ready <= 0 {
            return Ok(false);
        }
        match guard.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(err))
                if err.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(err) => return Err(error(&err)),
        }
        Ok(self.queue.dispatch_pending(&mut self.globals).map_err(|err| error(&err))? > 0)
    }
}

impl Frame<'_> {
    /// About `columns` × `rows` pixels spread evenly over the frame.
    pub fn samples(&self, columns: u32, rows: u32) -> impl Iterator<Item = Rgb> + '_ {
        let BufferFormat {
            width,
            height,
            stride,
            ..
        } = self.format;
        let step_x = (width / columns.max(1)).max(1);
        let step_y = (height / rows.max(1)).max(1);
        let red_first = self.red_first;
        (step_y / 2..height).step_by(step_y as usize).flat_map(move |y| {
            (step_x / 2..width).step_by(step_x as usize).filter_map(move |x| {
                let at = (y * stride + x * 4) as usize;
                let pixel = self.data.get(at..at + 4)?;
                Some(if red_first {
                    Rgb::new(pixel[0], pixel[1], pixel[2])
                } else {
                    Rgb::new(pixel[2], pixel[1], pixel[0])
                })
            })
        })
    }
}

/// A shared memory buffer the compositor copies frames into.
struct ShmBuffer {
    format: BufferFormat,
    map: *mut u8,
    len: usize,
    pool: WlShmPool,
    buffer: WlBuffer,
    _fd: OwnedFd,
}

impl ShmBuffer {
    fn new(shm: &WlShm, format: BufferFormat, handle: &QueueHandle<Globals>) -> Result<ShmBuffer, String> {
        let len = format.stride as usize * format.height as usize;
        let name = c"tuffglow-capture";
        // SAFETY: plain syscalls; every result is checked before use.
        let fd = unsafe {
            let raw = libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC);
            if raw < 0 {
                return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
            }
            OwnedFd::from_raw_fd(raw)
        };
        // SAFETY: `fd` is a valid memfd we own.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) } < 0 {
            return Err(format!("ftruncate: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: mapping a memfd of exactly `len` bytes; checked below.
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if map == libc::MAP_FAILED {
            return Err(format!("mmap: {}", std::io::Error::last_os_error()));
        }
        let pool = shm.create_pool(fd.as_fd(), len as i32, handle, ());
        let buffer = pool.create_buffer(
            0,
            format.width as i32,
            format.height as i32,
            format.stride as i32,
            format.format,
            handle,
            (),
        );
        Ok(ShmBuffer {
            format,
            map: map.cast(),
            len,
            pool,
            buffer,
            _fd: fd,
        })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `map` points to `len` mapped bytes for the buffer's lifetime.
        // The compositor only writes during a copy, which we wait out.
        unsafe { std::slice::from_raw_parts(self.map, self.len) }
    }
}

impl Drop for ShmBuffer {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
        // SAFETY: unmapping exactly what `new` mapped.
        unsafe { libc::munmap(self.map.cast(), self.len) };
    }
}

impl Dispatch<WlRegistry, ()> for Globals {
    fn event(
        globals: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                "wl_output" => {
                    let proxy = registry.bind::<WlOutput, _, _>(name, version.min(4), handle, name);
                    globals.outputs.push(Output {
                        global: name,
                        proxy,
                        name: None,
                        model: String::new(),
                        ready: false,
                    });
                }
                "wl_shm" => globals.shm = Some(registry.bind(name, 1, handle, ())),
                "zwlr_screencopy_manager_v1" => {
                    globals.manager = Some(registry.bind(name, version.min(3), handle, ()))
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(index) = globals.outputs.iter().position(|o| o.global == name) {
                    let output = globals.outputs.remove(index);
                    if output.proxy.version() >= 3 {
                        output.proxy.release();
                    }
                    globals.outputs_changed = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Globals {
    fn event(
        globals: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = globals.outputs.iter_mut().find(|o| o.global == *global) else {
            return;
        };
        match event {
            wl_output::Event::Name { name } => output.name = Some(name),
            wl_output::Event::Geometry { model, .. } => output.model = model,
            wl_output::Event::Done => {
                output.ready = true;
                globals.outputs_changed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for Globals {
    fn event(
        globals: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let frame = &mut globals.frame;
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                frame.shm_format.get_or_insert(BufferFormat {
                    format,
                    width,
                    height,
                    stride,
                });
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => frame.buffer_done = true,
            zwlr_screencopy_frame_v1::Event::Ready { .. } => frame.ready = true,
            zwlr_screencopy_frame_v1::Event::Failed => frame.failed = true,
            _ => {}
        }
    }
}

delegate_noop!(Globals: ignore WlShm);
delegate_noop!(Globals: ignore WlShmPool);
delegate_noop!(Globals: ignore WlBuffer);
delegate_noop!(Globals: ZwlrScreencopyManagerV1);
