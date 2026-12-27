//! Opus for the engine: symphonia reads Ogg and WebM but has no Opus decoder of its own, so a
//! pure-Rust one (opus-decoder, RFC 8251 conformant) is put behind symphonia's Decoder here.
//! Downloads from YouTube are Opus, and so are some stations.

use opus_decoder::OpusDecoder;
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

pub struct Opus {
    params: CodecParameters,
    dec: OpusDecoder,
    channels: usize,
    pcm: Vec<f32>,
    buf: AudioBuffer<f32>,
}

impl Decoder for Opus {
    fn try_new(params: &CodecParameters, _: &DecoderOptions) -> Result<Self> {
        let channels = params.channels.map(|c| c.count()).unwrap_or(2).clamp(1, 2);
        let dec = OpusDecoder::new(RATE, channels).map_err(|_| symphonia::core::errors::Error::Unsupported("opus: decoder"))?;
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
        self.dec.reset();
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> Result<AudioBufferRef<'_>> {
        // (a packet the decoder chokes on is skipped, never the end of the engine)
        let (dec, pcm) = (&mut self.dec, &mut self.pcm);
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dec.decode_float(&packet.data, pcm, false)));
        let n = match got {
            Ok(Ok(n)) => n,
            Ok(Err(_)) => return decode_error("opus: a packet that didn't decode"),
            Err(_) => {
                self.dec.reset();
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
