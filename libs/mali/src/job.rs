//! Job descriptors the GPU's job manager walks (JM backend, Bifrost v6).
//! Layout follows the "Job Header" and "Write Value" structs of Mesa's
//! panfrost genxml (v6). Not yet checked on hardware: `mali-probe` runs a
//! write-value job to prove submission end to end.

/// Job types of the job header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum JobType {
    Null = 1,
    WriteValue = 2,
    CacheFlush = 3,
    Compute = 4,
    Vertex = 5,
    Tiler = 7,
    Fragment = 9,
}

/// What a write-value job stores at its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum WriteValueType {
    CycleCounter = 1,
    SystemTimestamp = 2,
    Zero = 3,
    Immediate32 = 6,
    Immediate64 = 7,
}

/// Size of the job header; the payload follows it.
pub const HEADER_SIZE: usize = 32;

/// The common header of every job (32 bytes, 64-bit descriptors).
#[derive(Clone, Copy, Debug, Default)]
pub struct JobHeader {
    pub job_type: u8,
    pub barrier: bool,
    /// 1-based index of this job in its chain.
    pub index: u16,
    /// Indices of jobs in the same chain this one waits for (0 = none).
    pub dep1: u16,
    pub dep2: u16,
    /// GPU address of the next job in the chain (0 = last).
    pub next: u64,
}

impl JobHeader {
    pub fn encode(&self) -> [u8; HEADER_SIZE] {
        let mut b = [0u8; HEADER_SIZE];
        // word 0: exception status, word 1: first incomplete task, words 2-3:
        // fault pointer; the GPU writes these, they start at zero.
        let w4 = 1u32 // 64-bit descriptor
            | (self.job_type as u32 & 0x7f) << 1
            | (self.barrier as u32) << 8
            | (self.index as u32) << 16;
        let w5 = self.dep1 as u32 | (self.dep2 as u32) << 16;
        b[16..20].copy_from_slice(&w4.to_le_bytes());
        b[20..24].copy_from_slice(&w5.to_le_bytes());
        b[24..32].copy_from_slice(&self.next.to_le_bytes());
        b
    }

    /// The exception status the GPU left in a header (0 = not run yet).
    pub fn exception_status(header: &[u8]) -> u32 {
        u32::from_le_bytes(header[0..4].try_into().unwrap())
    }
}

/// A write-value job: header + payload, 56 bytes.
pub fn write_value(
    index: u16,
    address: u64,
    kind: WriteValueType,
    value: u64,
) -> [u8; HEADER_SIZE + 24] {
    let mut b = [0u8; HEADER_SIZE + 24];
    let h = JobHeader { job_type: JobType::WriteValue as u8, index, ..JobHeader::default() };
    b[..HEADER_SIZE].copy_from_slice(&h.encode());
    let p = &mut b[HEADER_SIZE..];
    p[0..8].copy_from_slice(&address.to_le_bytes());
    p[8..12].copy_from_slice(&(kind as u32).to_le_bytes());
    p[16..24].copy_from_slice(&value.to_le_bytes());
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_packs_type_index_and_next() {
        let h = JobHeader {
            job_type: JobType::WriteValue as u8,
            barrier: true,
            index: 3,
            dep1: 1,
            dep2: 2,
            next: 0x1234_5678_9abc,
        };
        let b = h.encode();
        assert_eq!(&b[..16], &[0u8; 16], "GPU-written words start at zero");
        assert_eq!(
            u32::from_le_bytes(b[16..20].try_into().unwrap()),
            1 | 2 << 1 | 1 << 8 | 3 << 16
        );
        assert_eq!(u32::from_le_bytes(b[20..24].try_into().unwrap()), 1 | 2 << 16);
        assert_eq!(u64::from_le_bytes(b[24..32].try_into().unwrap()), 0x1234_5678_9abc);
    }

    #[test]
    fn write_value_payload_follows_the_header() {
        let j = write_value(1, 0xdead_b000, WriteValueType::Immediate64, 0x4750_555f_4f4b_2100);
        assert_eq!(j.len(), 56);
        assert_eq!(u64::from_le_bytes(j[32..40].try_into().unwrap()), 0xdead_b000);
        assert_eq!(u32::from_le_bytes(j[40..44].try_into().unwrap()), 7);
        assert_eq!(u64::from_le_bytes(j[48..56].try_into().unwrap()), 0x4750_555f_4f4b_2100);
        assert_eq!(JobHeader::exception_status(&j), 0);
    }
}
