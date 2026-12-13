use crate::spectrum::{BANDS, RATE, Spectrum};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WasapiError, WaveFormat};

#[derive(Default)]
struct CaptureState {
    stop: AtomicBool,
    packets: AtomicU64,
    voiced_frames: AtomicU64,
    bands: Mutex<[f32; BANDS]>,
    error: Mutex<Option<i32>>,
}

pub struct Audio {
    state: Arc<CaptureState>,
}

impl Audio {
    pub fn start(player: u32) -> Self {
        let state = Arc::new(CaptureState::default());
        let shared = state.clone();
        thread::spawn(move || {
            if let Err(error) = capture(player, &shared) {
                let code = match error {
                    WasapiError::Windows(error) => error.code().0,
                    _ => -1,
                };
                *shared.error.lock().unwrap() = Some(code);
            }
        });
        Self { state }
    }

    pub fn spectrum(&self) -> [f32; BANDS] {
        *self.state.bands.lock().unwrap()
    }

    pub fn bands(&self) -> [f32; 3] {
        let s = self.spectrum();
        let rms = |slice: &[f32]| (slice.iter().map(|n| n * n).sum::<f32>() / slice.len() as f32).sqrt();
        [rms(&s[0..4]), rms(&s[4..10]), rms(&s[10..BANDS])]
    }

    pub fn status(&self) -> (u64, u64, Option<i32>) {
        (
            self.state.packets.load(Relaxed),
            self.state.voiced_frames.load(Relaxed),
            *self.state.error.lock().unwrap(),
        )
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.state.stop.store(true, Relaxed);
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        wasapi::deinitialize();
    }
}

fn capture(player: u32, state: &CaptureState) -> Result<(), WasapiError> {
    wasapi::initialize_mta().ok()?;
    let _apartment = Apartment;
    let format = WaveFormat::new(16, 16, SampleType::Int, RATE as usize, 2, None);
    let mut client = AudioClient::new_application_loopback_client(player, true)?;
    client.initialize_client(
        &format,
        Direction::Capture,
        StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        },
        None,
    )?;
    let ready = client.set_get_eventhandle()?;
    let input = client.get_audiocaptureclient()?;
    client.start_stream()?;
    let result = (|| {
        let mut spectrum = Spectrum::new();
        let mut bytes = Vec::new();
        let mut samples = Vec::new();
        while !state.stop.load(Relaxed) {
            match ready.wait_for_event(250) {
                Ok(()) => (),
                Err(WasapiError::EventTimeout) => {
                    *state.bands.lock().unwrap() = [0.; BANDS];
                    continue;
                }
                Err(error) => return Err(error),
            }
            while !state.stop.load(Relaxed) {
                let frames = input.get_next_packet_size()?.unwrap_or_default() as usize;
                if frames == 0 {
                    break;
                }
                bytes.resize(frames * 4, 0);
                let (count, packet) = input.read_from_device(&mut bytes)?;
                if packet.flags.data_discontinuity {
                    spectrum.reset();
                }
                let input = if packet.flags.silent {
                    None
                } else {
                    samples.clear();
                    samples.extend(
                        bytes[..count as usize * 4]
                            .chunks_exact(2)
                            .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
                    );
                    if samples.iter().any(|sample| sample.unsigned_abs() > 24) {
                        state.voiced_frames.fetch_add(count as u64, Relaxed);
                    }
                    Some(samples.as_slice())
                };
                state.packets.fetch_add(1, Relaxed);
                if let Some(bands) = spectrum.feed(input, count as usize) {
                    *state.bands.lock().unwrap() = bands;
                }
            }
        }
        Ok(())
    })();
    let _ = client.stop_stream();
    result
}

pub fn is_process_playing(target_pid: u32, matcher: impl Fn(&str) -> bool) -> bool {
    use windows::{
        Win32::{
            Media::Audio::{
                AudioSessionStateActive, Endpoints::IAudioMeterInformation, IAudioSessionControl2,
                IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
                eRender,
            },
            System::Com::{CLSCTX_ALL, CoCreateInstance},
        },
        core::Interface,
    };
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
            return false;
        };
        let Ok(manager): windows::core::Result<IAudioSessionManager2> =
            device.Activate(CLSCTX_ALL, None)
        else {
            return false;
        };
        let Ok(sessions) = manager.GetSessionEnumerator() else {
            return false;
        };
        let Ok(count) = sessions.GetCount() else {
            return false;
        };
        for i in 0..count {
            let Ok(control) = sessions.GetSession(i) else {
                continue;
            };
            if control.GetState().ok() != Some(AudioSessionStateActive) {
                continue;
            }
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = control2.GetProcessId() else {
                continue;
            };
            let matched = pid == target_pid
                || (pid != 0
                    && crate::shell::process_image(pid).is_some_and(|image| matcher(&image)));
            if !matched {
                continue;
            }
            if let Ok(meter) = control.cast::<IAudioMeterInformation>()
                && meter.GetPeakValue().is_ok_and(|peak| peak > 0.0005)
            {
                return true;
            }
        }
        false
    }
}
