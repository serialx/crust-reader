#![allow(unsafe_code)]
//! Allocation-free streaming inflate; the caller owns state and output history.
use core::mem::MaybeUninit;
use miniz_oxide::inflate::core::{
    decompress, decompress_segmented, decompress_with_limit, inflate_flags, DecompressorOxide,
    FastTables, HuffmanStorage, SmallTables,
};
use miniz_oxide::inflate::TINFLStatus;

pub use miniz_oxide::inflate::core::{WINDOW_SEGMENTS, WINDOW_SEGMENT_BYTES};

pub use miniz_oxide::update_adler32;

pub type InflateState = DecoderState<FastTables>;
pub type SmallInflateState = DecoderState<SmallTables>;

pub struct DecoderState<T: HuffmanStorage> {
    decoder: DecompressorOxide<T>,
    zlib_wrapped: bool,
}

impl<T: HuffmanStorage> DecoderState<T> {
    /// # Safety
    /// `state` must point to aligned, writable storage for one Self, exclusively
    /// borrowed during initialization and subsequent decoding.
    pub unsafe fn init_in_place(state: *mut Self, zlib_wrapped: bool) {
        // The raw caller supplies the same aligned and exclusive slot.
        Self::initialize(&mut *state.cast::<MaybeUninit<Self>>(), zlib_wrapped);
    }

    /// Initialize caller storage without placing a decoder on the task stack.
    pub fn initialize(slot: &mut MaybeUninit<Self>, zlib_wrapped: bool) -> &mut Self {
        // SAFETY: slot supplies all the bytes of one exclusively borrowed decoder.
        unsafe { slot.as_mut_ptr().write_bytes(0, 1) };
        // SAFETY: pinned miniz_oxide 0.9.1 contains only integers, integer arrays and a
        // fieldless State enum whose Start discriminant is zero. The sealed
        // table policies contain only integer arrays. All-zero is
        // its Default representation, and false is a valid wrapper flag.
        let state = unsafe { slot.assume_init_mut() };
        state.decoder.init();
        state.zlib_wrapped = zlib_wrapped;
        state
    }

    pub fn step(
        &mut self,
        input: &[u8],
        more_input: bool,
        output: &mut [u8],
        out_pos: usize,
        wrapping_window: bool,
    ) -> (i32, usize, usize) {
        self.step_with_limit(
            input,
            more_input,
            output,
            out_pos,
            wrapping_window,
            usize::MAX,
        )
    }

    /// PNG cover conversion still consumes the zlib wrapper but skips its checksum.
    pub(crate) fn step_cover(
        &mut self,
        input: &[u8],
        more_input: bool,
        output: &mut [u8],
        out_pos: usize,
    ) -> (i32, usize, usize) {
        let mut flags =
            inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER | inflate_flags::TINFL_FLAG_IGNORE_ADLER32;
        if more_input {
            flags |= inflate_flags::TINFL_FLAG_HAS_MORE_INPUT;
        }
        let (status, consumed, produced) =
            decompress(&mut self.decoder, input, output, out_pos, flags);
        (wire_status(status), consumed, produced)
    }

    pub fn step_with_limit(
        &mut self,
        input: &[u8],
        more_input: bool,
        output: &mut [u8],
        out_pos: usize,
        wrapping_window: bool,
        out_max: usize,
    ) -> (i32, usize, usize) {
        let flags = if self.zlib_wrapped {
            inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER
        } else {
            0
        } | if more_input {
            inflate_flags::TINFL_FLAG_HAS_MORE_INPUT
        } else {
            0
        } | if wrapping_window {
            0
        } else {
            inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF
        };
        let (status, consumed, produced) = if out_max == usize::MAX {
            decompress(&mut self.decoder, input, output, out_pos, flags)
        } else {
            decompress_with_limit(&mut self.decoder, input, output, out_pos, out_max, flags)
        };
        (wire_status(status), consumed, produced)
    }
}

impl SmallInflateState {
    pub fn step_segmented(
        &mut self,
        input: &[u8],
        more_input: bool,
        output: [&mut [u8; WINDOW_SEGMENT_BYTES]; WINDOW_SEGMENTS],
        out_pos: usize,
        out_max: usize,
    ) -> (i32, usize, usize) {
        let flags = if self.zlib_wrapped {
            inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER
        } else {
            0
        } | if more_input {
            inflate_flags::TINFL_FLAG_HAS_MORE_INPUT
        } else {
            0
        };
        let (status, consumed, produced) =
            decompress_segmented(&mut self.decoder, input, output, out_pos, out_max, flags);
        (wire_status(status), consumed, produced)
    }
}

fn wire_status(status: TINFLStatus) -> i32 {
    match status {
        TINFLStatus::NeedsMoreInput => 0,
        TINFLStatus::Done => 1,
        TINFLStatus::HasMoreOutput => 2,
        error => error as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_fits_tinfl_budget() {
        assert_eq!(
            core::mem::size_of::<InflateState>(),
            if cfg!(target_pointer_width = "64") {
                3728
            } else {
                3720
            }
        );
        assert!(core::mem::size_of::<SmallInflateState>() <= 1088);
    }

    #[test]
    fn malformed_input_stays_bounded_in_both_output_modes() {
        exercise_mutations::<FastTables>();
        exercise_mutations::<SmallTables>();
    }

    fn exercise_mutations<T: HuffmanStorage>() {
        let mut random = 0x6001_u32;
        let mut storage = MaybeUninit::<DecoderState<T>>::uninit();
        let mut input = [0_u8; 64];
        let mut output = [0_u8; 32768];
        for case in 0..50000 {
            for byte in &mut input {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                *byte = random as u8;
            }
            let length = (random as usize) % (input.len() + 1);
            for wrapping in [false, true] {
                for wrapped in [false, true] {
                    let state = DecoderState::<T>::initialize(&mut storage, wrapped);
                    let chunk = [1, 7, 64][case % 3];
                    let mut used = 0;
                    let mut position = 0;
                    for _ in 0..256 {
                        let end = (used + chunk).min(length);
                        let (status, consumed, produced) = state.step(
                            &input[used..end],
                            end != length,
                            &mut output,
                            position,
                            wrapping,
                        );
                        assert!(consumed <= end - used);
                        assert!(produced <= output.len() - position);
                        used += consumed;
                        position += produced;
                        if status < 0 || status == 1 || consumed + produced == 0 {
                            break;
                        }
                        if position == output.len() {
                            if !wrapping {
                                break;
                            }
                            position = 0;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn caller_storage_can_be_reinitialized() {
        let mut storage = MaybeUninit::<InflateState>::uninit();
        for wrapped in [false, true, false] {
            let state = InflateState::initialize(&mut storage, wrapped);
            let input: &[u8] = if wrapped {
                &[0x78, 0x9c, 3, 0, 0, 0, 0, 1]
            } else {
                &[3, 0]
            };
            let mut output = [0; 1];
            assert_eq!(
                state.step(input, false, &mut output, 0, false),
                (1, input.len(), 0)
            );
        }
    }

    #[test]
    fn distinguishes_input_output_and_checksum_errors() {
        let mut storage = MaybeUninit::<InflateState>::uninit();
        let state = InflateState::initialize(&mut storage, true);
        let mut output = [0; 1];
        assert_eq!(state.step(&[], true, &mut output, 0, false).0, 0);
        assert_eq!(
            state
                .step(
                    &[0x78, 0x9c, 3, 0, 0, 0, 0, 2],
                    false,
                    &mut output,
                    0,
                    false
                )
                .0,
            -2
        );
        let state = InflateState::initialize(&mut storage, false);
        assert_eq!(state.step(&[], false, &mut output, 0, false).0, -4);
    }
}
