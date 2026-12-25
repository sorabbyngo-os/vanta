use std::{
    f32::consts::TAU,
    io::Write,
    process::{Command, Stdio},
    thread,
};

const SAMPLE_RATE: u32 = 48_000;
const MAX_GAIN: f32 = 0.42;

fn notification_wav(volume_percent: u32, duration_ms: u32) -> Vec<u8> {
    let duration_ms = duration_ms.clamp(200, 1000);
    let sample_count = (SAMPLE_RATE as u64 * duration_ms as u64 / 1000) as usize;
    let gain = volume_percent.min(100) as f32 / 100.0 * MAX_GAIN;
    let mut pcm = Vec::with_capacity(sample_count * 2);

    // Three simultaneous bell frequencies with a shared natural decay.
    const FREQ_LOW: f32 = 659.25;
    const FREQ_MID: f32 = 830.61;
    const FREQ_HIGH: f32 = 987.77;

    for index in 0..sample_count {
        let time = index as f32 / SAMPLE_RATE as f32;
        let progress = index as f32 / sample_count.max(1) as f32;

        let fundamental = ((TAU * FREQ_LOW * time).sin()
            + (TAU * FREQ_MID * time).sin()
            + (TAU * FREQ_HIGH * time).sin())
            / 3.0;

        let harmonics = ((TAU * FREQ_LOW * 2.0 * time).sin()
            + (TAU * FREQ_MID * 2.0 * time).sin()
            + (TAU * FREQ_HIGH * 2.0 * time).sin())
            / 3.0;

        let attack = (time / 0.004).clamp(0.0, 1.0);
        let decay = (-time / 0.19).exp();
        let release = ((1.0 - progress) / 0.10).clamp(0.0, 1.0);
        let envelope = attack * decay * release;

        let mixed = fundamental * 0.82 + harmonics * 0.18;
        let sample = (mixed * envelope * gain).clamp(-1.0, 1.0);
        let value = (sample * i16::MAX as f32) as i16;
        pcm.extend_from_slice(&value.to_le_bytes());
    }

    let data_size = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_size).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    wav.extend_from_slice(&pcm);

    wav
}

pub fn play_notification_tone(volume_percent: u32, duration_ms: u32) {
    if volume_percent == 0 {
        eprintln!("vanta-shell: notification sound skipped: volume is zero");
        return;
    }

    eprintln!(
        "vanta-shell: starting notification chime: volume={}%, duration={}ms",
        volume_percent, duration_ms
    );

    let spawn_result = thread::Builder::new()
        .name("vanta-notification-audio".into())
        .spawn(move || {
            let wav = notification_wav(volume_percent, duration_ms);
            let wav_bytes = wav.len();

            let mut child = match Command::new("pw-play")
                .args([
                    "--media-category",
                    "Notification",
                    "--media-role",
                    "Notification",
                    "--properties",
                    "application.name=vanta-notification",
                ])
                .arg("-")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(error) => {
                    eprintln!("vanta-shell: could not start notification audio: {error}");
                    return;
                }
            };

            let write_result = {
                match child.stdin.take() {
                    Some(mut stdin) => stdin.write_all(&wav),
                    None => {
                        eprintln!("vanta-shell: pw-play stdin pipe unavailable");
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                }
            };

            if let Err(error) = write_result {
                eprintln!("vanta-shell: could not stream notification tone: {error}");
                let _ = child.kill();
            }

            match child.wait_with_output() {
                Ok(output) => {
                    eprintln!(
                        "vanta-shell: notification audio player exited: {}, WAV={} bytes",
                        output.status, wav_bytes
                    );

                    if !output.stderr.is_empty() {
                        eprintln!(
                            "vanta-shell: pw-play diagnostic: {}",
                            String::from_utf8_lossy(&output.stderr).trim()
                        );
                    }
                }
                Err(error) => {
                    eprintln!("vanta-shell: could not collect pw-play result: {error}");
                }
            }
        });

    if let Err(error) = spawn_result {
        eprintln!("vanta-shell: could not create notification audio worker: {error}");
    }
}
