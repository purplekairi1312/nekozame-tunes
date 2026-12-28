//! Opus for the engine: symphonia reads Ogg and WebM but has no Opus decoder of its own, so
//! the reference one (libopus, as unsafe-libopus has it in Rust: no C to build) is put behind
//! symphonia's Decoder here. Downloads from YouTube are Opus, and so are some stations.

use unsafe_libopus::{opus_decode_float, opus_decoder_create, opus_decoder_destroy, opus_decoder_init, OpusDecoder};
use symphonia::core::audio::{AsAudioBufferRef, AudioBuffer, AudioBufferRef, Channels, Signal, SignalSpec};
use symphonia::core::codecs::{CodecDescriptor, CodecParameters, CodecRegistry, Decoder, DecoderOptions, FinalizeResult, CODEC_TYPE_OPUS};
use symphonia::core::errors::{decode_error, Result};
use symphonia::core::formats::Packet;
use symphonia::core::support_codec;
use std::sync::OnceLock;

/// Opus is always decoded at 48 kHz (its own rate), up to two channels
const RATE: u32 = 48_000;
/// the longest a packet can be: 120 ms
const MOST: usize = 5760;

/// libopus's decoder: made, asked and freed through its own calls
struct Dec(*mut OpusDecoder);

// (only ever used by the one that holds it, through &mut)
unsafe impl Send for Dec {}
unsafe impl Sync for Dec {}

impl Drop for Dec {
    fn drop(&mut self) {
        unsafe { opus_decoder_destroy(self.0) }
    }
}

pub struct Opus {
    params: CodecParameters,
    dec: Dec,
    channels: usize,
    pcm: Vec<f32>,
    buf: AudioBuffer<f32>,
}

impl Decoder for Opus {
    fn try_new(params: &CodecParameters, _: &DecoderOptions) -> Result<Self> {
        let channels = params.channels.map(|c| c.count()).unwrap_or(2).clamp(1, 2);
        let mut err = 0;
        let dec = unsafe { opus_decoder_create(RATE as i32, channels as i32, &mut err) };
        if dec.is_null() || err != 0 {
            return Err(symphonia::core::errors::Error::Unsupported("opus: decoder"));
        }
        let dec = Dec(dec);
        let layout = if channels == 1 { Channels::FRONT_LEFT } else { Channels::FRONT_LEFT | Channels::FRONT_RIGHT };
        let buf = AudioBuffer::new(MOST as u64, SignalSpec::new(RATE, layout));
        let mut params = params.clone();
        params.with_sample_rate(RATE);
        Ok(Opus { params, dec, channels, pcm: vec![0.0; MOST * channels], buf })
    }

    fn supported_codecs() -> &'static [CodecDescriptor] {
        &[support_codec!(CODEC_TYPE_OPUS, "opus", "Opus")]
    }

    fn reset(&mut self) {
        unsafe { opus_decoder_init(self.dec.0, RATE as i32, self.channels as i32) };
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> Result<AudioBufferRef<'_>> {
        // (a packet the decoder chokes on is skipped, never the end of the engine)
        let (dec, pcm) = (self.dec.0, &mut self.pcm);
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            opus_decode_float(dec, packet.data.as_ptr(), packet.data.len() as i32, pcm.as_mut_ptr(), MOST as i32, 0)
        }));
        let n = match got {
            Ok(n) if n > 0 => n as usize,
            Ok(_) => return decode_error("opus: a packet that didn't decode"),
            Err(_) => {
                self.reset();
                return decode_error("opus: a packet that didn't decode");
            }
        };
        self.buf.clear();
        self.buf.render_reserved(Some(n));
        for c in 0..self.channels {
            let out = self.buf.chan_mut(c);
            for (i, v) in out.iter_mut().enumerate() {
                *v = self.pcm[i * self.channels + c];
            }
        }
        Ok(self.buf.as_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> AudioBufferRef<'_> {
        self.buf.as_audio_buffer_ref()
    }
}

/// symphonia's own decoders, and Opus
pub fn codecs() -> &'static CodecRegistry {
    static REG: OnceLock<CodecRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_all::<Opus>();
        r
    })
}
