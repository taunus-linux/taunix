//! The socket calls behind [`super`]: constants and address layout of the kernel's L2CAP.
use std::io;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};

const AF_BLUETOOTH: i32 = 31;
const BTPROTO_L2CAP: i32 = 0;
pub(super) const SOL_BLUETOOTH: i32 = 274;
const BT_SECURITY: i32 = 4;
const BT_SECURITY_LOW: u8 = 1;
pub(super) const BT_SNDMTU: i32 = 12;
const BT_RCVMTU: i32 = 13;
pub const BDADDR_LE_PUBLIC: u8 = 1;
pub const BDADDR_LE_RANDOM: u8 = 2;
/// Dynamic LE PSMs (0x80..=0xff) need no privilege.
pub(super) const PSM_RANGE: std::ops::RangeInclusive<u16> = 0x00c0..=0x00ff;
const RCV_MTU: u16 = 4096;
pub(super) const MIN_MTU: usize = 23;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct SockaddrL2 {
    family: u16,
    /// little endian
    psm: u16,
    /// the address, last byte first
    bdaddr: [u8; 6],
    cid: u16,
    bdaddr_type: u8,
}

pub(super) fn address(bdaddr: [u8; 6], bdaddr_type: u8, psm: u16) -> SockaddrL2 {
    SockaddrL2 { family: AF_BLUETOOTH as u16, psm: psm.to_le(), bdaddr, cid: 0, bdaddr_type }
}

pub(super) fn check(r: i32) -> io::Result<i32> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

pub(super) fn socket() -> io::Result<OwnedFd> {
    let fd = check(unsafe {
        libc::socket(AF_BLUETOOTH, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, BTPROTO_L2CAP)
    })?;
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn set<T>(fd: RawFd, option: i32, value: &T) -> io::Result<()> {
    check(unsafe {
        libc::setsockopt(
            fd,
            SOL_BLUETOOTH,
            option,
            value as *const T as *const libc::c_void,
            std::mem::size_of::<T>() as u32,
        )
    })?;
    Ok(())
}

pub(super) fn bind(fd: RawFd, a: &SockaddrL2) -> io::Result<()> {
    check(unsafe {
        libc::bind(
            fd,
            a as *const SockaddrL2 as *const libc::sockaddr,
            std::mem::size_of::<SockaddrL2>() as u32,
        )
    })?;
    Ok(())
}

pub(super) fn nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = check(unsafe { libc::fcntl(fd, libc::F_GETFL) })?;
    check(unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) })?;
    Ok(())
}

pub(super) fn options(fd: RawFd) -> io::Result<()> {
    // struct bt_security { level, key_size }: no pairing asked for
    set(fd, BT_SECURITY, &[BT_SECURITY_LOW, 0u8])
}

/// Only on a socket already bound to an LE address (EINVAL before); older kernels do not have it.
pub(super) fn receive_mtu(fd: RawFd) {
    if let Err(e) = set(fd, BT_RCVMTU, &RCV_MTU) {
        eprintln!("taunus-linkd: L2CAP receive MTU: {e}");
    }
}
