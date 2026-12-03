//! Paulstretch, as Audacity's effect of that name does it (Effect, Paulstretch: "Stretch
//! Factor" and "Time Resolution"): a sound stretched out to many times its length without its
//! pitch changing.
//!
//! This is Audacity's src/effects/Paulstretch.cpp, by Nasca Octavian Paul (Paul Nasca), written
//! again in Rust line for line: his `PaulStretch` class and the loop of
//! `EffectPaulstretch::ProcessOne` around it, with his names kept. Audacity's file is under the
//! GNU General Public License, version 2 or (at your option) any later version; it is used here
//! under version 3 or later, as the rest of this program is.
//!
//! What can't be the same as Audacity's: the phases are thrown to chance, so no two runs give
//! the same samples, there or here. What must be the same is checked against his C++
//! (examples/paulstretch.rs makes the file to compare): the length, how loud it is as it goes,
//! and how much of each note there is.

/// Audacity's FFT, forwards (its sign is the usual one), in place, a power of two long
fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * std::f64::consts::PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        for k in 0..len / 2 {
            let (cr, ci) = ((ang * k as f64).cos(), (ang * k as f64).sin());
            for start in (0..n).step_by(len) {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
    // if (InverseTransform) { RealOut[i] /= denom; ImagOut[i] /= denom; }
    if inverse {
        for i in 0..n {
            re[i] /= n as f64;
            im[i] /= n as f64;
        }
    }
}

/// size_t EffectPaulstretch::GetBufferSize(double rate) const
pub fn get_buffer_size(rate: f64, time_resolution: f32) -> usize {
    // Audacity's fft requires a power of 2
    let tmp = (rate * time_resolution as f64 / 2.0) as f32;
    let tmp = tmp.ln() / 2.0f32.ln();
    let tmp = 2.0f32.powf((tmp + 0.5).floor());
    (tmp as usize).max(128)
}

/// class PaulStretch
pub struct PaulStretch {
    rap: f32,
    pub out_bufsize: usize,
    pub out_buf: Vec<f32>,
    old_out_smp_buf: Vec<f32>,
    pub poolsize: usize,
    in_pool: Vec<f32>,
    remained_samples: f64,
    fft_smps: Vec<f32>,
    fft_freq: Vec<f32>,
    re: Vec<f64>,
    im: Vec<f64>,
    seed: u64,
}

impl PaulStretch {
    /// PaulStretch::PaulStretch(float rap_, size_t in_bufsize_, float samplerate_)
    pub fn new(rap: f32, in_bufsize: usize) -> PaulStretch {
        let out_bufsize = in_bufsize.max(8);
        let poolsize = in_bufsize * 2;
        PaulStretch {
            rap: rap.max(1.0),
            out_bufsize,
            out_buf: vec![0.0; out_bufsize],
            old_out_smp_buf: vec![0.0; out_bufsize * 2],
            poolsize,
            in_pool: vec![0.0; poolsize],
            remained_samples: 0.0,
            fft_smps: vec![0.0; poolsize],
            fft_freq: vec![0.0; poolsize],
            re: vec![0.0; poolsize],
            im: vec![0.0; poolsize],
            seed: 0x2545_F491_4F6C_DD1D ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1),
        }
    }

    /// (rand()) & 0x7fff
    fn rand(&mut self) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 33) as u32 & 0x7fff
    }

    /// void PaulStretch::process(float *smps, size_t nsmps)
    pub fn process(&mut self, smps: &[f32]) {
        let poolsize = self.poolsize;
        // add NEW samples to the pool
        if !smps.is_empty() {
            let nsmps = smps.len().min(poolsize);
            let nleft = poolsize - nsmps;
            // move left the samples from the pool to make room for NEW samples
            self.in_pool.copy_within(nsmps.., 0);
            // add NEW samples to the pool
            self.in_pool[nleft..].copy_from_slice(&smps[..nsmps]);
        }

        // get the samples from the pool
        self.fft_smps.copy_from_slice(&self.in_pool);
        // WindowFunc(eWinFuncHann, poolsize, fft_smps.get()): Audacity's Hann counts one
        // sample fewer (extraSample), and leaves the last one as it is
        {
            let num_samples = poolsize - 1;
            let multiplier = 2.0 * std::f64::consts::PI / num_samples as f64;
            for ii in 0..num_samples {
                self.fft_smps[ii] *= (0.5 - 0.5 * (ii as f64 * multiplier).cos()) as f32;
            }
        }

        // RealFFT(poolsize, fft_smps.get(), fft_c.get(), fft_s.get());
        for i in 0..poolsize {
            self.re[i] = self.fft_smps[i] as f64;
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im, false);

        for i in 0..poolsize / 2 {
            self.fft_freq[i] = (self.re[i] * self.re[i] + self.im[i] * self.im[i]).sqrt() as f32;
        }
        // process_spectrum(fft_freq.get()); (it does nothing in Audacity)

        // put randomize phases to frequencies and do a IFFT
        let inv_2p15_2pi = 1.0f32 / 16384.0 * std::f32::consts::PI;
        for i in 1..poolsize / 2 {
            let random = self.rand();
            let phase = random as f32 * inv_2p15_2pi;
            let s = self.fft_freq[i] * phase.sin();
            let c = self.fft_freq[i] * phase.cos();

            self.re[i] = c as f64;
            self.re[poolsize - i] = c as f64;

            self.im[i] = s as f64;
            self.im[poolsize - i] = -s as f64;
        }
        self.re[0] = 0.0;
        self.im[0] = 0.0;
        self.re[poolsize / 2] = 0.0;
        self.im[poolsize / 2] = 0.0;

        // FFT(poolsize, true, fft_c.get(), fft_s.get(), fft_smps.get(), fft_tmp.get());
        fft(&mut self.re, &mut self.im, true);
        for i in 0..poolsize {
            self.fft_smps[i] = self.re[i] as f32;
        }

        // make the output buffer
        let out_bufsize = self.out_bufsize;
        let tmp = 1.0f32 / out_bufsize as f32 * std::f32::consts::PI;
        let hinv_sqrt2 = 0.853553390593f32; // (1.0+1.0/sqrt(2))*0.5;

        // (rap is never under 1 here: std::max(1.0f, rap_))
        let ampfactor = (out_bufsize as f32 / poolsize as f32) * 4.0;

        for i in 0..out_bufsize {
            let a = 0.5 + 0.5 * (i as f32 * tmp).cos();
            let out = self.fft_smps[i + out_bufsize] * (1.0 - a) + self.old_out_smp_buf[i] * a;
            self.out_buf[i] = out * (hinv_sqrt2 - (1.0 - hinv_sqrt2) * (i as f32 * 2.0 * tmp).cos()) * ampfactor;
        }

        // copy the current output buffer to old buffer
        self.old_out_smp_buf[..out_bufsize * 2].copy_from_slice(&self.fft_smps[..out_bufsize * 2]);
    }

    /// size_t PaulStretch::get_nsamples()
    pub fn get_nsamples(&mut self) -> usize {
        let r = self.out_bufsize as f64 / self.rap as f64;
        let mut ri = r.floor() as usize;
        let rf = r - r.floor();

        self.remained_samples += rf;
        if self.remained_samples >= 1.0 {
            ri += self.remained_samples.floor() as usize;
            self.remained_samples -= self.remained_samples.floor();
        }

        ri.min(self.poolsize)
    }

    /// size_t PaulStretch::get_nsamples_for_fill()
    pub fn get_nsamples_for_fill(&self) -> usize {
        self.poolsize
    }
}

/// bool EffectPaulstretch::ProcessOne(...), for one channel, a turn of its loop at a time: the
/// caller gives the sound (`get(from, n)`: n samples from sample `from` on, zeros past the
/// end, as Audacity's track->GetFloats does) and takes what each turn makes
pub struct ProcessOne {
    stretch: PaulStretch,
    len: usize,
    s: usize,
    nget: usize,
    first_time: bool,
    fade_len: usize,
}

impl ProcessOne {
    /// `amount`: the "Stretch Factor" (Audacity's own is 10); `time_resolution`: the "Time
    /// Resolution" in seconds (Audacity's own is 0.25); `len`: how many samples the sound is.
    /// None: the sound is too short for that time resolution (Audacity says so and stops)
    pub fn new(rate: f64, amount: f32, time_resolution: f32, len: usize) -> Option<ProcessOne> {
        let stretch_buf_size = get_buffer_size(rate, time_resolution);
        let mut amount = amount as f64;
        let min_duration = stretch_buf_size * 2 + 1;
        if len < min_duration {
            return None;
        }
        let dlen = len as f64;
        let adjust_amount = dlen / (dlen - stretch_buf_size as f64 * 2.0);
        amount = 1.0 + (amount - 1.0) * adjust_amount;

        let stretch = PaulStretch::new(amount as f32, stretch_buf_size);
        let nget = stretch.get_nsamples_for_fill();
        let bufsize = stretch.poolsize;
        let fade_len = 100.min(bufsize / 2 - 1);
        Some(ProcessOne { stretch, len, s: 0, nget, first_time: true, fade_len })
    }

    /// how far back from the place last asked for `get` may be asked again
    pub fn looks_back(&self) -> usize {
        self.stretch.poolsize * 2 + self.fade_len
    }

    /// one turn of `while (s < len)`: what it appends to the output track, or None when the
    /// loop is over
    pub fn turn(&mut self, get: &mut dyn FnMut(usize, usize) -> Vec<f32>) -> Option<&[f32]> {
        if self.s >= self.len {
            return None;
        }
        // track->GetFloats(bufferptr0, start + s, nget); stretch.process(buffer0.get(), nget);
        let buffer0 = get(self.s, self.nget);
        self.stretch.process(&buffer0);

        if self.first_time {
            // stretch.process(buffer0.get(), 0);
            self.stretch.process(&[]);
        }

        self.s += self.nget;

        let (fade_len, bufsize) = (self.fade_len, self.stretch.poolsize);
        if self.first_time {
            // blend the start of the selection
            let fade_track_smps = get(0, fade_len);
            self.first_time = false;
            for i in 0..fade_len {
                let fi = i as f32 / fade_len as f32;
                self.stretch.out_buf[i] = self.stretch.out_buf[i] * fi + (1.0 - fi) * fade_track_smps[i];
            }
        }
        if self.s >= self.len {
            // blend the end of the selection
            let fade_track_smps = get(self.len - fade_len, fade_len);
            for i in 0..fade_len {
                let fi = i as f32 / fade_len as f32;
                let i2 = bufsize / 2 - 1 - i;
                self.stretch.out_buf[i2] = self.stretch.out_buf[i2] * fi + (1.0 - fi) * fade_track_smps[fade_len - 1 - i];
            }
        }

        // outputTrack->Append((samplePtr)stretch.out_buf.get(), floatSample, stretch.out_bufsize);
        // nget = stretch.get_nsamples();
        self.nget = self.stretch.get_nsamples();
        Some(&self.stretch.out_buf[..self.stretch.out_bufsize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_sizes() {
        // Audacity's own quarter of a second: half of it, to the nearest power of two
        assert_eq!(get_buffer_size(44100.0, 0.25), 4096);
        assert_eq!(get_buffer_size(48000.0, 0.25), 8192);
        assert_eq!(get_buffer_size(44100.0, 1.0), 16384);
    }

    #[test]
    fn transform_there_and_back() {
        let n = 64;
        let x: Vec<f64> = (0..n).map(|i| ((i * 7 % 13) as f64 - 6.0) / 6.0).collect();
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        fft(&mut re, &mut im, false);
        for k in [0usize, 1, 5, 31] {
            let (mut sr, mut si) = (0.0, 0.0);
            for (i, v) in x.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * i) as f64 / n as f64;
                sr += v * a.cos();
                si += v * a.sin();
            }
            assert!((re[k] - sr).abs() < 1e-9 && (im[k] - si).abs() < 1e-9, "note {k}");
        }
        fft(&mut re, &mut im, true);
        for i in 0..n {
            assert!((re[i] - x[i]).abs() < 1e-9 && im[i].abs() < 1e-9, "sample {i}");
        }
    }

    #[test]
    fn length_is_stretched() {
        // four seconds of a note, eight times over
        let rate = 8000usize;
        let smp: Vec<f32> = (0..rate * 4).map(|i| (i as f32 * 0.3).sin() * 0.5).collect();
        let mut one = ProcessOne::new(rate as f64, 8.0, 0.25, smp.len()).unwrap();
        let mut get = |from: usize, n: usize| (from..from + n).map(|i| smp.get(i).copied().unwrap_or(0.0)).collect::<Vec<f32>>();
        let mut out = Vec::new();
        while let Some(made) = one.turn(&mut get) {
            out.extend_from_slice(made);
        }
        let seconds = out.len() as f64 / rate as f64;
        assert!((seconds - 32.0).abs() < 1.0, "{seconds} s");
        assert!(out.iter().any(|v| v.abs() > 0.1));
        // too short for the time resolution: Audacity refuses it
        assert!(ProcessOne::new(rate as f64, 8.0, 0.25, 100).is_none());
    }
}
