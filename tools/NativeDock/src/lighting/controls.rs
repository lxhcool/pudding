use super::{Client, Device, Snapshot, directory, recipes, with_seat_sensing};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Power(bool),
    Brightness(u32),
    Temperature(u32),
    Color(u32),
    Mode(u32),
    Seat(bool),
}

impl Change {
    fn property(self) -> &'static str {
        match self {
            Self::Power(_) => "on",
            Self::Brightness(_) => "brightness",
            Self::Temperature(_) => "color-temperature",
            Self::Color(_) => "color",
            Self::Mode(_) => "mode",
            Self::Seat(_) => "sensor",
        }
    }

    fn value(self) -> Value {
        match self {
            Self::Power(v) | Self::Seat(v) => json!(v),
            Self::Brightness(v) | Self::Temperature(v) | Self::Color(v) | Self::Mode(v) => json!(v),
        }
    }

    fn matches(self, lamp: &Snapshot) -> bool {
        match self {
            Self::Seat(v) => lamp.seat_sensing() == Some(v),
            Self::Color(_) | Self::Temperature(_) => {
                let mode = if matches!(self, Self::Color(_)) { 1 } else { 2 };
                lamp.values.get(self.property()) == Some(&self.value())
                    && lamp.number("current-color-mode").is_none_or(|v| v == mode)
            }
            _ => lamp.values.get(self.property()) == Some(&self.value()),
        }
    }

    fn preview(self, lamp: &mut Snapshot) {
        let value = match self {
            Self::Seat(enabled) => {
                let Some(word) = lamp.number("sensor") else {
                    return;
                };
                json!(with_seat_sensing(word, enabled))
            }
            _ => self.value(),
        };
        lamp.values.insert(self.property().into(), value);
        if lamp.properties.contains_key("current-color-mode") {
            let mode = match self {
                Self::Color(_) => 1,
                Self::Temperature(_) => 2,
                _ => return,
            };
            lamp.values.insert("current-color-mode".into(), json!(mode));
        }
    }
}

#[derive(Default)]
struct Updates {
    queued: VecDeque<Change>,
    expected: Vec<Change>,
}

impl Updates {
    fn push(&mut self, change: Change) {
        let superseded = |old: &Change| {
            old.property() == change.property()
                || matches!(
                    (old, change),
                    (Change::Color(_), Change::Temperature(_))
                        | (Change::Temperature(_), Change::Color(_))
                )
        };
        self.queued.retain(|old| !superseded(old));
        self.queued.push_back(change);
        self.expected.retain(|old| !superseded(old));
        self.expected.push(change);
    }
}

struct State {
    snapshot: Option<Snapshot>,
    updates: Updates,
    running: bool,
    online: bool,
    read_at: Option<Instant>,
    error: Option<&'static str>,
    revision: u64,
}

pub struct Lamp {
    pub key: usize,
    pub device: Device,
    state: Mutex<State>,
    transport: Mutex<Option<Client>>,
}

pub struct View {
    pub snapshot: Option<Snapshot>,
    pub online: bool,
    pub pending: bool,
    pub error: Option<&'static str>,
}

impl Lamp {
    pub fn get(device: &Device, cached: Option<&Snapshot>) -> Arc<Self> {
        static LAMPS: OnceLock<Mutex<HashMap<String, Arc<Lamp>>>> = OnceLock::new();
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mut lamps = LAMPS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        lamps
            .entry(device.id.clone())
            .or_insert_with(|| {
                Arc::new(Self {
                    key: NEXT.fetch_add(1, Ordering::Relaxed),
                    device: device.clone(),
                    transport: Mutex::new(None),
                    state: Mutex::new(State {
                        snapshot: cached.filter(|s| s.device.id == device.id).cloned(),
                        updates: Updates::default(),
                        running: false,
                        online: false,
                        read_at: None,
                        error: None,
                        revision: 0,
                    }),
                })
            })
            .clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(&self) -> View {
        let state = self.state();
        let mut snapshot = state.snapshot.clone();
        if let Some(lamp) = &mut snapshot {
            for change in &state.updates.expected {
                change.preview(lamp);
            }
        }
        View {
            snapshot,
            online: state.online,
            pending: !state.updates.expected.is_empty(),
            error: state.error,
        }
    }

    pub fn refresh(self: &Arc<Self>, force: bool) -> u64 {
        let mut state = self.state();
        if force
            || state
                .read_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.start(&mut state);
        }
        state.revision
    }

    pub fn change(self: &Arc<Self>, change: Change) {
        let mut state = self.state();
        let Some(lamp) = &state.snapshot else { return };
        if !state.online || lamp.writable(change.property()).is_none() {
            return;
        }
        let previous = state
            .updates
            .expected
            .iter()
            .find(|old| old.property() == change.property());
        if previous == Some(&change) {
            return;
        }
        state.updates.push(change);
        state.error = None;
        state.revision += 1;
        self.start(&mut state);
    }

    fn start(self: &Arc<Self>, state: &mut State) {
        if state.running {
            return;
        }
        let Some(dir) = directory() else { return };
        state.running = true;
        let lamp = self.clone();
        thread::spawn(move || {
            let mut client = lamp.transport.lock().unwrap_or_else(|e| e.into_inner());
            lamp.run(client.get_or_insert_with(|| Client::new(dir)));
        });
    }

    // One worker per device. Keep accepting gestures while its transport is waiting,
    // including when the popup closes. Never hold the UI state lock during I/O.
    fn run(&self, client: &mut Client) {
        let mut read_after = Instant::now();
        let mut confirm_until = read_after;
        let mut write_failed = false;
        loop {
            let (change, snapshot) = {
                let mut state = self.state();
                (state.updates.queued.pop_front(), state.snapshot.clone())
            };
            if let (Some(change), Some(snapshot)) = (change, snapshot.as_ref()) {
                let result = match change {
                    Change::Seat(v) => client.write_seat_sensing(snapshot, v),
                    _ => {
                        recipes::stop(&self.device.id);
                        client.write_property(snapshot, change.property(), &change.value())
                    }
                };
                if let Err(error) = result {
                    write_failed = true;
                    let mut state = self.state();
                    if !state
                        .updates
                        .queued
                        .iter()
                        .any(|new| new.property() == change.property())
                    {
                        state
                            .updates
                            .expected
                            .retain(|old| old.property() != change.property());
                        state.error = Some(error);
                    }
                    state.revision += 1;
                }
                read_after = Instant::now() + Duration::from_millis(350);
                confirm_until = read_after + Duration::from_secs(4);
                thread::sleep(Duration::from_millis(if client.last_local {
                    65
                } else {
                    125
                }));
                continue;
            }
            if Instant::now() < read_after {
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            let read = client.open(self.device.clone(), snapshot);
            let mut state = self.state();
            let now = Instant::now();
            state.read_at = Some(now);
            state.revision += 1;
            match read {
                Ok(lamp) => {
                    if !write_failed {
                        state.error = None;
                    }
                    state.online = true;
                    if state.updates.queued.is_empty() {
                        state
                            .updates
                            .expected
                            .retain(|change| !change.matches(&lamp));
                        if !state.updates.expected.is_empty() && now >= confirm_until {
                            state.updates.expected.clear();
                            state.error = Some("灯具尚未确认调节");
                        }
                    }
                    state.snapshot = Some(lamp);
                }
                Err(error) => {
                    state.online = false;
                    state.error = Some(error);
                    if state.updates.queued.is_empty() {
                        state.updates.expected.clear();
                    }
                }
            }
            if state.updates.queued.is_empty() && state.updates.expected.is_empty() {
                state.running = false;
                return;
            }
            read_after = now + Duration::from_millis(400);
        }
    }
}

#[cfg(test)]
#[test]
fn coalesces_each_lamps_latest_input_without_losing_other_controls() {
    let mut desk = Updates::default();
    let mut bed = Updates::default();
    desk.push(Change::Brightness(20));
    bed.push(Change::Power(true));
    desk.push(Change::Seat(true));
    desk.push(Change::Brightness(58));
    assert_eq!(desk.queued, [Change::Seat(true), Change::Brightness(58)]);
    assert_eq!(bed.queued, [Change::Power(true)]);
}

#[cfg(test)]
#[test]
fn rapid_toggles_update_only_the_addressed_card_before_readback() {
    fn fixture(id: &str) -> Arc<Lamp> {
        let snapshot: Snapshot = serde_json::from_value(json!({
            "Device":{"Id":id,"Model":id,"Name":id,"SpecType":id,"Online":true},
            "Properties":{"on":{"Name":"on","Service":2,"Id":1,"Readable":true,"Writable":true,
                "Minimum":0,"Maximum":1,"Step":1,"Choices":[]}},
            "Values":{"on":false}
        }))
        .unwrap();
        let lamp = Lamp::get(&snapshot.device, Some(&snapshot));
        let mut state = lamp.state();
        state.online = true;
        // Hold transport replies until both gestures have been displayed.
        state.running = true;
        drop(state);
        lamp
    }
    let desk = fixture("controls-toggle-test-desk");
    let bed = fixture("controls-toggle-test-bed");
    assert_ne!(desk.key, bed.key);
    desk.change(Change::Power(true));
    assert_eq!(desk.view().snapshot.unwrap().power(), Some(true));
    assert_eq!(bed.view().snapshot.unwrap().power(), Some(false));
    desk.change(Change::Power(false));
    assert_eq!(desk.view().snapshot.unwrap().power(), Some(false));
    assert_eq!(desk.state().updates.queued, [Change::Power(false)]);
    assert!(bed.state().updates.queued.is_empty());
}
