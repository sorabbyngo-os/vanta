use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

use vanta_controls::protocol::SpeakerTestChannel;

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

const STREAM_MARKER: &str = "vanta-speaker-test";

pub struct SpeakerTestController {
    directory: PathBuf,
    recording_path: PathBuf,
    recording_error_path: PathBuf,
    recording: Option<Child>,
    playback: Option<Child>,
    sink_input: Option<u32>,
    paused_media_players: Vec<String>,
}

impl SpeakerTestController {
    pub fn new() -> Result<Self, String> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);

        let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let directory = base.join(format!("vanta-speaker-test-{}-{id}", std::process::id()));

        fs::create_dir(&directory)
            .map_err(|error| format!("could not create speaker-test directory: {error}"))?;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("could not secure speaker-test directory: {error}"))?;

        let recording_path = directory.join("recording.wav");
        let recording_error_path = directory.join("recording.log");

        Ok(Self {
            directory,
            recording_path,
            recording_error_path,
            recording: None,
            playback: None,
            sink_input: None,
            paused_media_players: Vec::new(),
        })
    }

    pub fn start_recording(&mut self, source_name: &str) -> Result<(), String> {
        if self.recording.is_some() {
            return Err("speaker-test recording is already active".to_owned());
        }

        if self.recording_path.exists() {
            fs::remove_file(&self.recording_path)
                .map_err(|error| format!("could not replace previous recording: {error}"))?;
        }

        let error_log = fs::File::create(&self.recording_error_path)
            .map_err(|error| format!("could not create recording diagnostics: {error}"))?;

        let mut child = Command::new("pw-record")
            .args([
                "--target",
                source_name,
                "--rate",
                "48000",
                "--channels",
                "2",
                "--channel-map",
                "FL,FR",
                "--format",
                "s16",
                "--container",
                "wav",
            ])
            .arg(&self.recording_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(error_log))
            .spawn()
            .map_err(|error| format!("could not start speaker-test recording: {error}"))?;

        thread::sleep(Duration::from_millis(150));
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("could not inspect recorder process: {error}"))?
        {
            let details = fs::read_to_string(&self.recording_error_path).unwrap_or_default();
            return Err(format!(
                "speaker-test recorder exited during startup ({status}): {}",
                details.trim()
            ));
        }

        self.recording = Some(child);
        Ok(())
    }

    pub fn stop_recording(&mut self) -> Result<(), String> {
        let Some(mut child) = self.recording.take() else {
            return Ok(());
        };

        // SIGINT lets pw-record finalize the WAV header before exiting.
        let signal_result = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
        let status = child
            .wait()
            .map_err(|error| format!("could not wait for speaker-test recorder: {error}"))?;

        if !status.success() {
            let details = fs::read_to_string(&self.recording_error_path).unwrap_or_default();
            return Err(format!(
                "speaker-test recorder exited with {status}: {}",
                details.trim()
            ));
        }

        if signal_result != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(format!(
                    "could not stop speaker-test recorder cleanly: {error}"
                ));
            }
        }

        let metadata = fs::metadata(&self.recording_path)
            .map_err(|error| format!("speaker-test recording was not created: {error}"))?;

        if metadata.len() <= 44 {
            let _ = fs::remove_file(&self.recording_path);
            return Err("speaker-test recording is empty".to_owned());
        }

        fs::set_permissions(&self.recording_path, fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("could not secure speaker-test recording: {error}"))?;

        Ok(())
    }

    pub fn start_playback(
        &mut self,
        sink_name: &str,
        channel: SpeakerTestChannel,
    ) -> Result<(), String> {
        self.stop_playback();

        if self.recording.is_some() {
            return Err("stop recording before playing the speaker test".to_owned());
        }

        if !self.recording_path.is_file() {
            return Err("record a speaker test before playback".to_owned());
        }

        self.pause_media_players();

        let child = match Command::new("pw-play")
            .args(["--target", sink_name])
            .args(["--properties", "application.name=vanta-speaker-test"])
            .arg(&self.recording_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                self.resume_media_players();
                return Err(format!("could not start speaker-test playback: {error}"));
            }
        };

        self.playback = Some(child);

        let route_result = self
            .move_to_sink(sink_name)
            .and_then(|()| self.apply_channel(channel));

        if let Err(error) = route_result {
            self.stop_playback();
            return Err(error);
        }

        Ok(())
    }

    pub fn set_playback_route(
        &mut self,
        sink_name: &str,
        channel: SpeakerTestChannel,
    ) -> Result<(), String> {
        if self.playback.is_none() {
            return Err("speaker-test playback is not active".to_owned());
        }

        self.move_to_sink(sink_name)?;
        self.apply_channel(channel)
    }

    pub fn refresh(&mut self) {
        let finished = self
            .playback
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))));

        if finished {
            self.playback = None;
            self.sink_input = None;
            self.resume_media_players();
        }
    }

    pub fn stop_playback(&mut self) {
        if let Some(mut child) = self.playback.take() {
            let _ = child.kill();
            let _ = child.wait();
        }

        self.sink_input = None;
        self.resume_media_players();
    }

    // Pause only MPRIS players that report Playing. Keep the exact bus names
    // whose Pause call succeeded so we never resume media Vanta did not pause.
    fn pause_media_players(&mut self) {
        if !self.paused_media_players.is_empty() {
            return;
        }

        let Ok(output) = Command::new("busctl")
            .args(["--user", "--no-pager", "--list"])
            .output()
        else {
            return;
        };

        if !output.status.success() {
            return;
        }

        let names = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
            .map(str::to_owned)
            .collect::<Vec<_>>();

        for name in names {
            let status = Command::new("busctl")
                .args([
                    "--user",
                    "--no-pager",
                    "--value",
                    "get-property",
                    &name,
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player",
                    "PlaybackStatus",
                ])
                .output();

            let is_playing = status
                .ok()
                .filter(|result| result.status.success())
                .map(|result| {
                    String::from_utf8_lossy(&result.stdout)
                        .trim()
                        .trim_matches('"')
                        == "Playing"
                })
                .unwrap_or(false);

            if !is_playing {
                continue;
            }

            let paused = Command::new("busctl")
                .args([
                    "--user",
                    "--no-pager",
                    "call",
                    &name,
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player",
                    "Pause",
                ])
                .status()
                .is_ok_and(|status| status.success());

            if paused {
                self.paused_media_players.push(name);
            }
        }
    }

    fn resume_media_players(&mut self) {
        for name in std::mem::take(&mut self.paused_media_players) {
            // A player may have exited while the speaker test was running.
            // Ignore that case and continue restoring the remaining players.
            let _ = Command::new("busctl")
                .args([
                    "--user",
                    "--no-pager",
                    "call",
                    &name,
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player",
                    "Play",
                ])
                .status();
        }
    }

    fn find_sink_input(&mut self) -> Result<u32, String> {
        if let Some(index) = self.sink_input {
            return Ok(index);
        }

        // PipeWire creates the pw-play stream asynchronously. Retry briefly
        // instead of failing because pactl queried it too early.
        for _ in 0..30 {
            let output = Command::new("pactl")
                .args(["-f", "json", "list", "sink-inputs"])
                .output()
                .map_err(|error| format!("could not inspect audio playback streams: {error}"))?;

            if output.status.success() {
                let streams: Value = serde_json::from_slice(&output.stdout)
                    .map_err(|error| format!("invalid audio stream response: {error}"))?;

                if let Some(stream) = streams.as_array().and_then(|items| {
                    items.iter().find(|item| {
                        item.get("properties")
                            .and_then(|properties| properties.get("application.name"))
                            .and_then(Value::as_str)
                            == Some(STREAM_MARKER)
                    })
                }) {
                    let index = stream
                        .get("index")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| "speaker-test playback stream has no index".to_owned())?
                        as u32;

                    self.sink_input = Some(index);
                    return Ok(index);
                }
            }

            if self
                .playback
                .as_mut()
                .is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))))
            {
                self.playback = None;
                return Err(
                    "speaker-test playback exited before its audio stream appeared".to_owned(),
                );
            }

            thread::sleep(Duration::from_millis(50));
        }

        Err("speaker-test playback stream did not appear within 1.5 seconds".to_owned())
    }

    fn move_to_sink(&mut self, sink_name: &str) -> Result<(), String> {
        let index = self.find_sink_input()?;
        let output = Command::new("pactl")
            .args(["move-sink-input", &index.to_string(), sink_name])
            .output()
            .map_err(|error| format!("could not switch speaker-test output: {error}"))?;

        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }

    fn apply_channel(&mut self, channel: SpeakerTestChannel) -> Result<(), String> {
        let index = self.find_sink_input()?;
        let volumes = match channel {
            SpeakerTestChannel::Left => ["100%", "0%"],
            SpeakerTestChannel::Right => ["0%", "100%"],
            SpeakerTestChannel::Both => ["100%", "100%"],
        };

        let output = Command::new("pactl")
            .args([
                "set-sink-input-volume",
                &index.to_string(),
                volumes[0],
                volumes[1],
            ])
            .output()
            .map_err(|error| format!("could not set speaker-test channel: {error}"))?;

        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }

    pub fn stop_all(&mut self) {
        self.stop_playback();

        if let Some(mut child) = self.recording.take() {
            // Gracefully close the WAV file when the controller is shutting down.
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGINT);
            }
            let _ = child.wait();
        }

        let _ = fs::remove_dir_all(&self.directory);
    }
}

impl Drop for SpeakerTestController {
    fn drop(&mut self) {
        self.stop_all();
    }
}
