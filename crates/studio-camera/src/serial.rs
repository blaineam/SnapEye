//! A serial port as a byte stream for [`crate::visca::StreamTransport`] (RS-232/RS-422 VISCA).
//!
//! Unix: `open(2)` plus `termios` raw mode, 8N1, read timeout of a tenth of a second (`VMIN=0`,
//! `VTIME=1`). Windows: `CreateFile` plus `SetCommState`/`SetCommTimeouts`. Tested through a
//! pseudo-terminal pair on Unix (a real driver, line discipline included); the Windows half is
//! compile-checked, and a real adapter with a real camera is a manual check.

use std::io::{self, Read, Write};

use crate::control::*;
use crate::visca::{StreamTransport, ViscaCamera};

/// Baud rates VISCA cameras use.
pub const BAUDS: [u32; 3] = [9600, 38400, 115200];

pub struct SerialPort {
    #[cfg(unix)]
    file: std::fs::File,
    #[cfg(windows)]
    file: std::fs::File,
}

impl Read for SerialPort {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.file.read(b)
    }
}

impl Write for SerialPort {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.file.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(unix)]
fn speed(baud: u32) -> Option<libc::speed_t> {
    Some(match baud {
        9600 => libc::B9600,
        19200 => libc::B19200,
        38400 => libc::B38400,
        57600 => libc::B57600,
        115200 => libc::B115200,
        _ => return None,
    })
}

#[cfg(unix)]
impl SerialPort {
    pub fn open(path: &str, baud: u32) -> Result<SerialPort> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let sp =
            speed(baud).ok_or_else(|| CamError::Io(format!("unsupported baud rate {baud}")))?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(path)
            .map_err(|e| CamError::Io(format!("{path}: {e}")))?;
        let fd = file.as_raw_fd();
        // SAFETY: `t` is a plain C struct filled by tcgetattr before use; `fd` is open.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut t) != 0 {
                return Err(CamError::Io(format!(
                    "{path}: not a serial port ({})",
                    io::Error::last_os_error()
                )));
            }
            libc::cfmakeraw(&mut t);
            t.c_cflag |= libc::CLOCAL | libc::CREAD | libc::CS8;
            t.c_cflag &= !(libc::PARENB | libc::CSTOPB);
            libc::cfsetispeed(&mut t, sp);
            libc::cfsetospeed(&mut t, sp);
            t.c_cc[libc::VMIN] = 0;
            t.c_cc[libc::VTIME] = 1;
            if libc::tcsetattr(fd, libc::TCSANOW, &t) != 0 {
                return Err(CamError::Io(format!(
                    "{path}: {}",
                    io::Error::last_os_error()
                )));
            }
        }
        Ok(SerialPort { file })
    }
}

#[cfg(windows)]
impl SerialPort {
    /// `path` is a name like `COM3`.
    pub fn open(path: &str, baud: u32) -> Result<SerialPort> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Devices::Communication::{
            GetCommState, SetCommState, SetCommTimeouts, COMMTIMEOUTS, DCB, NOPARITY, ONESTOPBIT,
        };
        use windows::Win32::Foundation::HANDLE;
        let full = if path.starts_with(r"\\.\") {
            path.to_string()
        } else {
            format!(r"\\.\{path}")
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&full)
            .map_err(|e| CamError::Io(format!("{path}: {e}")))?;
        let h = HANDLE(file.as_raw_handle());
        let fail = |e: windows::core::Error| CamError::Io(format!("{path}: {e}"));
        // SAFETY: `h` is an open serial handle owned by `file`; the structs are plain data.
        unsafe {
            let mut dcb = DCB {
                DCBlength: std::mem::size_of::<DCB>() as u32,
                ..Default::default()
            };
            GetCommState(h, &mut dcb).map_err(fail)?;
            dcb.BaudRate = baud;
            dcb.ByteSize = 8;
            dcb.Parity = NOPARITY;
            dcb.StopBits = ONESTOPBIT;
            SetCommState(h, &dcb).map_err(fail)?;
            // Return after 100 ms with whatever has arrived (0 bytes means nothing).
            let t = COMMTIMEOUTS {
                ReadIntervalTimeout: u32::MAX,
                ReadTotalTimeoutMultiplier: u32::MAX,
                ReadTotalTimeoutConstant: 100,
                WriteTotalTimeoutMultiplier: 0,
                WriteTotalTimeoutConstant: 1000,
            };
            SetCommTimeouts(h, &t).map_err(fail)?;
        }
        Ok(SerialPort { file })
    }
}

/// A VISCA camera on a serial port. Cameras on a daisy chain pick their address with
/// [`ViscaCamera::with_address`].
pub fn visca_serial(path: &str, baud: u32) -> Result<ViscaCamera<StreamTransport<SerialPort>>> {
    Ok(ViscaCamera::new(StreamTransport::new(
        SerialPort::open(path, baud)?,
        path,
    )))
}
