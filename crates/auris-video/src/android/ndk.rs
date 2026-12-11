//! The media NDK API used by the encoders. Handles and buffers stay on the export thread.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr::{NonNull, null_mut},
};

use crate::VideoError;

use super::error;

const TRY_AGAIN: isize = -1;
const FORMAT_CHANGED: isize = -2;
const BUFFERS_CHANGED: isize = -3;
const CODEC_CONFIG: u32 = 2;
const END_OF_STREAM: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct BufferInfo {
    offset: i32,
    size: i32,
    pts: i64,
    flags: u32,
}

#[allow(non_snake_case)]
#[link(name = "mediandk")]
unsafe extern "C" {
    fn AMediaFormat_new() -> *mut c_void;
    fn AMediaFormat_delete(format: *mut c_void) -> c_int;
    fn AMediaFormat_setString(format: *mut c_void, key: *const c_char, value: *const c_char);
    fn AMediaFormat_setInt32(format: *mut c_void, key: *const c_char, value: i32);
    fn AMediaCodec_createEncoderByType(mime: *const c_char) -> *mut c_void;
    fn AMediaCodec_delete(codec: *mut c_void) -> c_int;
    fn AMediaCodec_configure(
        codec: *mut c_void,
        format: *const c_void,
        surface: *mut c_void,
        crypto: *mut c_void,
        flags: u32,
    ) -> c_int;
    fn AMediaCodec_start(codec: *mut c_void) -> c_int;
    fn AMediaCodec_dequeueInputBuffer(codec: *mut c_void, timeout: i64) -> isize;
    fn AMediaCodec_getInputBuffer(
        codec: *mut c_void,
        index: usize,
        capacity: *mut usize,
    ) -> *mut u8;
    fn AMediaCodec_queueInputBuffer(
        codec: *mut c_void,
        index: usize,
        offset: std::ffi::c_long,
        size: usize,
        pts: u64,
        flags: u32,
    ) -> c_int;
    fn AMediaCodec_dequeueOutputBuffer(
        codec: *mut c_void,
        info: *mut BufferInfo,
        timeout: i64,
    ) -> isize;
    fn AMediaCodec_getOutputBuffer(codec: *mut c_void, index: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_releaseOutputBuffer(codec: *mut c_void, index: usize, render: bool) -> c_int;
    fn AMediaCodec_getOutputFormat(codec: *mut c_void) -> *mut c_void;
    fn AMediaMuxer_new(fd: c_int, format: c_int) -> *mut c_void;
    fn AMediaMuxer_addTrack(muxer: *mut c_void, format: *const c_void) -> isize;
    fn AMediaMuxer_start(muxer: *mut c_void) -> c_int;
    fn AMediaMuxer_writeSampleData(
        muxer: *mut c_void,
        track: usize,
        data: *const u8,
        info: *const BufferInfo,
    ) -> c_int;
    fn AMediaMuxer_stop(muxer: *mut c_void) -> c_int;
    fn AMediaMuxer_delete(muxer: *mut c_void) -> c_int;
}

pub(super) struct Format(NonNull<c_void>);
pub(super) struct Codec(NonNull<c_void>);
pub(super) struct Muxer(NonNull<c_void>);

pub(super) struct Packet {
    pub(super) data: Vec<u8>,
    info: BufferInfo,
}

pub(super) enum EncoderOutput {
    Waiting,
    Format(Format),
    Packet(Option<Packet>, bool),
}

fn status(code: c_int, operation: &str) -> Result<(), VideoError> {
    if code == 0 {
        Ok(())
    } else {
        Err(error(format!("{operation} ({code})")))
    }
}

impl Codec {
    pub(super) fn start(mime: &CStr, values: &[(&CStr, i32)]) -> Result<Self, VideoError> {
        // SAFETY: The format and encoder handles are owned here. Keys, values and MIME strings
        // are valid C strings, and an encoder with byte-buffer input needs no surface or crypto.
        unsafe {
            let format =
                Format(NonNull::new(AMediaFormat_new()).ok_or_else(|| error("no format"))?);
            let raw_format = format.0.as_ptr();
            AMediaFormat_setString(raw_format, c"mime".as_ptr(), mime.as_ptr());
            for &(key, value) in values {
                AMediaFormat_setInt32(raw_format, key.as_ptr(), value);
            }
            let mime_name = mime.to_string_lossy();
            let codec = Self(
                NonNull::new(AMediaCodec_createEncoderByType(mime.as_ptr()))
                    .ok_or_else(|| error(format!("no {mime_name} encoder")))?,
            );
            let raw = codec.0.as_ptr();
            status(
                AMediaCodec_configure(raw, raw_format, null_mut(), null_mut(), 1),
                &format!("configuring {mime_name}"),
            )?;
            status(AMediaCodec_start(raw), &format!("starting {mime_name}"))?;
            Ok(codec)
        }
    }

    pub(super) fn queue(&self, data: &[u8], pts: u64, eos: bool) -> Result<bool, VideoError> {
        let raw = self.0.as_ptr();
        // SAFETY: Dequeuing gives exclusive access to this input buffer until it is queued.
        unsafe {
            let index = match AMediaCodec_dequeueInputBuffer(raw, 0) {
                TRY_AGAIN => return Ok(false),
                index if index >= 0 => index as usize,
                code => return Err(error(format!("getting encoder input ({code})"))),
            };
            if !data.is_empty() {
                let mut capacity = 0;
                let buffer = AMediaCodec_getInputBuffer(raw, index, &mut capacity);
                if buffer.is_null() || capacity < data.len() {
                    return Err(error("encoder input buffer is too small"));
                }
                buffer.copy_from_nonoverlapping(data.as_ptr(), data.len());
            }
            let flags = if eos { END_OF_STREAM } else { 0 };
            status(
                AMediaCodec_queueInputBuffer(raw, index, 0, data.len(), pts, flags),
                "queuing encoder input",
            )?;
            Ok(true)
        }
    }

    pub(super) fn output(&self, timeout: i64) -> Result<EncoderOutput, VideoError> {
        let raw = self.0.as_ptr();
        // SAFETY: The codec is owned by this thread. The output format is a new owned handle.
        // A dequeued buffer is readable until it is released, and we copy its sample first.
        unsafe {
            loop {
                let mut info = BufferInfo::default();
                match AMediaCodec_dequeueOutputBuffer(raw, &mut info, timeout) {
                    TRY_AGAIN => return Ok(EncoderOutput::Waiting),
                    FORMAT_CHANGED => {
                        let format = NonNull::new(AMediaCodec_getOutputFormat(raw))
                            .ok_or_else(|| error("encoder output has no format"))?;
                        return Ok(EncoderOutput::Format(Format(format)));
                    }
                    BUFFERS_CHANGED => continue,
                    index if index >= 0 => {
                        let index = index as usize;
                        let eos = info.flags & END_OF_STREAM != 0;
                        let mut packet = None;
                        if info.size > 0 && info.flags & CODEC_CONFIG == 0 {
                            // The pointer addresses the first sample byte. Use BufferInfo.size
                            // because older NDK implementations report an invalid output capacity.
                            let data = AMediaCodec_getOutputBuffer(raw, index, null_mut());
                            if data.is_null() {
                                AMediaCodec_releaseOutputBuffer(raw, index, false);
                                return Err(error("encoder output buffer is missing"));
                            }
                            let data =
                                std::slice::from_raw_parts(data, info.size as usize).to_vec();
                            info.offset = 0;
                            info.flags &= !END_OF_STREAM;
                            packet = Some(Packet { data, info });
                        }
                        status(
                            AMediaCodec_releaseOutputBuffer(raw, index, false),
                            "releasing encoder output",
                        )?;
                        return Ok(EncoderOutput::Packet(packet, eos));
                    }
                    code => return Err(error(format!("reading encoder output ({code})"))),
                }
            }
        }
    }
}

impl Muxer {
    pub(super) fn new(fd: c_int) -> Result<Self, VideoError> {
        // SAFETY: The caller's staging file stays open until after the encoder finishes.
        let handle = unsafe { AMediaMuxer_new(fd, 0) }; // MPEG-4
        NonNull::new(handle)
            .map(Self)
            .ok_or_else(|| error("could not open MP4 muxer"))
    }

    pub(super) fn add(&self, format: &Format) -> Result<usize, VideoError> {
        // SAFETY: Both handles are live, and adding a track copies the format.
        let index = unsafe { AMediaMuxer_addTrack(self.0.as_ptr(), format.0.as_ptr()) };
        usize::try_from(index).map_err(|_| error(format!("adding MP4 track ({index})")))
    }

    pub(super) fn start(&self) -> Result<(), VideoError> {
        // SAFETY: The muxer is live.
        status(
            unsafe { AMediaMuxer_start(self.0.as_ptr()) },
            "starting MP4",
        )
    }

    pub(super) fn write(&self, track: usize, packet: &Packet) -> Result<(), VideoError> {
        // SAFETY: The muxer and both sample pointers are live. BufferInfo covers packet.data.
        status(
            unsafe {
                AMediaMuxer_writeSampleData(
                    self.0.as_ptr(),
                    track,
                    packet.data.as_ptr(),
                    &packet.info,
                )
            },
            "writing MP4 sample",
        )
    }

    pub(super) fn stop(&self) -> Result<(), VideoError> {
        // SAFETY: The muxer is live.
        status(
            unsafe { AMediaMuxer_stop(self.0.as_ptr()) },
            "finishing MP4",
        )
    }
}

impl Drop for Format {
    fn drop(&mut self) {
        // SAFETY: A format obtained from the NDK is owned by this handle.
        unsafe { AMediaFormat_delete(self.0.as_ptr()) };
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        // SAFETY: The NDK destructor releases the owned encoder.
        unsafe { AMediaCodec_delete(self.0.as_ptr()) };
    }
}

impl Drop for Muxer {
    fn drop(&mut self) {
        // SAFETY: The NDK destructor releases the owned muxer.
        unsafe { AMediaMuxer_delete(self.0.as_ptr()) };
    }
}
