use crate::base64;
use sdk::hash::fnv1a;
use sdk::json::Json;
use std::sync::{Arc, LazyLock, OnceLock};

pub const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const BITS_PER_SAMPLE: u16 = 24;
const BYTES_PER_FRAME: usize = 6;
const HEADER_BYTES: usize = 68;
const PLAIN_HEADER_BYTES: usize = 44;
const EXTENSIBLE_FORMAT_BYTES: u32 = 40;
const PLAIN_FORMAT_BYTES: u32 = 16;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const EXTENSION_BYTES: u16 = 22;
const FRONT_LEFT_AND_RIGHT: u32 = 0x3;
const PCM_GUID: [u8; 16] = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];
const SCALE: f32 = 8_388_608.0;
const HIGHEST: f32 = 1.0 - 1.0 / SCALE;
const LOWEST: f32 = -1.0;
pub const MAX_FRAMES: usize = (u32::MAX as usize - (HEADER_BYTES - 8)) / BYTES_PER_FRAME;

pub struct Wav {
    bytes: Vec<u8>,
    header: usize,
}

impl Wav {
    pub fn new(frames: usize) -> Wav {
        Wav::headed(SAMPLE_RATE, frames, false)
    }

    pub fn headed(rate: u32, frames: usize, plain: bool) -> Wav {
        let header = if plain { PLAIN_HEADER_BYTES } else { HEADER_BYTES };
        let mut bytes = Vec::with_capacity(header + frames.min(MAX_FRAMES) * BYTES_PER_FRAME);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&(if plain { PLAIN_FORMAT_BYTES } else { EXTENSIBLE_FORMAT_BYTES }).to_le_bytes());
        bytes.extend_from_slice(&(if plain { FORMAT_PCM } else { FORMAT_EXTENSIBLE }).to_le_bytes());
        bytes.extend_from_slice(&CHANNELS.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * BYTES_PER_FRAME as u32).to_le_bytes());
        bytes.extend_from_slice(&(BYTES_PER_FRAME as u16).to_le_bytes());
        bytes.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
        if !plain {
            bytes.extend_from_slice(&EXTENSION_BYTES.to_le_bytes());
            bytes.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
            bytes.extend_from_slice(&FRONT_LEFT_AND_RIGHT.to_le_bytes());
            bytes.extend_from_slice(&PCM_GUID);
        }
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        Wav { bytes, header }
    }

    pub fn append(&mut self, left: &[f32], right: &[f32]) {
        for (&l, &r) in left.iter().zip(right) {
            for sample in [l, r] {
                let value = (sample.clamp(LOWEST, HIGHEST) * SCALE).round() as i32;
                self.bytes.extend_from_slice(&value.to_le_bytes()[..3]);
            }
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        let header = self.header;
        let data = (self.bytes.len() - header) as u32;
        self.bytes[4..8].copy_from_slice(&(header as u32 - 8 + data).to_le_bytes());
        self.bytes[header - 4..header].copy_from_slice(&data.to_le_bytes());
        self.bytes
    }
}

const FORMAT_PCM: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
const RATE_LEAST: u32 = 8_000;
const RATE_MOST: u32 = 384_000;
pub const LONGEST_SECONDS: usize = 600;
const PEAK_STEPS: f32 = 255.0;
const SCALE_16: f32 = 32_768.0;
const SCALE_24: f32 = SCALE;
const SCALE_32: f32 = 2_147_483_648.0;
pub const FINE: usize = 64;
pub const COARSE: usize = 4096;
const ZEROS: usize = 32;
const PER_ZERO: usize = 512;
const BETA: f64 = 12.0;
const LIKENESS_STEPS: usize = 16;
const LIKENESS_LEVEL: f64 = 0.1;
const LIKENESS_OCTAVES: f64 = 1.0;
static KERNEL: LazyLock<Vec<f32>> = LazyLock::new(kernel);

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

fn kernel() -> Vec<f32> {
    let peak = bessel_i0(BETA);
    (0..=ZEROS * PER_ZERO + 1)
        .map(|i| {
            let t = i as f64 / PER_ZERO as f64;
            if t >= ZEROS as f64 {
                return 0.0;
            }
            let x = std::f64::consts::PI * t;
            let sinc = if i == 0 { 1.0 } else { x.sin() / x };
            (sinc * bessel_i0(BETA * (1.0 - (t / ZEROS as f64).powi(2)).sqrt()) / peak) as f32
        })
        .collect()
}

pub struct Likeness {
    levels: [f64; LIKENESS_STEPS],
    hz: f64,
}

impl Likeness {
    pub fn alike(&self, other: &Likeness) -> bool {
        let apart = self.levels.iter().zip(&other.levels).map(|(mine, theirs)| (mine - theirs).abs()).sum::<f64>() / LIKENESS_STEPS as f64;
        let octaves = match (self.hz > 0.0, other.hz > 0.0) {
            (true, true) => (self.hz / other.hz).log2().abs(),
            (false, false) => 0.0,
            _ => f64::INFINITY,
        };
        apart <= LIKENESS_LEVEL && octaves <= LIKENESS_OCTAVES
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    Unreadable,
    TooLong,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Depth {
    Pcm16,
    Pcm24,
    Float32,
}

impl Depth {
    const ALL: [Depth; 3] = [Depth::Pcm16, Depth::Pcm24, Depth::Float32];

    fn name(self) -> &'static str {
        match self {
            Depth::Pcm16 => "pcm16",
            Depth::Pcm24 => "pcm24",
            Depth::Float32 => "float32",
        }
    }

    fn key(self) -> String {
        format!("{}Base64", self.name())
    }

    fn width(self) -> usize {
        match self {
            Depth::Pcm16 => 2,
            Depth::Pcm24 => 3,
            Depth::Float32 => 4,
        }
    }

    fn steps(self, sample: f32) -> i32 {
        let scale = if self == Depth::Pcm16 { SCALE_16 } else { SCALE_24 };
        (sample * scale).round().clamp(-scale, scale - 1.0) as i32
    }

    pub fn quantized(self, sample: f32) -> f32 {
        match self {
            Depth::Pcm16 => self.steps(sample) as f32 / SCALE_16,
            Depth::Pcm24 => self.steps(sample) as f32 / SCALE_24,
            Depth::Float32 => finite(sample),
        }
    }

    fn put(self, sample: f32, bytes: &mut Vec<u8>) {
        match self {
            Depth::Pcm16 => bytes.extend_from_slice(&self.steps(sample).to_le_bytes()[..2]),
            Depth::Pcm24 => bytes.extend_from_slice(&self.steps(sample).to_le_bytes()[..3]),
            Depth::Float32 => bytes.extend_from_slice(&sample.to_le_bytes()),
        }
    }

    fn read(self, b: &[u8]) -> f32 {
        match self {
            Depth::Pcm16 => pcm16(b),
            Depth::Pcm24 => pcm24(b),
            Depth::Float32 => float32(b),
        }
    }
}

fn finite(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

fn pcm8(b: &[u8]) -> f32 {
    f32::from(i16::from(b[0]) - 128) / 128.0
}

fn pcm16(b: &[u8]) -> f32 {
    f32::from(i16::from_le_bytes([b[0], b[1]])) / SCALE_16
}

fn pcm24(b: &[u8]) -> f32 {
    (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / SCALE_24
}

fn pcm32(b: &[u8]) -> f32 {
    i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / SCALE_32
}

fn float32(b: &[u8]) -> f32 {
    finite(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn float64(b: &[u8]) -> f32 {
    finite(f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32)
}

pub struct Wave {
    pub name: String,
    pub path: Option<String>,
    pub rate: f64,
    pub channels: usize,
    pub depth: Depth,
    pub samples: Vec<f32>,
    pub fine: Vec<u8>,
    pub coarse: Vec<u8>,
    written: OnceLock<(usize, Arc<str>)>,
    print: OnceLock<Print>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Print {
    frames: usize,
    rate: f64,
    channels: usize,
    hash: u64,
}

impl Print {
    pub fn read(json: &Json) -> Option<Print> {
        let frames = usize::try_from(json.get("frames")?.as_i64()?).ok()?;
        let rate = json.get("sampleRateHz")?.as_f64()?;
        let channels = usize::try_from(json.get("channels")?.as_i64()?).ok()?;
        let hash = u64::from_str_radix(json.get("hash")?.as_str()?, 16).ok()?;
        Some(Print { frames, rate, channels, hash })
    }

    pub fn spell(&self, fields: &mut Vec<(String, Json)>) {
        let spelled = [("frames", Json::Number(self.frames as f64)), ("sampleRateHz", Json::Number(self.rate)), ("channels", Json::Number(self.channels as f64)), ("hash", Json::String(format!("{:016x}", self.hash)))];
        for (key, value) in spelled {
            if !fields.iter().any(|(known, _)| known == key) {
                fields.push((String::from(key), value));
            }
        }
    }
}

type Decode = fn(&[u8]) -> f32;

struct Format {
    tag: u16,
    channels: usize,
    rate: u32,
    bits: u16,
    valid: u16,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?, *bytes.get(at + 2)?, *bytes.get(at + 3)?]))
}

impl Format {
    fn parse(body: &[u8]) -> Option<Format> {
        let mut tag = u16_at(body, 0)?;
        let bits = u16_at(body, 14)?;
        let mut valid = bits;
        if tag == FORMAT_EXTENSIBLE {
            tag = u16_at(body, 24)?;
            valid = u16_at(body, 18).filter(|&valid| valid > 0).map_or(bits, |valid| valid.min(bits));
        }
        let channels = usize::from(u16_at(body, 2)?);
        let rate = u32_at(body, 4)?;
        (channels > 0 && (RATE_LEAST..=RATE_MOST).contains(&rate)).then_some(Format { tag, channels, rate, bits, valid })
    }

    fn decoder(&self) -> Option<(Depth, Decode)> {
        Some(match (self.tag, self.bits) {
            (FORMAT_PCM, 8) => (Depth::Pcm16, pcm8),
            (FORMAT_PCM, 16) => (Depth::Pcm16, pcm16),
            (FORMAT_PCM, 24) => (Depth::Pcm24, pcm24),
            (FORMAT_PCM, 32) => (if self.valid <= 24 { Depth::Pcm24 } else { Depth::Float32 }, pcm32),
            (FORMAT_FLOAT, 32) => (Depth::Float32, float32),
            (FORMAT_FLOAT, 64) => (Depth::Float32, float64),
            _ => return None,
        })
    }
}

fn loudest(samples: &[f32]) -> u8 {
    let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    (peak * PEAK_STEPS).round().min(PEAK_STEPS) as u8
}

pub fn quantized(sample: f32) -> i16 {
    (sample * SCALE_16).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

impl Wave {
    pub fn missing(name: String, path: Option<String>) -> Wave {
        Wave { name, path, rate: f64::from(SAMPLE_RATE), channels: 1, depth: Depth::Pcm16, samples: Vec::new(), fine: Vec::new(), coarse: Vec::new(), written: OnceLock::new(), print: OnceLock::new() }
    }

    pub fn renamed(&self, name: &str) -> Wave {
        Wave { name: String::from(name), path: self.path.clone(), rate: self.rate, channels: self.channels, depth: self.depth, samples: self.samples.clone(), fine: self.fine.clone(), coarse: self.coarse.clone(), written: OnceLock::new(), print: OnceLock::from(self.print()) }
    }

    pub fn sound(name: String, rate: f64, channels: usize, depth: Depth, samples: Vec<f32>) -> Wave {
        let fine: Vec<u8> = samples.chunks(FINE * channels).map(loudest).collect();
        let coarse = fine.chunks(COARSE / FINE).map(|run| run.iter().copied().max().unwrap_or(0)).collect();
        LazyLock::force(&KERNEL);
        Wave { name, path: None, rate, channels, depth, samples, fine, coarse, written: OnceLock::new(), print: OnceLock::new() }
    }

    pub fn print(&self) -> Print {
        *self.print.get_or_init(|| Print { frames: self.frames(), rate: self.rate, channels: self.channels, hash: fnv1a(self.samples.iter().flat_map(|sample| sample.to_bits().to_le_bytes())) })
    }

    pub fn holds(&self, print: Print) -> bool {
        self.frames() == print.frames && self.rate == print.rate && self.channels == print.channels && self.print() == print
    }

    fn header(&self) -> Vec<(String, Json)> {
        vec![(String::from("name"), Json::String(self.name.clone())), (String::from("sampleRateHz"), Json::Number(self.rate)), (String::from("channels"), Json::Number(self.channels as f64))]
    }

    fn sourced(&self, fields: &mut Vec<(String, Json)>) {
        if let Some(path) = &self.path {
            fields.push((String::from("sourcePath"), Json::String(path.clone())));
        }
    }

    fn summed(&self) -> Vec<(String, Json)> {
        let mut fields = self.header();
        fields.push((String::from("seconds"), Json::Number(self.frames() as f64 / self.rate)));
        fields.push((String::from("sampleFormat"), Json::from(self.depth.name())));
        self.sourced(&mut fields);
        fields
    }

    pub fn summary(&self) -> Json {
        Json::Object(self.summed())
    }

    pub fn outline(&self) -> Json {
        let mut fields = self.summed();
        self.print().spell(&mut fields);
        Json::Object(fields)
    }

    pub fn to_json(&self) -> Json {
        let mut fields = self.header();
        self.sourced(&mut fields);
        fields.push((self.depth.key(), Json::Array(self.encoded())));
        Json::Object(fields)
    }

    fn encoded(&self) -> Vec<Json> {
        let mut bytes = Vec::with_capacity(base64::BYTES_PER_LINE);
        self.samples.chunks(base64::BYTES_PER_LINE / self.depth.width()).map(|line| {
            bytes.clear();
            line.iter().for_each(|&sample| self.depth.put(sample, &mut bytes));
            Json::String(base64::encode(&bytes))
        }).collect()
    }

    pub fn encoded_in(json: &Json) -> bool {
        Depth::ALL.iter().any(|depth| json.get(&depth.key()).is_some())
    }

    pub fn to_json_at(&self, depth: usize) -> Json {
        let (written, text) = self.written.get_or_init(|| {
            let text = self.to_json().write_at(depth);
            (depth, Arc::from(text))
        });
        if *written == depth { Json::Raw(Arc::clone(text)) } else { self.to_json() }
    }

    pub fn from_json(json: &Json) -> Option<Wave> {
        let name = String::from(json.get("name").and_then(Json::as_str)?);
        let rate = json.get("sampleRateHz").and_then(Json::as_f64).filter(|rate| (f64::from(RATE_LEAST)..=f64::from(RATE_MOST)).contains(rate))?;
        let channels = json.get("channels").and_then(Json::as_i64).map_or(1, |channels| channels.clamp(1, 2) as usize);
        let (depth, lines) = Depth::ALL.iter().find_map(|&depth| Some((depth, json.get(&depth.key())?.as_array()?)))?;
        let bytes = base64::bytes(lines.iter().filter_map(Json::as_str))?;
        let stride = depth.width() * channels;
        if bytes.len() / stride > rate as usize * LONGEST_SECONDS {
            return None;
        }
        let samples = bytes[..bytes.len() / stride * stride].chunks_exact(depth.width()).map(|sample| depth.read(sample)).collect();
        let mut wave = Wave::sound(name, rate, channels, depth, samples);
        wave.path = json.get("sourcePath").and_then(Json::as_str).map(String::from);
        Some(wave)
    }

    pub fn parse(name: String, path: String, bytes: &[u8]) -> Result<Wave, Refusal> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(Refusal::Unreadable);
        }
        let (mut format, mut data) = (None, None);
        let mut at = 12;
        while let Some(size) = u32_at(bytes, at + 4) {
            let size = size as usize;
            let body = &bytes[(at + 8).min(bytes.len())..(at + 8).saturating_add(size).min(bytes.len())];
            match &bytes[at..at + 4] {
                b"fmt " => format = Format::parse(body),
                b"data" => data = Some(body),
                _ => {}
            }
            at = (at + 8).saturating_add(size).saturating_add(size & 1).min(bytes.len());
        }
        let (Some(format), Some(data)) = (format, data) else {
            return Err(Refusal::Unreadable);
        };
        let (depth, decode) = format.decoder().ok_or(Refusal::Unreadable)?;
        let width = usize::from(format.bits / 8);
        let stride = width * format.channels;
        let frames = data.len() / stride;
        if frames > format.rate as usize * LONGEST_SECONDS {
            return Err(Refusal::TooLong);
        }
        let channels = format.channels.min(2);
        let mut samples = Vec::with_capacity(frames * channels);
        for frame in data.chunks_exact(stride) {
            for channel in 0..channels {
                samples.push(depth.quantized(decode(&frame[channel * width..(channel + 1) * width])));
            }
        }
        let mut wave = Wave::sound(name, f64::from(format.rate), channels, depth, samples);
        wave.path = Some(path);
        Ok(wave)
    }

    pub fn wav(&self) -> Vec<u8> {
        self.wav_headed(false)
    }

    pub fn wav_headed(&self, plain: bool) -> Vec<u8> {
        let mut file = Wav::headed(self.rate.round() as u32, self.frames(), plain);
        for frame in self.samples.chunks(self.channels) {
            file.append(&frame[..1], &frame[self.channels - 1..]);
        }
        file.finish()
    }

    pub fn lossless_wav(&self) -> Vec<u8> {
        let width = self.depth.width();
        let tag = if self.depth == Depth::Float32 { FORMAT_FLOAT } else { FORMAT_PCM };
        let rate = self.rate.round() as u32;
        let block = width * self.channels;
        let data = self.samples.len() * width;
        let mut bytes = Vec::with_capacity(PLAIN_HEADER_BYTES + data);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((PLAIN_HEADER_BYTES - 8 + data) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&PLAIN_FORMAT_BYTES.to_le_bytes());
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&(self.channels as u16).to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * block as u32).to_le_bytes());
        bytes.extend_from_slice(&(block as u16).to_le_bytes());
        bytes.extend_from_slice(&((width * 8) as u16).to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(data as u32).to_le_bytes());
        for &sample in &self.samples {
            self.depth.put(sample, &mut bytes);
        }
        bytes
    }

    pub fn reversed(self) -> Wave {
        let samples = self.samples.chunks(self.channels).rev().flatten().copied().collect();
        Wave::sound(self.name, self.rate, self.channels, self.depth, samples)
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn mono(&self, frame: usize) -> f64 {
        let at = frame * self.channels;
        let left = f64::from(self.samples[at]);
        if self.channels == 2 { (left + f64::from(self.samples[at + 1])) * 0.5 } else { left }
    }

    pub fn likeness(&self, from: f64, seconds: f64) -> Likeness {
        let start = ((from.max(0.0) * self.rate) as usize).min(self.frames());
        let length = ((seconds.max(0.0) * self.rate) as usize).min(self.frames() - start);
        let mut levels = [0.0f64; LIKENESS_STEPS];
        let (mut power, mut slope, mut last) = (0.0, 0.0, 0.0);
        for at in 0..length {
            let sample = self.mono(start + at);
            let level = &mut levels[at * LIKENESS_STEPS / length];
            *level = level.max(sample.abs());
            power += sample * sample;
            slope += (sample - last) * (sample - last);
            last = sample;
        }
        let loudest = levels.iter().copied().fold(0.0, f64::max);
        if loudest > 0.0 {
            levels = levels.map(|level| level / loudest);
        }
        let hz = if power > 0.0 { self.rate / std::f64::consts::PI * (slope / (4.0 * power)).sqrt().min(1.0).asin() } else { 0.0 };
        Likeness { levels, hz }
    }

    pub fn same_sound(&self, other: &Wave) -> bool {
        self.rate == other.rate && self.channels == other.channels && self.depth == other.depth && self.samples == other.samples
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate
    }

    pub fn at(&self, frame: f64, step: f64) -> (f32, f32) {
        let stretch = step.max(1.0);
        let reach = ZEROS as f64 * stretch;
        let first = ((frame - reach).floor() as i64 + 1).max(0);
        let last = ((frame + reach).ceil() as i64 - 1).min(self.frames() as i64 - 1);
        if first > last {
            return (0.0, 0.0);
        }
        let table = KERNEL.as_slice();
        let per = PER_ZERO as f64 / stretch;
        let (mut left, mut right) = (0.0f32, 0.0f32);
        for k in first..=last {
            let t = (frame - k as f64).abs() * per;
            let i = t as usize;
            let weight = table[i] + (table[i + 1] - table[i]) * (t - i as f64) as f32;
            let at = k as usize * self.channels;
            let l = self.samples[at];
            let r = if self.channels == 2 { self.samples[at + 1] } else { l };
            left += l * weight;
            right += r * weight;
        }
        let gain = 1.0 / stretch as f32;
        (left * gain, right * gain)
    }

    pub fn peak(&self, from: f64, to: f64) -> u8 {
        if to <= 0.0 || from >= self.frames() as f64 || to <= from {
            return 0;
        }
        if to - from < FINE as f64 {
            let first = (from.max(0.0) as usize).min(self.frames());
            let last = (to.ceil() as usize).clamp(first, self.frames());
            return loudest(&self.samples[first * self.channels..last * self.channels]);
        }
        let (rung, bucket) = if to - from >= COARSE as f64 { (&self.coarse, COARSE) } else { (&self.fine, FINE) };
        let last = ((to / bucket as f64).ceil() as usize).min(rung.len());
        let first = ((from.max(0.0) / bucket as f64) as usize).min(last);
        rung[first..last].iter().copied().max().unwrap_or(0)
    }
}
