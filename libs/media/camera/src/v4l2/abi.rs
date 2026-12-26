//! Ioctl numbers and struct layouts, as in linux/videodev2.h and linux/v4l2-subdev.h on 64-bit
//! Linux.
use std::fs::File;
use std::os::fd::AsRawFd;

pub(super) const fn iowr(nr: u32, size: usize) -> libc::c_ulong {
    ((3u32 << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | nr) as libc::c_ulong
}
pub(super) const fn iow(nr: u32, size: usize) -> libc::c_ulong {
    ((1u32 << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | nr) as libc::c_ulong
}

pub(super) const VIDIOC_S_FMT: libc::c_ulong = iowr(5, std::mem::size_of::<Format>());
pub(super) const VIDIOC_REQBUFS: libc::c_ulong = iowr(8, std::mem::size_of::<RequestBuffers>());
pub(super) const VIDIOC_QUERYBUF: libc::c_ulong = iowr(9, std::mem::size_of::<Buffer>());
pub(super) const VIDIOC_QBUF: libc::c_ulong = iowr(15, std::mem::size_of::<Buffer>());
pub(super) const VIDIOC_DQBUF: libc::c_ulong = iowr(17, std::mem::size_of::<Buffer>());
pub(super) const VIDIOC_STREAMON: libc::c_ulong = iow(18, 4);
pub(super) const VIDIOC_STREAMOFF: libc::c_ulong = iow(19, 4);
pub(super) const VIDIOC_G_CTRL: libc::c_ulong = iowr(27, 8);
pub(super) const VIDIOC_S_CTRL: libc::c_ulong = iowr(28, 8);
pub(super) const VIDIOC_QUERYCTRL: libc::c_ulong = iowr(36, std::mem::size_of::<QueryCtrl>());
pub(super) const VIDIOC_SUBDEV_S_FMT: libc::c_ulong = iowr(5, std::mem::size_of::<SubdevFormat>());

pub(super) const CAPTURE_MPLANE: u32 = 9;
pub(super) const MEMORY_MMAP: u32 = 1;
pub(super) const SUBDEV_ACTIVE: u32 = 1;
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct PlaneFormat {
    pub(super) sizeimage: u32,
    pub(super) bytesperline: u32,
    pub(super) reserved: [u16; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct PixFormatMplane {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixelformat: u32,
    pub(super) field: u32,
    pub(super) colorspace: u32,
    pub(super) plane_fmt: [PlaneFormat; 8],
    pub(super) num_planes: u8,
    pub(super) flags: u8,
    pub(super) ycbcr_enc: u8,
    pub(super) quantization: u8,
    pub(super) xfer_func: u8,
    pub(super) reserved: [u8; 7],
}

#[repr(C)]
pub(super) union FormatUnion {
    pub(super) pix_mp: PixFormatMplane,
    pub(super) raw: [u8; 200],
    _align: [u64; 25],
}

#[repr(C)]
pub(super) struct Format {
    pub(super) type_: u32,
    pub(super) fmt: FormatUnion,
}

#[repr(C)]
pub(super) struct RequestBuffers {
    pub(super) count: u32,
    pub(super) type_: u32,
    pub(super) memory: u32,
    pub(super) capabilities: u32,
    pub(super) flags: u8,
    pub(super) reserved: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub(super) bytesused: u32,
    pub(super) length: u32,
    pub(super) m: u64, // mem_offset (u32) / userptr / fd
    pub(super) data_offset: u32,
    pub(super) reserved: [u32; 11],
}

#[repr(C)]
pub(super) struct Buffer {
    pub(super) index: u32,
    pub(super) type_: u32,
    pub(super) bytesused: u32,
    pub(super) flags: u32,
    pub(super) field: u32,
    pub(super) timestamp: libc::timeval,
    pub(super) timecode: [u32; 4],
    pub(super) sequence: u32,
    pub(super) memory: u32,
    pub(super) m: u64, // offset / userptr / planes pointer / fd
    pub(super) length: u32,
    pub(super) reserved2: u32,
    pub(super) request_fd: u32,
}

#[repr(C)]
pub(super) struct MbusFrameFmt {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) code: u32,
    pub(super) field: u32,
    pub(super) colorspace: u32,
    pub(super) ycbcr_enc: u16,
    pub(super) quantization: u16,
    pub(super) xfer_func: u16,
    pub(super) flags: u16,
    pub(super) reserved: [u16; 10],
}

#[repr(C)]
pub(super) struct SubdevFormat {
    pub(super) which: u32,
    pub(super) pad: u32,
    pub(super) format: MbusFrameFmt,
    pub(super) stream: u32,
    pub(super) reserved: [u32; 7],
}

#[repr(C)]
pub(super) struct Control {
    pub(super) id: u32,
    pub(super) value: i32,
}

#[repr(C)]
pub(super) struct QueryCtrl {
    pub(super) id: u32,
    pub(super) type_: u32,
    pub(super) name: [u8; 32],
    pub(super) minimum: i32,
    pub(super) maximum: i32,
    pub(super) step: i32,
    pub(super) default_value: i32,
    pub(super) flags: u32,
    pub(super) reserved: [u32; 2],
}

pub(super) fn zeroed<T>() -> T {
    unsafe { std::mem::zeroed() }
}

pub(super) fn ioctl<T>(f: &File, req: libc::c_ulong, arg: &mut T) -> std::io::Result<()> {
    loop {
        if unsafe { libc::ioctl(f.as_raw_fd(), req as _, arg as *mut T) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_kernel() {
        assert_eq!(std::mem::size_of::<Format>(), 208);
        assert_eq!(std::mem::size_of::<PixFormatMplane>(), 192);
        assert_eq!(std::mem::size_of::<RequestBuffers>(), 20);
        assert_eq!(std::mem::size_of::<Plane>(), 64);
        assert_eq!(std::mem::size_of::<Buffer>(), 88);
        assert_eq!(std::mem::size_of::<SubdevFormat>(), 88);
        assert_eq!(std::mem::size_of::<QueryCtrl>(), 68);
        assert_eq!(VIDIOC_S_FMT, 0xc0d0_5605);
        assert_eq!(VIDIOC_DQBUF, 0xc058_5611);
        assert_eq!(VIDIOC_SUBDEV_S_FMT, 0xc058_5605);
        assert_eq!(VIDIOC_STREAMON, 0x4004_5612);
    }
}
