//! Android's byte-buffer AVC and AAC encoders and MP4 muxer.

mod ndk;

use std::{
    fs::File,
    io::BufReader,
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

use crate::{NoteRollStyle, VideoError, VideoSize, render::FrameEncoder};

use self::ndk::{Codec, EncoderOutput, Muxer};

const AVC: &std::ffi::CStr = c"video/avc";
const AAC: &std::ffi::CStr = c"audio/mp4a-latm";
const AUDIO_BLOCK: u64 = 1024;
const STALL_TIMEOUT: Duration = Duration::from_secs(10);
const PENDING_LIMIT: usize = 16 * 1024 * 1024;

pub(crate) struct Writer {
    video: Codec,
    audio: Option<(Codec, Pcm)>,
    muxer: Muxer,
    tracks: [Option<usize>; 2],
    started: bool,
    finished: [bool; 2],
    pending: Vec<(usize, ndk::Packet)>,
    pending_bytes: usize,
    size: VideoSize,
    fps: u32,
    planar: bool,
    yuv: Vec<u8>,
}

impl Writer {
    pub(crate) fn start(
        style: &NoteRollStyle,
        audio: Option<&std::path::Path>,
        file: &File,
    ) -> Result<Self, VideoError> {
        let size = style.size;
        let bitrate = (f64::from(size.width) * f64::from(size.height) * f64::from(style.fps) * 0.12)
            .round()
            .max(500_000.0) as i32;
        let video = |layout| {
            Codec::start(
                AVC,
                &[
                    (c"width", size.width as i32),
                    (c"height", size.height as i32),
                    (c"frame-rate", style.fps as i32),
                    (c"bitrate", bitrate),
                    (c"i-frame-interval", 1),
                    (c"profile", 1), // AVC Baseline writes samples in presentation order.
                    (c"color-format", layout),
                    (c"color-standard", 1), // BT.709
                    (c"color-range", 2),    // Limited
                    (c"color-transfer", 3), // SDR
                ],
            )
        };
        let (video, planar) = match video(19) {
            Ok(codec) => (codec, true),
            Err(_) => (video(21)?, false),
        };
        let audio = audio
            .map(|path| {
                let pcm = Pcm::open(path, style.lead_in)?;
                let codec = Codec::start(
                    AAC,
                    &[
                        (c"sample-rate", pcm.rate as i32),
                        (c"channel-count", 2),
                        (c"aac-profile", 2), // AAC-LC
                        (c"bitrate", 192_000),
                    ],
                )?;
                Ok::<_, VideoError>((codec, pcm))
            })
            .transpose()?;
        Ok(Self {
            video,
            audio,
            muxer: Muxer::new(file.as_raw_fd())?,
            tracks: [None; 2],
            started: false,
            finished: [false; 2],
            pending: Vec::new(),
            pending_bytes: 0,
            size,
            fps: style.fps,
            planar,
            yuv: vec![0; pixels(size) * 3 / 2],
        })
    }

    fn wait_for_input(&mut self, stream: usize, time: u64, eos: bool) -> Result<(), VideoError> {
        let until = Instant::now() + STALL_TIMEOUT;
        loop {
            let (codec, data) = if stream == 0 {
                (&self.video, self.yuv.as_slice())
            } else {
                let (codec, pcm) = self.audio.as_ref().expect("audio stream");
                (codec, pcm.block.as_slice())
            };
            if codec.queue(if eos { &[] } else { data }, time, eos)? {
                self.finished[stream] = self.drain(stream, 0)?;
                return Ok(());
            }
            self.drain(stream, 10_000)?;
            if Instant::now() >= until {
                return Err(error("encoder stopped accepting input"));
            }
        }
    }

    fn drain(&mut self, stream: usize, timeout_us: i64) -> Result<bool, VideoError> {
        let mut timeout = timeout_us;
        loop {
            let codec = if stream == 0 {
                &self.video
            } else {
                &self.audio.as_ref().expect("audio stream").0
            };
            let output = codec.output(timeout)?;
            timeout = 0;
            match output {
                EncoderOutput::Waiting => return Ok(false),
                EncoderOutput::Format(format) => {
                    if self.tracks[stream].is_none() {
                        self.tracks[stream] = Some(self.muxer.add(&format)?);
                    }
                    if !self.started
                        && self.tracks[0].is_some()
                        && (self.audio.is_none() || self.tracks[1].is_some())
                    {
                        self.muxer.start()?;
                        self.started = true;
                        for (stream, packet) in self.pending.drain(..) {
                            self.muxer
                                .write(self.tracks[stream].expect("registered track"), &packet)?;
                        }
                        self.pending_bytes = 0;
                    }
                }
                EncoderOutput::Packet(packet, eos) => {
                    if let Some(packet) = packet {
                        if self.started {
                            self.muxer
                                .write(self.tracks[stream].expect("registered track"), &packet)?;
                        } else {
                            self.pending_bytes += packet.data.len();
                            if self.pending_bytes > PENDING_LIMIT {
                                return Err(error("encoders did not supply the MP4 track formats"));
                            }
                            self.pending.push((stream, packet));
                        }
                    }
                    if eos {
                        return Ok(true);
                    }
                }
            }
        }
    }

    fn audio_until(&mut self, video_frame: u64, final_block: bool) -> Result<(), VideoError> {
        while let Some((_, pcm)) = &mut self.audio {
            let target = video_frame * u64::from(pcm.rate) / u64::from(self.fps);
            let remaining = target.saturating_sub(pcm.sent);
            let block = remaining.min(AUDIO_BLOCK);
            if block == 0 || (block < AUDIO_BLOCK && !final_block) {
                break;
            }
            let time = micros(pcm.sent, pcm.rate);
            pcm.read(block)?;
            self.wait_for_input(1, time, false)?;
        }
        Ok(())
    }
}

impl FrameEncoder for Writer {
    fn frame(&mut self, index: u64, rgba: &[u8]) -> Result<(), VideoError> {
        fill_yuv420(rgba, &mut self.yuv, self.size, self.planar);
        self.wait_for_input(0, micros(index, self.fps), false)?;
        self.audio_until(index + 1, false)
    }

    fn complete(mut self, frames: u64) -> Result<(), VideoError> {
        self.audio_until(frames, true)?;
        let end = micros(frames, self.fps);
        self.wait_for_input(0, end, true)?;
        let has_audio = self.audio.is_some();
        if has_audio {
            self.wait_for_input(1, end, true)?;
        }
        let until = Instant::now() + STALL_TIMEOUT;
        self.finished[1] |= !has_audio;
        while !self.finished.into_iter().all(|done| done) {
            for stream in 0..self.finished.len() {
                if !self.finished[stream] {
                    self.finished[stream] = self.drain(stream, 10_000)?;
                }
            }
            if Instant::now() >= until {
                return Err(error("encoder did not finish"));
            }
        }
        if !self.started {
            return Err(error("encoders produced no MP4 tracks"));
        }
        self.muxer.stop()
    }
}

fn error(message: impl Into<String>) -> VideoError {
    VideoError::Android(message.into())
}

fn micros(units: u64, rate: u32) -> u64 {
    units * 1_000_000 / u64::from(rate)
}

struct Pcm {
    wav: hound::WavReader<BufReader<File>>,
    block: Vec<u8>,
    rate: u32,
    sent: u64,
    lead: u64,
    end: u64,
}

impl Pcm {
    fn open(path: &std::path::Path, lead: f32) -> Result<Self, VideoError> {
        let wav = hound::WavReader::open(path).map_err(|err| error(err.to_string()))?;
        let spec = wav.spec();
        if spec.channels != 2 || spec.sample_format != hound::SampleFormat::Float {
            return Err(error("expected a stereo floating-point soundtrack"));
        }
        let lead = (f64::from(lead) * f64::from(spec.sample_rate)).round() as u64;
        Ok(Self {
            end: lead + u64::from(wav.duration()),
            wav,
            block: Vec::with_capacity(AUDIO_BLOCK as usize * 4),
            rate: spec.sample_rate,
            sent: 0,
            lead,
        })
    }

    fn read(&mut self, frames: u64) -> Result<(), VideoError> {
        self.block.clear();
        let mut samples = self.wav.samples::<f32>();
        for frame in self.sent..self.sent + frames {
            if (self.lead..self.end).contains(&frame) {
                for _ in 0..2 {
                    let sample = samples
                        .next()
                        .ok_or_else(|| error("soundtrack ended early"))?
                        .map_err(|err| error(err.to_string()))?;
                    let sample = (sample * 32_768.0).round() as i16;
                    self.block.extend_from_slice(&sample.to_le_bytes());
                }
            } else {
                self.block.extend_from_slice(&[0; 4]);
            }
        }
        self.sent += frames;
        Ok(())
    }
}

fn pixels(size: VideoSize) -> usize {
    size.width as usize * size.height as usize
}

/// Converts opaque RGBA from tiny-skia to limited-range BT.709, with one chroma sample per 2×2.
fn fill_yuv420(rgba: &[u8], yuv: &mut [u8], size: VideoSize, planar: bool) {
    let width = size.width as usize;
    let n = pixels(size);
    let (luma, chroma) = yuv.split_at_mut(n);
    for y in (0..size.height as usize).step_by(2) {
        for x in (0..width).step_by(2) {
            let top = y * width + x;
            let mut rgb = [0; 3];
            for i in [top, top + 1, top + width, top + width + 1] {
                let r = i32::from(rgba[4 * i]);
                let g = i32::from(rgba[4 * i + 1]);
                let b = i32::from(rgba[4 * i + 2]);
                luma[i] = (16 + ((47 * r + 157 * g + 16 * b + 128) >> 8)) as u8;
                rgb[0] += r;
                rgb[1] += g;
                rgb[2] += b;
            }
            let [r, g, b] = rgb;
            let u = (128 + ((-26 * r - 87 * g + 112 * b + 512) >> 10)) as u8;
            let v = (128 + ((112 * r - 102 * g - 10 * b + 512) >> 10)) as u8;
            let i = (y / 2) * (width / 2) + x / 2;
            if planar {
                chroma[i] = u;
                chroma[n / 4 + i] = v;
            } else {
                chroma[2 * i] = u;
                chroma[2 * i + 1] = v;
            }
        }
    }
}
