use std::{
    f32::consts::TAU,
    io::Write,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const SAMPLE_RATE: u32 = 48_000;
const RING_DURATION: Duration = Duration::from_secs(55);

pub struct AlarmRinger {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl AlarmRinger {
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }

    pub fn start(&mut self, volume_percent: u32) {
        self.stop();

        if volume_percent == 0 {
            eprintln!("vanta-shell: alarm sound skipped: volume is zero");
            return;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);

        let worker = thread::Builder::new()
            .name("vanta-alarm-ringer".into())
            .spawn(move || {
                let wav = alarm_wav(volume_percent);

                let mut child = match Command::new("pw-play")
                    .args([
                        "--media-category",
                        "Alarm",
                        "--media-role",
                        "Alarm",
                        "--properties",
                        "application.name=vanta-alarm",
                    ])
                    .arg("-")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(child) => child,
                    Err(error) => {
                        eprintln!("vanta-shell: could not start alarm audio: {error}");
                        return;
                    }
                };

                let Some(mut stdin) = child.stdin.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                };

                let writer = thread::Builder::new()
                    .name("vanta-alarm-audio-stream".into())
                    .spawn(move || {
                        let _ = stdin.write_all(&wav);
                    });

                let started = Instant::now();

                loop {
                    if worker_stop.load(Ordering::Relaxed) || started.elapsed() >= RING_DURATION {
                        let _ = child.kill();
                        break;
                    }

                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) => thread::sleep(Duration::from_millis(40)),
                        Err(error) => {
                            eprintln!("vanta-shell: alarm player error: {error}");
                            let _ = child.kill();
                            break;
                        }
                    }
                }

                let _ = child.wait();

                if let Ok(writer) = writer {
                    let _ = writer.join();
                }
            });

        match worker {
            Ok(worker) => {
                self.stop = stop;
                self.worker = Some(worker);
                eprintln!("vanta-shell: alarm escalation started: 3 rounds, 55 seconds maximum");
            }
            Err(error) => {
                eprintln!("vanta-shell: could not create alarm worker: {error}");
            }
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);

        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for AlarmRinger {
    fn drop(&mut self) {
        self.stop();
    }
}

fn alarm_wav(volume_percent: u32) -> Vec<u8> {
    const TOTAL_SECONDS: usize = 55;
    const ROUND_SECONDS: usize = 20;
    const ACTIVE_SECONDS: f32 = 15.0;

    // Each round has a different recognizable pitch combination.
    const TONES: [[f32; 3]; 3] = [
        [659.25, 830.61, 987.77],
        [523.25, 698.46, 880.00],
        [783.99, 987.77, 1174.66],
    ];

    let sample_count = SAMPLE_RATE as usize * TOTAL_SECONDS;
    let gain = volume_percent.min(100) as f32 / 100.0 * 0.42;
    let mut pcm = Vec::with_capacity(sample_count * 2);

    for index in 0..sample_count {
        let time = index as f32 / SAMPLE_RATE as f32;
        let round = (time as usize / ROUND_SECONDS).min(2);
        let round_time = time - (round * ROUND_SECONDS) as f32;
        let cycle = round_time % 0.85;

        // Five-second quiet gap after the first two rounds.
        let active = round_time < ACTIVE_SECONDS && cycle < 0.58;

        let envelope = if active {
            let attack = (cycle / 0.012).clamp(0.0, 1.0);
            let decay = (-cycle / 0.42).exp() * 0.55 + 0.45;
            attack * decay
        } else {
            0.0
        };

        let frequencies = TONES[round];

        let fundamental = ((TAU * frequencies[0] * time).sin()
            + (TAU * frequencies[1] * time).sin()
            + (TAU * frequencies[2] * time).sin())
            / 3.0;

        let harmonics = ((TAU * frequencies[0] * 2.0 * time).sin()
            + (TAU * frequencies[1] * 2.0 * time).sin()
            + (TAU * frequencies[2] * 2.0 * time).sin())
            / 3.0;

        let sample = ((fundamental * 0.82 + harmonics * 0.18) * envelope * gain).clamp(-1.0, 1.0);

        pcm.extend_from_slice(&((sample * i16::MAX as f32) as i16).to_le_bytes());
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
