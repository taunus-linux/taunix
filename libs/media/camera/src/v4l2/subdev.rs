//! Device nodes and sub-devices: pad formats and controls.
use super::abi::*;
use std::fs::File;
use std::path::{Path, PathBuf};

pub(super) fn open(path: &Path) -> Result<File, String> {
    // std opens with O_CLOEXEC
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The /dev node of the video4linux device (video* or v4l-subdev*) called `name`.
pub fn node_named(sys: &Path, prefix: &str, name: &str) -> Option<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(sys)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .filter(|e| std::fs::read_to_string(e.path().join("name")).is_ok_and(|n| n.trim() == name))
        .map(|e| PathBuf::from("/dev").join(e.file_name()))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// A sub-device: one entity of the pipeline (sensor, receiver).
pub struct Subdev {
    file: File,
}

impl Subdev {
    pub fn open(path: &Path) -> Result<Subdev, String> {
        Ok(Subdev { file: open(path)? })
    }

    pub fn set_format(&self, pad: u32, width: u32, height: u32, code: u32) -> Result<(), String> {
        let mut f: SubdevFormat = zeroed();
        f.which = SUBDEV_ACTIVE;
        f.pad = pad;
        f.format.width = width;
        f.format.height = height;
        f.format.code = code;
        ioctl(&self.file, VIDIOC_SUBDEV_S_FMT, &mut f)
            .map_err(|e| format!("pad {pad} format: {e}"))?;
        if (f.format.width, f.format.height, f.format.code) != (width, height, code) {
            return Err(format!(
                "pad {pad} took {}x{} code {:#x}",
                f.format.width, f.format.height, f.format.code
            ));
        }
        Ok(())
    }

    /// (minimum, maximum, default) of a control, None when the device has none.
    pub fn range(&self, id: u32) -> Option<(i32, i32, i32)> {
        let mut q: QueryCtrl = zeroed();
        q.id = id;
        ioctl(&self.file, VIDIOC_QUERYCTRL, &mut q).ok()?;
        Some((q.minimum, q.maximum, q.default_value))
    }

    pub fn get(&self, id: u32) -> Option<i32> {
        let mut c = Control { id, value: 0 };
        ioctl(&self.file, VIDIOC_G_CTRL, &mut c).ok()?;
        Some(c.value)
    }

    pub fn set(&self, id: u32, value: i32) -> std::io::Result<()> {
        let mut c = Control { id, value };
        ioctl(&self.file, VIDIOC_S_CTRL, &mut c)
    }
}
