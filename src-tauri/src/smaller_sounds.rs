//! Dictionary Tools: Make sounds smaller. The MP3 and WAV sounds in an `.mdd` are encoded
//! again as MP3 at a lower bitrate, keeping stereo sounds stereo and mono ones mono, and a
//! new `.mdd` is built in the work folder. The dictionary's own file is never changed.

use crate::archive_tools::{build_resource_project, extract, valid_component};
use crate::mdict::MdictFile;
use mp3lame_encoder::{Bitrate, Builder, FlushNoGap, InterleavedPcm, Mode, MonoPcm, Quality};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as AudioError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use tauri::ipc::Channel;

const SOUNDS: &[&str] = &["mp3", "wav"];
/// Longer recordings are left as they are: about ten minutes at 48 kHz.
const MAX_SAMPLES: usize = 30_000_000;

static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

fn is_sound(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| SOUNDS.contains(&extension.to_ascii_lowercase().as_str()))
}

#[derive(Serialize)]
pub struct SoundCount {
    sounds: usize,
    /// The size of the whole `.mdd`.
    bytes: u64,
}

/// How many MP3 and WAV sounds an `.mdd` has, to offer making them smaller.
#[tauri::command]
pub async fn count_sounds(source: PathBuf) -> Result<SoundCount, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let archive = MdictFile::open(&source, true).map_err(|error| error.to_string())?;
        let sounds = archive.keys.iter().filter(|key| is_sound(&key.text)).count();
        let bytes = fs::metadata(&source).map(|data| data.len()).unwrap_or(0);
        Ok(SoundCount { sounds, bytes })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Clone, Serialize)]
pub struct Progress {
    /// extracting, encoding or building.
    stage: &'static str,
    done: usize,
    total: usize,
}

#[derive(Serialize)]
pub struct Smaller {
    path: PathBuf,
    before: u64,
    after: u64,
    /// Sounds encoded again; the rest were already small or could not be read, and are kept.
    smaller: usize,
    sounds: usize,
}

#[tauri::command]
pub fn cancel_smaller_sounds() {
    CANCEL.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn make_sounds_smaller(
    source: PathBuf, destination: PathBuf, bitrate: u32, progress: Channel<Progress>,
) -> Result<Smaller, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("Sounds are already being made smaller.".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let result = tauri::async_runtime::spawn_blocking(move || run(&source, &destination, bitrate, &progress))
        .await
        .map_err(|error| error.to_string())
        .and_then(|result| result);
    BUSY.store(false, Ordering::SeqCst);
    result
}

fn bitrate(kbps: u32) -> Option<Bitrate> {
    Some(match kbps {
        32 => Bitrate::Kbps32,
        40 => Bitrate::Kbps40,
        48 => Bitrate::Kbps48,
        64 => Bitrate::Kbps64,
        _ => return None,
    })
}

fn run(source: &Path, destination: &Path, kbps: u32, progress: &Channel<Progress>) -> Result<Smaller, String> {
    let rate = bitrate(kbps).ok_or("Choose 32, 40, 48 or 64 kbps.")?;
    if !source.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("mdd")) {
        return Err("Choose an .mdd file.".into());
    }
    let stem = source.file_stem().and_then(|stem| stem.to_str()).filter(|stem| valid_component(stem))
        .ok_or("The file name cannot be used.")?;
    // A folder of its own, so nothing already in the work folder is replaced.
    let work = destination.join(format!("{stem}-smaller"));
    if work.exists() {
        return Err(format!("{} already exists. Move or delete it first.", work.display()));
    }
    fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    let result = shrink_archive(source, &work, rate, progress);
    if result.is_err() {
        let _ = fs::remove_dir_all(&work);
    }
    result
}

fn shrink_archive(source: &Path, work: &Path, rate: Bitrate, progress: &Channel<Progress>) -> Result<Smaller, String> {
    let _ = progress.send(Progress { stage: "extracting", done: 0, total: 0 });
    let (project, damaged) = extract(source, work).map_err(|error| error.to_string())?;
    // The smaller copy would quietly leave those files out.
    if damaged > 0 {
        return Err(format!(
            "{damaged} file{} in this .mdd could not be read, so a smaller copy would leave {} out. Repair the file first.",
            if damaged == 1 { "" } else { "s" },
            if damaged == 1 { "it" } else { "them" },
        ));
    }
    let mut files = Vec::new();
    collect_sounds(&project.join("resources"), &mut files).map_err(|error| error.to_string())?;

    let total = files.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let smaller_count = AtomicUsize::new(0);
    let failure_slot = Mutex::new(None);
    let last_report = Mutex::new(Instant::now());
    let threads = std::thread::available_parallelism().map_or(2, |count| count.get()).clamp(1, 8);
    let (files, next, done, smaller, failure, last_report) = (&files, &next, &done, &smaller_count, &failure_slot, &last_report);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let progress = progress.clone();
            scope.spawn(move || loop {
                if CANCEL.load(Ordering::SeqCst) || failure.lock().unwrap().is_some() {
                    break;
                }
                let Some(path) = files.get(next.fetch_add(1, Ordering::SeqCst)) else { break };
                // A file that crashes the decoder is kept as it is, like one it cannot read.
                let shrunk = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| shrink_file(path, rate)));
                match shrunk.unwrap_or(Ok(false)) {
                    Ok(true) => {
                        smaller.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok(false) => {}
                    Err(error) => *failure.lock().unwrap() = Some(format!("{}: {error}", path.display())),
                }
                let finished = done.fetch_add(1, Ordering::SeqCst) + 1;
                let mut last = last_report.lock().unwrap();
                if last.elapsed() >= Duration::from_millis(250) || finished == total {
                    *last = Instant::now();
                    let _ = progress.send(Progress { stage: "encoding", done: finished, total });
                }
            });
        }
    });
    if CANCEL.load(Ordering::SeqCst) {
        return Err("Cancelled. The original file is unchanged.".into());
    }
    if let Some(error) = failure_slot.into_inner().unwrap() {
        return Err(error);
    }

    let _ = progress.send(Progress { stage: "building", done: total, total });
    let built = build_resource_project(&project, work).map_err(|error| error.to_string())?;
    // The extracted files are only needed to build it.
    let _ = fs::remove_dir_all(&project);
    let size = |path: &Path| fs::metadata(path).map(|data| data.len()).unwrap_or(0);
    Ok(Smaller {
        before: size(source),
        after: size(&built),
        path: built,
        smaller: smaller_count.into_inner(),
        sounds: total,
    })
}

fn collect_sounds(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_sounds(&path, files)?;
        } else if path.file_name().and_then(|name| name.to_str()).is_some_and(is_sound) {
            files.push(path);
        }
    }
    Ok(())
}

/// Encodes one sound again, keeping it under its own name. A sound that cannot be read, or
/// would not get at least 10% smaller, is kept as it is.
fn shrink_file(path: &Path, rate: Bitrate) -> std::io::Result<bool> {
    let original = fs::read(path)?;
    let size = original.len() as u64;
    let Some(encoded) = decode(original).and_then(|mut pcm| {
        trim_end_silence(&mut pcm);
        encode(&pcm, rate)
    }) else {
        return Ok(false);
    };
    if encoded.len() as u64 * 10 >= size * 9 {
        return Ok(false);
    }
    // Named after the whole file name, so a.mp3 and a.wav on other threads never share it.
    let mut partial = path.as_os_str().to_owned();
    partial.push(".shrinking");
    let partial = PathBuf::from(partial);
    fs::write(&partial, &encoded)?;
    fs::rename(&partial, path)?;
    Ok(true)
}

/// A decoded sound: 16-bit samples, interleaved when it is stereo.
struct Pcm {
    samples: Vec<i16>,
    /// 1 or 2: a sound with more channels is mixed down to stereo.
    channels: usize,
    rate: u32,
}

fn decode(bytes: Vec<u8>) -> Option<Pcm> {
    let stream = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(&Hint::new(), stream, &FormatOptions::default(), &MetadataOptions::default())
        .ok()?
        .format;
    let track = format.default_track()?;
    let (id, parameters) = (track.id, track.codec_params.clone());
    let mut decoder = symphonia::default::get_codecs().make(&parameters, &DecoderOptions::default()).ok()?;
    let mut pcm = Pcm { samples: Vec::new(), channels: 0, rate: 0 };
    // One buffer for the whole sound, made larger when a packet does not fit.
    let mut buffer: Option<SampleBuffer<i16>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(AudioError::IoError(_)) => break,
            Err(_) => return None,
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged frame is skipped, as players do.
            Err(AudioError::DecodeError(_)) => continue,
            Err(_) => return None,
        };
        let spec = *decoded.spec();
        let source = spec.channels.count().max(1);
        let channels = source.min(2);
        if pcm.rate != 0 && (spec.rate != pcm.rate || channels != pcm.channels) {
            return None;
        }
        (pcm.rate, pcm.channels) = (spec.rate, channels);
        if buffer.as_ref().is_none_or(|buffer| buffer.capacity() < decoded.capacity() * source) {
            buffer = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
        }
        let Some(buffer) = buffer.as_mut() else { return None };
        buffer.copy_interleaved_ref(decoded);
        if source <= 2 {
            pcm.samples.extend_from_slice(buffer.samples());
        } else {
            // Odd channels go left and even ones right.
            for frame in buffer.samples().chunks(source) {
                for side in 0..2 {
                    let (sum, count) = frame.iter().skip(side).step_by(2)
                        .fold((0i32, 0i32), |(sum, count), &sample| (sum + i32::from(sample), count + 1));
                    pcm.samples.push((sum / count.max(1)) as i16);
                }
            }
        }
        if pcm.samples.len() > MAX_SAMPLES {
            return None;
        }
    }
    (!pcm.samples.is_empty() && pcm.rate > 0).then_some(pcm)
}

/// Samples this quiet or quieter count as silence: about -50 dB.
const SILENCE: i16 = 100;
/// Kept after the last sound, so a word does not end abruptly: a tenth of a second.
const KEPT_TAIL_MS: u32 = 100;

/// Cuts the silence at the end of a sound, keeping a short quiet tail. A sound that is silent
/// throughout is left as it is.
fn trim_end_silence(pcm: &mut Pcm) {
    let channels = pcm.channels.max(1);
    let Some(last) = pcm.samples.chunks(channels).rposition(|frame| frame.iter().any(|sample| sample.unsigned_abs() > SILENCE as u16)) else {
        return;
    };
    let keep = last + 1 + (pcm.rate * KEPT_TAIL_MS / 1000) as usize;
    if keep * channels < pcm.samples.len() {
        pcm.samples.truncate(keep * channels);
    }
}

/// MP3 at a constant bitrate, mono or joint stereo like the sound itself. LAME picks the
/// output sample rate that suits the bitrate.
fn encode(pcm: &Pcm, rate: Bitrate) -> Option<Vec<u8>> {
    let stereo = pcm.channels == 2;
    let mut builder = Builder::new()?;
    builder.set_num_channels(if stereo { 2 } else { 1 }).ok()?;
    builder.set_sample_rate(pcm.rate).ok()?;
    builder.set_mode(if stereo { Mode::JointStereo } else { Mode::Mono }).ok()?;
    builder.set_brate(rate).ok()?;
    builder.set_quality(Quality::NearBest).ok()?;
    // No Xing/Info frame: it would need rewriting at the start once the size is known.
    builder.set_to_write_vbr_tag(false).ok()?;
    let mut encoder = builder.build().ok()?;
    let mut out = Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(pcm.samples.len()));
    if stereo {
        encoder.encode_to_vec(InterleavedPcm(&pcm.samples), &mut out).ok()?;
    } else {
        encoder.encode_to_vec(MonoPcm(&pcm.samples), &mut out).ok()?;
    }
    out.reserve(7200);
    encoder.flush_to_vec::<FlushNoGap>(&mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-second 440 Hz tone as a 16-bit WAV file, with the same sound in each channel.
    fn tone(channels: u16) -> Vec<u8> {
        let rate = 44_100u32;
        let samples: Vec<i16> = (0..rate)
            .flat_map(|n| {
                let value = ((n as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
                std::iter::repeat_n(value, channels.into())
            })
            .collect();
        let data = (samples.len() * 2) as u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2 * u32::from(channels)).to_le_bytes());
        wav.extend_from_slice(&(2 * channels).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data.to_le_bytes());
        for sample in samples {
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }

    #[test]
    fn cuts_the_silence_at_the_end() {
        // Half a second of sound, then a second of silence, in stereo at 1,000 Hz.
        let mut samples = vec![5_000i16; 1_000];
        samples.extend(std::iter::repeat_n(0i16, 2_000));
        let mut pcm = Pcm { samples, channels: 2, rate: 1_000 };
        trim_end_silence(&mut pcm);
        // The sound and a tenth of a second after it.
        assert_eq!(pcm.samples.len(), (500 + 100) * 2);

        let mut quiet = Pcm { samples: vec![0; 400], channels: 1, rate: 1_000 };
        trim_end_silence(&mut quiet);
        assert_eq!(quiet.samples.len(), 400);
    }

    #[test]
    fn encodes_sounds_as_smaller_mp3() {
        let wav = tone(1);
        let pcm = decode(wav.clone()).unwrap();
        assert_eq!((pcm.samples.len(), pcm.channels, pcm.rate), (44_100, 1, 44_100));
        let mp3 = encode(&pcm, Bitrate::Kbps32).unwrap();
        // About 4 KB for a second at 32 kbps, against 88 KB of WAV.
        assert!(mp3.len() < 8_000, "{}", mp3.len());
        assert_eq!(crate::protocol::audio_type(&mp3), Some("audio/mpeg"));
        // The MP3 reads back (LAME may lower the sample rate), and encoding it again at a lower
        // bitrate makes it smaller still.
        let again = decode(mp3.clone()).unwrap();
        assert_eq!(again.channels, 1);
        assert!(again.samples.len() as u64 * 2 >= u64::from(again.rate), "{} samples at {} Hz", again.samples.len(), again.rate);
        let high = encode(&pcm, Bitrate::Kbps64).unwrap();
        assert!(encode(&decode(high.clone()).unwrap(), Bitrate::Kbps32).unwrap().len() < high.len());

        // Stereo stays stereo.
        let stereo = decode(tone(2)).unwrap();
        assert_eq!((stereo.samples.len(), stereo.channels), (88_200, 2));
        let mp3 = encode(&stereo, Bitrate::Kbps48).unwrap();
        assert_eq!(decode(mp3.clone()).unwrap().channels, 2);
        assert!(mp3.len() < 12_000, "{}", mp3.len());

        let dir = std::env::temp_dir().join(format!("mdict-rt-smaller-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tone.wav");
        fs::write(&file, &wav).unwrap();
        assert!(shrink_file(&file, Bitrate::Kbps48).unwrap());
        assert!(fs::metadata(&file).unwrap().len() < 10_000);
        // Text is not a sound, and is kept as it is.
        let text = dir.join("note.mp3");
        fs::write(&text, b"not a sound").unwrap();
        assert!(!shrink_file(&text, Bitrate::Kbps48).unwrap());
        assert_eq!(fs::read(&text).unwrap(), b"not a sound");
        fs::remove_dir_all(dir).unwrap();
    }
}
