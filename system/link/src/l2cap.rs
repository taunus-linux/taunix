//! Bluetooth LE L2CAP connection-oriented channels as an ordinary byte stream (what is above it
//! does not know it is Bluetooth). No bonding: security is TLS inside. The kernel keeps packet
//! boundaries (SOCK_SEQPACKET), so reads take a whole packet into a buffer and writes are cut to
//! what the other side takes.
//!
//! UNTESTED ON HARDWARE (docs/COMPANION.md 1.2, the spike): see system/link/README.md.
mod sys;

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use sys::{
    address, bind, check, nonblocking, options, receive_mtu, socket, SockaddrL2, BT_SNDMTU,
    MIN_MTU, PSM_RANGE, SOL_BLUETOOTH,
};
pub use sys::{BDADDR_LE_PUBLIC, BDADDR_LE_RANDOM};
use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

// the fd is owned by the AsyncFd for its whole life, which the newer unsafe `register` asks for
#[allow(deprecated)]
fn async_fd<T: AsRawFd>(fd: T) -> io::Result<AsyncFd<T>> {
    AsyncFd::new(fd)
}

pub struct Listener {
    fd: AsyncFd<OwnedFd>,
    pub psm: u16,
}

impl Listener {
    pub fn bind() -> io::Result<Listener> {
        let fd = socket()?;
        options(fd.as_raw_fd())?;
        let mut last = io::Error::from(io::ErrorKind::AddrInUse);
        for psm in PSM_RANGE {
            match bind(fd.as_raw_fd(), &address([0; 6], BDADDR_LE_PUBLIC, psm)) {
                Ok(()) => {
                    receive_mtu(fd.as_raw_fd());
                    check(unsafe { libc::listen(fd.as_raw_fd(), 4) })?;
                    nonblocking(fd.as_raw_fd())?;
                    return Ok(Listener { fd: async_fd(fd)?, psm });
                }
                Err(e) if e.kind() == io::ErrorKind::AddrInUse => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    pub async fn accept(&self) -> io::Result<Stream> {
        loop {
            let mut ready = self.fd.readable().await?;
            let r = ready.try_io(|fd| {
                let n = check(unsafe {
                    libc::accept4(
                        fd.as_raw_fd(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                    )
                })?;
                Ok(unsafe { OwnedFd::from_raw_fd(n) })
            });
            if let Ok(fd) = r {
                return Stream::new(fd?);
            }
        }
    }
}

/// A file descriptor with whole-packet reads and writes.
struct Raw(OwnedFd);

impl AsRawFd for Raw {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

impl Read for &Raw {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::recv(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }
}

impl Write for &Raw {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = unsafe {
            libc::send(self.0.as_raw_fd(), buf.as_ptr().cast(), buf.len(), libc::MSG_NOSIGNAL)
        };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Stream {
    fd: AsyncFd<Raw>,
    /// the largest packet the other side takes
    mtu: usize,
    packet: Vec<u8>,
    /// of `packet`: what is not yet given out
    at: usize,
    len: usize,
}

impl Stream {
    fn new(fd: OwnedFd) -> io::Result<Stream> {
        let mut mtu: u16 = 0;
        let mut size = 2 as libc::socklen_t;
        let r = unsafe {
            libc::getsockopt(
                fd.as_raw_fd(),
                SOL_BLUETOOTH,
                BT_SNDMTU,
                (&mut mtu as *mut u16).cast(),
                &mut size,
            )
        };
        let mtu = if r == 0 { (mtu as usize).max(MIN_MTU) } else { MIN_MTU };
        Ok(Stream { fd: async_fd(Raw(fd))?, mtu, packet: vec![0; 65536], at: 0, len: 0 })
    }

    /// Connect to a device (the phone's side: the test client).
    pub fn connect(bdaddr: [u8; 6], bdaddr_type: u8, psm: u16) -> io::Result<Stream> {
        let fd = socket()?;
        options(fd.as_raw_fd())?;
        bind(fd.as_raw_fd(), &address([0; 6], BDADDR_LE_PUBLIC, 0))?;
        receive_mtu(fd.as_raw_fd());
        let a = address(bdaddr, bdaddr_type, psm);
        check(unsafe {
            libc::connect(
                fd.as_raw_fd(),
                &a as *const SockaddrL2 as *const libc::sockaddr,
                std::mem::size_of::<SockaddrL2>() as u32,
            )
        })?;
        nonblocking(fd.as_raw_fd())?;
        Stream::new(fd)
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context,
        out: &mut ReadBuf,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        while this.at == this.len {
            let mut ready = ready!(this.fd.poll_read_ready(cx))?;
            match ready.try_io(|fd| fd.get_ref().read(&mut this.packet)) {
                Ok(Ok(n)) => {
                    (this.at, this.len) = (0, n);
                    if n == 0 {
                        return Poll::Ready(Ok(()));
                    }
                }
                Ok(Err(e)) => return Poll::Ready(Err(e)),
                Err(_) => {}
            }
        }
        let n = out.remaining().min(this.len - this.at);
        out.put_slice(&this.packet[this.at..this.at + n]);
        this.at += n;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context, buf: &[u8]) -> Poll<io::Result<usize>> {
        let n = buf.len().min(self.mtu);
        loop {
            let mut ready = ready!(self.fd.poll_write_ready(cx))?;
            if let Ok(r) = ready.try_io(|fd| fd.get_ref().write(&buf[..n])) {
                return Poll::Ready(r);
            }
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
        unsafe { libc::shutdown(self.fd.get_ref().as_raw_fd(), libc::SHUT_WR) };
        Poll::Ready(Ok(()))
    }
}

/// "AA:BB:CC:DD:EE:FF" as the kernel wants it.
pub fn parse_bdaddr(s: &str) -> Option<[u8; 6]> {
    let mut out = [0u8; 6];
    let mut parts = s.split(':');
    for b in out.iter_mut().rev() {
        let p = parts.next()?;
        *b = u8::from_str_radix(p, 16).ok().filter(|_| p.len() == 2)?;
    }
    parts.next().is_none().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(parse_bdaddr("01:23:45:67:89:AB"), Some([0xab, 0x89, 0x67, 0x45, 0x23, 0x01]));
        assert_eq!(parse_bdaddr("01:23"), None);
        // the layout the kernel reads
        assert_eq!(std::mem::size_of::<SockaddrL2>(), 14);
    }
}
