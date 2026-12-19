//! Native PipeWire microphone capture for live level metering.
//!
//! Audio is processed only in the PipeWire realtime callback. No samples are
//! recorded, persisted, or transmitted.

use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc, Once,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use pipewire as pw;
use pw::properties::properties;

static PIPEWIRE_INIT: Once = Once::new();

/// Owns one microphone capture stream and exposes its current peak level.
pub struct MicrophoneCapture {
    peak: Arc<AtomicU32>,
    stop_tx: SyncSender<()>,
    worker: Option<JoinHandle<()>>,
}

impl MicrophoneCapture {
    /// Start metering the named PipeWire source, or the default source.
    pub fn start(source_name: Option<&str>) -> Result<Self, String> {
        let peak = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let worker_peak = Arc::clone(&peak);
        let source_name = source_name.map(str::to_owned);

        let (stop_tx, stop_rx) = mpsc::sync_channel(1);
        let (startup_tx, startup_rx) = mpsc::sync_channel(1);

        let worker = thread::Builder::new()
            .name("vanta-microphone-meter".into())
            .spawn(move || {
                if let Err(error) = run_capture(
                    source_name.as_deref(),
                    worker_peak,
                    stop_rx,
                    startup_tx.clone(),
                ) {
                    let _ = startup_tx.send(Err(error));
                }
            })
            .map_err(|error| format!("Could not start PipeWire worker: {error}"))?;

        match startup_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                peak,
                stop_tx,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = worker.join();
                Err(format!("PipeWire worker stopped during startup: {error}"))
            }
        }
    }

    /// Return the latest peak sample level, normalized to 0.0–1.0.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.peak.load(Ordering::Relaxed))
    }

    /// Stop capture and wait for the PipeWire worker to exit.
    pub fn stop(&mut self) {
        let _ = self.stop_tx.try_send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for MicrophoneCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_capture(
    source_name: Option<&str>,
    peak: Arc<AtomicU32>,
    stop_rx: Receiver<()>,
    startup_tx: SyncSender<Result<(), String>>,
) -> Result<(), String> {
    PIPEWIRE_INIT.call_once(pw::init);

    let mainloop = pw::main_loop::MainLoopRc::new(None)
        .map_err(|error| format!("PipeWire main loop: {error}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None)
        .map_err(|error| format!("PipeWire context: {error}"))?;
    let core = context
        .connect_rc(None)
        .map_err(|error| format!("PipeWire connection: {error}"))?;

    let mut props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Production",
    };

    if let Some(source) = source_name {
        props.insert(*pw::keys::TARGET_OBJECT, source);
    }

    let stream = pw::stream::StreamBox::new(&core, "vanta-microphone-meter", props)
        .map_err(|error| format!("Could not create microphone stream: {error}"))?;

    let listener = stream
        .add_local_listener_with_user_data(Arc::clone(&peak))
        .process(|stream, peak| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };

            let datas = buffer.datas_mut();
            if datas.is_empty() {
                return;
            }

            let data = &mut datas[0];
            let chunk_size = data.chunk().size() as usize;
            let Some(samples) = data.data() else {
                return;
            };

            let byte_len = chunk_size.min(samples.len());
            let mut maximum = 0.0_f32;

            for bytes in samples[..byte_len].chunks_exact(4) {
                let sample = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);

                if sample.is_finite() {
                    maximum = maximum.max(sample.abs());
                }
            }

            peak.store(maximum.min(1.0).to_bits(), Ordering::Relaxed);
        })
        .register()
        .map_err(|error| format!("Could not register microphone listener: {error}"))?;

    let mut audio_info = pw::spa::param::audio::AudioInfoRaw::new();
    audio_info.set_format(pw::spa::param::audio::AudioFormat::F32LE);

    let object = pw::spa::pod::Object {
        type_: pw::spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: pw::spa::param::ParamType::EnumFormat.as_raw(),
        properties: audio_info.into(),
    };

    let serialized = pw::spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &pw::spa::pod::Value::Object(object),
    )
    .map_err(|error| format!("Could not build audio format: {error}"))?
    .0
    .into_inner();

    let mut params = [pw::spa::pod::Pod::from_bytes(&serialized)
        .ok_or_else(|| "Could not construct PipeWire audio format".to_string())?];

    stream
        .connect(
            pw::spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|error| format!("Could not connect microphone stream: {error}"))?;

    let loop_for_timer = mainloop.clone();
    let timer = mainloop
        .loop_()
        .add_timer(move |_| match stop_rx.try_recv() {
            Ok(()) | Err(TryRecvError::Disconnected) => loop_for_timer.quit(),
            Err(TryRecvError::Empty) => {}
        });
    timer.update_timer(
        Some(Duration::from_millis(20)),
        Some(Duration::from_millis(20)),
    );

    let _ = startup_tx.send(Ok(()));
    mainloop.run();

    drop(timer);
    drop(listener);
    drop(stream);
    drop(core);
    drop(context);
    drop(mainloop);

    Ok(())
}
