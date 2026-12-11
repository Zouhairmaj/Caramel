use crc::{CRC_32_MPEG_2, Crc, Table};

pub mod dovi_rpu;
pub mod extension_metadata;
pub mod generate;
pub mod profiles;
pub mod rpu_data_header;
pub mod rpu_data_mapping;
pub mod rpu_data_nlq;
pub mod vdr_dm_data;

pub mod utils;

static CRC32_INSTANCE: Crc<u32, Table<16>> = Crc::<u32, Table<16>>::new(&CRC_32_MPEG_2);

pub const NUM_COMPONENTS: usize = 3;

pub(crate) const MMR_MAX_COEFFS: usize = 7;
pub(crate) const NLQ_NUM_PIVOTS: usize = 2;

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum ConversionMode {
    #[default]
    Lossless = 0,
    ToMel,
    To81,
    To84,
    To81MappingPreserved,
}

/// Caramel patch: most leading zero bits of an Exp-Golomb code read from an RPU. No field of
/// the format needs more than 32 bits, and a larger value cannot be written back with a
/// bounded amount of memory.
pub(crate) const MAX_EXP_GOLOMB_LEADING_ZEROES: u32 = 31;

/// Caramel patch: Exp-Golomb reads that refuse a code longer than any RPU field, in place of
/// the reader's own `read_ue` / `read_se`, which accept (and overflow on) any length.
pub(crate) trait BoundedExpGolomb {
    fn read_ue_bounded(&mut self) -> std::io::Result<u64>;

    fn read_se_bounded(&mut self) -> std::io::Result<i64> {
        self.read_ue_bounded().map(|code_num| {
            let magnitude = code_num.div_ceil(2) as i64;
            if code_num % 2 == 0 {
                -magnitude
            } else {
                magnitude
            }
        })
    }
}

impl BoundedExpGolomb for bitvec_helpers::bitstream_io_reader::BsIoSliceReader<'_> {
    fn read_ue_bounded(&mut self) -> std::io::Result<u64> {
        let mut leading_zeroes = 0;
        while !self.read_bit()? {
            leading_zeroes += 1;
            if leading_zeroes > MAX_EXP_GOLOMB_LEADING_ZEROES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Exp-Golomb code longer than any RPU field",
                ));
            }
        }
        if leading_zeroes == 0 {
            return Ok(0);
        }
        self.read_var::<u64>(leading_zeroes)
            .map(|suffix| suffix + (1 << leading_zeroes) - 1)
    }
}

#[inline(always)]
fn compute_crc32(data: &[u8]) -> u32 {
    CRC32_INSTANCE.checksum(data)
}

impl From<u8> for ConversionMode {
    fn from(mode: u8) -> ConversionMode {
        match mode {
            0 => ConversionMode::Lossless,
            1 => ConversionMode::ToMel,
            2 | 3 => ConversionMode::To81,
            4 => ConversionMode::To84,
            _ => ConversionMode::Lossless,
        }
    }
}

impl std::fmt::Display for ConversionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConversionMode::Lossless => write!(f, "Lossless"),
            ConversionMode::ToMel => write!(f, "To MEL"),
            ConversionMode::To81 => write!(f, "To 8.1"),
            ConversionMode::To84 => write!(f, "To 8.4"),
            ConversionMode::To81MappingPreserved => {
                write!(f, "To 8.1, preserving the mapping metadata")
            }
        }
    }
}
