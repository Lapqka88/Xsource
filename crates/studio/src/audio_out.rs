//! Non-blocking double-buffered stereo PCM audio output (Windows winmm backend, no-op elsewhere).
use xsource::{Camera, Scene, sim::Simulation};
type Clips = std::collections::BTreeMap<String, std::sync::Arc<xsource::audio::AudioClip>>;

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::c_void;

    const SAMPLE_RATE: u32 = 44_100;
    const CHANNELS: u16 = 2;
    const FRAMES_PER_BUF: usize = 2048;
    const SAMPLES_PER_BUF: usize = FRAMES_PER_BUF * CHANNELS as usize;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_MAPPER: u32 = u32::MAX;
    const WHDR_DONE: u32 = 0x0000_0001;

    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(
            phwo: *mut *mut c_void,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveOutPrepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutUnprepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutWrite(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutReset(hwo: *mut c_void) -> u32;
        fn waveOutClose(hwo: *mut c_void) -> u32;
    }

    struct Slot {
        hdr: Box<WaveHdr>,
        pcm: Box<[i16]>,
        prepared: bool,
        submitted: bool,
    }

    pub struct AudioOutput {
        handle: *mut c_void,
        slots: [Slot; 2],
    }

    // SAFETY: handle and heap-pinned slots are only accessed on the main UI thread.
    unsafe impl Send for AudioOutput {}

    impl AudioOutput {
        pub fn new() -> Self {
            let fmt = WaveFormatEx {
                w_format_tag: WAVE_FORMAT_PCM,
                n_channels: CHANNELS,
                n_samples_per_sec: SAMPLE_RATE,
                n_avg_bytes_per_sec: SAMPLE_RATE * CHANNELS as u32 * 2,
                n_block_align: CHANNELS * 2,
                w_bits_per_sample: 16,
                cb_size: 0,
            };
            let mut handle: *mut c_void = std::ptr::null_mut();
            // SAFETY: fmt points to a valid initialized WAVEFORMATEX for the call duration.
            let rc = unsafe { waveOutOpen(&mut handle, WAVE_MAPPER, &fmt, 0, 0, 0) };
            if rc != 0 {
                handle = std::ptr::null_mut();
            }

            let make_slot = || {
                let mut pcm = vec![0i16; SAMPLES_PER_BUF].into_boxed_slice();
                let hdr = Box::new(WaveHdr {
                    lp_data: pcm.as_mut_ptr().cast(),
                    dw_buffer_length: (SAMPLES_PER_BUF * 2) as u32,
                    dw_bytes_recorded: 0,
                    dw_user: 0,
                    dw_flags: 0,
                    dw_loops: 0,
                    lp_next: std::ptr::null_mut(),
                    reserved: 0,
                });
                Slot {
                    hdr,
                    pcm,
                    prepared: false,
                    submitted: false,
                }
            };
            let mut slots = [make_slot(), make_slot()];
            if !handle.is_null() {
                for slot in &mut slots {
                    // SAFETY: slot.hdr and slot.pcm are heap-allocated and stay pinned while prepared.
                    let pr = unsafe {
                        waveOutPrepareHeader(handle, slot.hdr.as_mut(), size_of::<WaveHdr>() as u32)
                    };
                    slot.prepared = pr == 0;
                }
            }
            Self { handle, slots }
        }

        pub fn pump(&mut self, sim: &mut Simulation, scene: &Scene, cam: &Camera) {
            self.mix(&mut sim.audio, &scene.audio_clips, cam);
        }
        pub fn mix(&mut self, audio: &mut xsource::audio::AudioMixer, clips: &Clips, cam: &Camera) {
            if self.handle.is_null() {
                audio.external_pull = false;
                return;
            }
            audio.external_pull = true;
            let right = cam.right();
            for slot in &mut self.slots {
                if !slot.prepared {
                    continue;
                }
                let ready = !slot.submitted || (slot.hdr.dw_flags & WHDR_DONE != 0);
                if !ready {
                    continue;
                }
                slot.pcm.fill(0);
                audio.mix_stereo_i16(clips, cam.pos, right, SAMPLE_RATE, &mut slot.pcm);
                slot.hdr.dw_flags &= !WHDR_DONE;
                // SAFETY: slot.hdr was prepared for this handle and slot.pcm remains live and pinned.
                let rc = unsafe {
                    waveOutWrite(self.handle, slot.hdr.as_mut(), size_of::<WaveHdr>() as u32)
                };
                slot.submitted = rc == 0;
            }
        }
    }

    impl Drop for AudioOutput {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: stop playback before unpreparing headers and closing the device handle.
                unsafe {
                    waveOutReset(self.handle);
                    for slot in &mut self.slots {
                        if slot.prepared {
                            waveOutUnprepareHeader(
                                self.handle,
                                slot.hdr.as_mut(),
                                size_of::<WaveHdr>() as u32,
                            );
                            slot.prepared = false;
                        }
                    }
                    waveOutClose(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub struct AudioOutput;

    impl AudioOutput {
        pub fn new() -> Self {
            Self
        }

        pub fn pump(&mut self, sim: &mut Simulation, _scene: &Scene, _cam: &Camera) {
            sim.audio.external_pull = false;
        }
        pub fn mix(
            &mut self,
            _audio: &mut xsource::audio::AudioMixer,
            _clips: &Clips,
            _cam: &Camera,
        ) {
        }
    }
}

pub use imp::AudioOutput;
