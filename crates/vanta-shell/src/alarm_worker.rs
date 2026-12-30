use std::{sync::mpsc, thread, time::Duration};

use smithay_client_toolkit::reexports::calloop::channel;

use crate::{alarm_preferences::Alarm, render::calendar};

#[derive(Debug, Clone)]
pub enum AlarmWorkerEvent {
    Fired(Alarm),
    Updated(Vec<Alarm>),
}

pub struct AlarmWorker {
    _thread: thread::JoinHandle<()>,
}

impl AlarmWorker {
    pub fn new(
        sender: channel::Sender<AlarmWorkerEvent>,
        alarms: Vec<Alarm>,
        updates: mpsc::Receiver<Vec<Alarm>>,
    ) -> std::io::Result<Self> {
        let worker = thread::Builder::new()
            .name("vanta-alarm-scheduler".into())
            .spawn(move || {
                let mut alarms = alarms;

                loop {
                    match updates.recv_timeout(Duration::from_secs(1)) {
                        Ok(updated) => alarms = updated,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }

                    let Some(now) = calendar::now() else {
                        continue;
                    };

                    let today = format!("{:04}-{:02}-{:02}", now.year, now.month, now.day);
                    let mut changed = false;
                    let mut fired = Vec::new();

                    for alarm in &mut alarms {
                        let weekday_bit = 1u8 << ((now.weekday + 6) % 7);
                        if alarm.enabled
                            && alarm.days & weekday_bit != 0
                            && u32::from(alarm.hour) == now.hour
                            && u32::from(alarm.minute) == now.minute
                            && alarm.last_fired_date.as_deref() != Some(today.as_str())
                        {
                            alarm.last_fired_date = Some(today.clone());
                            fired.push(alarm.clone());
                            changed = true;
                        }
                    }

                    if changed {
                        let _ = sender.send(AlarmWorkerEvent::Updated(alarms.clone()));
                        for alarm in fired {
                            let _ = sender.send(AlarmWorkerEvent::Fired(alarm));
                        }
                    }
                }
            })?;

        Ok(Self { _thread: worker })
    }
}
