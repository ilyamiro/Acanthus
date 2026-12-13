use std::cell::RefCell;
use std::rc::Rc;

use acanthus_markup::{Scope, Value};
use acanthus_runtime::{Clock, DEFAULT_TIME_FORMAT, Theme};
use acanthus_wayland::State;
use calloop::LoopHandle;

#[cfg(feature = "bluetooth")]
use acanthus_services::platform::bluetooth::{Bluetooth, BluetoothState};
#[cfg(any(
    feature = "upower",
    feature = "mpris",
    feature = "network",
    feature = "bluetooth",
    feature = "power-profiles"
))]
use acanthus_services::platform::dbus::BusKind;
#[cfg(feature = "mpris")]
use acanthus_services::platform::mpris::{Mpris, Player};
#[cfg(feature = "network")]
use acanthus_services::platform::network::{Network, NetworkState};
#[cfg(feature = "pipewire")]
use acanthus_services::platform::pipewire::{Pipewire, PipewireState};
#[cfg(feature = "power-profiles")]
use acanthus_services::platform::power_profiles::{PowerProfiles, PowerProfilesState};
#[cfg(feature = "upower")]
use acanthus_services::platform::upower::{DisplayDevice, UPower};

pub(crate) fn builtin_global_names() -> Vec<String> {
    #[allow(unused_mut)]
    let mut names = vec!["clock".to_owned(), "theme".to_owned()];
    #[cfg(feature = "upower")]
    names.push("battery".to_owned());
    #[cfg(feature = "mpris")]
    names.push("media".to_owned());
    #[cfg(feature = "network")]
    names.push("network".to_owned());
    #[cfg(feature = "bluetooth")]
    names.push("bluetooth".to_owned());
    #[cfg(feature = "pipewire")]
    names.push("audio".to_owned());
    #[cfg(feature = "power-profiles")]
    names.push("power".to_owned());
    names
}

#[cfg(any(
    feature = "upower",
    feature = "mpris",
    feature = "network",
    feature = "bluetooth",
    feature = "pipewire",
    feature = "power-profiles"
))]
enum LazySlot<T, S> {
    Unstarted,
    Running(T),
    Offline(S),
}

#[cfg(any(
    feature = "upower",
    feature = "mpris",
    feature = "network",
    feature = "bluetooth",
    feature = "pipewire",
    feature = "power-profiles"
))]
impl<T, S> LazySlot<T, S> {
    fn is_unstarted(&self) -> bool {
        matches!(self, LazySlot::Unstarted)
    }
}

pub(crate) struct HostGlobals {
    loop_handle: Option<LoopHandle<'static, State>>,
    theme: Rc<Theme>,
    extra: Vec<String>,
    clock: RefCell<Option<Clock>>,
    #[cfg(feature = "upower")]
    upower: RefCell<LazySlot<UPower, DisplayDevice>>,
    #[cfg(feature = "mpris")]
    mpris: RefCell<LazySlot<Mpris, acanthus_core::Signal<Option<Player>>>>,
    #[cfg(feature = "network")]
    network: RefCell<LazySlot<Network, NetworkState>>,
    #[cfg(feature = "bluetooth")]
    bluetooth: RefCell<LazySlot<Bluetooth, BluetoothState>>,
    #[cfg(feature = "pipewire")]
    pipewire: RefCell<LazySlot<Pipewire, PipewireState>>,
    #[cfg(feature = "power-profiles")]
    power: RefCell<LazySlot<PowerProfiles, PowerProfilesState>>,
}

impl HostGlobals {
    pub(crate) fn new(loop_handle: LoopHandle<'static, State>, theme: Rc<Theme>, extra: Vec<String>) -> Self {
        HostGlobals {
            loop_handle: Some(loop_handle),
            theme,
            extra,
            clock: RefCell::new(None),
            #[cfg(feature = "upower")]
            upower: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "mpris")]
            mpris: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "network")]
            network: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "bluetooth")]
            bluetooth: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "pipewire")]
            pipewire: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "power-profiles")]
            power: RefCell::new(LazySlot::Unstarted),
        }
    }

    #[cfg(test)]
    fn offline(theme: Rc<Theme>, extra: Vec<String>) -> Self {
        HostGlobals {
            loop_handle: None,
            theme,
            extra,
            clock: RefCell::new(None),
            #[cfg(feature = "upower")]
            upower: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "mpris")]
            mpris: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "network")]
            network: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "bluetooth")]
            bluetooth: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "pipewire")]
            pipewire: RefCell::new(LazySlot::Unstarted),
            #[cfg(feature = "power-profiles")]
            power: RefCell::new(LazySlot::Unstarted),
        }
    }

    fn read_clock(&self, field: &str) -> Option<Value> {
        let mut slot = self.clock.borrow_mut();
        let clock = slot.get_or_insert_with(|| {
            let clock = Clock::simple(DEFAULT_TIME_FORMAT);
            if let Some(handle) = &self.loop_handle {
                let _ = clock.attach(handle);
            }
            clock
        });
        Some(match field {
            "time" => Value::Text(clock.time().get()),
            "time_short" => Value::Text(clock.time_short().get()),
            "time_long" => Value::Text(clock.time_long().get()),
            "hour" => Value::Text(clock.hour().get()),
            "minute" => Value::Text(clock.minute().get()),
            "second" => Value::Text(clock.second().get()),
            "am_pm" => Value::Text(clock.am_pm().get()),
            "full_date" => Value::Text(clock.full_date().get()),
            "short_date" => Value::Text(clock.short_date().get()),
            "date_badge" => Value::Text(clock.date_badge().get()),
            "day" => Value::Text(clock.day().get()),
            "day_name" => Value::Text(clock.day_name().get()),
            "month" => Value::Text(clock.month().get()),
            "year" => Value::Text(clock.year().get()),
            "has_seconds" => Value::Bool(clock.has_seconds().get()),
            "is_12_hour" => Value::Bool(clock.is_12_hour().get()),
            _ => return None,
        })
    }

    fn read_theme(&self, field: &str) -> Option<Value> {
        self.theme.role(field).map(|sig| Value::Color(sig.get()))
    }

    #[cfg(feature = "upower")]
    fn read_battery(&self, field: &str) -> Option<Value> {
        let mut slot = self.upower.borrow_mut();
        if slot.is_unstarted() {
            *slot = match self.loop_handle.as_ref().and_then(|h| UPower::start(h, BusKind::System).ok()) {
                Some(svc) => LazySlot::Running(svc),
                None => LazySlot::Offline(DisplayDevice::new()),
            };
        }
        let dev = match &*slot {
            LazySlot::Running(svc) => &svc.display_device,
            LazySlot::Offline(dev) => dev,
            LazySlot::Unstarted => unreachable!(),
        };
        Some(match field {
            "ready" => Value::Bool(dev.ready.get()),
            "percentage" => Value::Number(dev.percentage.get()),
            "charging" => Value::Bool(dev.is_charging()),
            "present" => Value::Bool(dev.is_present.get()),
            "laptop" => Value::Bool(dev.is_laptop_battery.get()),
            "time_to_empty" => Value::Number(dev.time_to_empty.get() as f64),
            "time_to_full" => Value::Number(dev.time_to_full.get() as f64),
            "change_rate" => Value::Number(dev.change_rate.get()),
            _ => return None,
        })
    }

    #[cfg(feature = "mpris")]
    fn read_media(&self, field: &str) -> Option<Value> {
        let mut slot = self.mpris.borrow_mut();
        if slot.is_unstarted() {
            *slot = match self.loop_handle.as_ref().and_then(|h| Mpris::start(h, BusKind::Session).ok()) {
                Some(svc) => LazySlot::Running(svc),
                None => LazySlot::Offline(acanthus_core::Signal::new(None)),
            };
        }
        let active = match &*slot {
            LazySlot::Running(svc) => svc.active.get(),
            LazySlot::Offline(sig) => sig.get(),
            LazySlot::Unstarted => unreachable!(),
        };
        Some(match field {
            "active" => Value::Bool(active.is_some()),
            "playing" => Value::Bool(active.as_ref().is_some_and(Player::is_playing)),
            "title" => Value::Text(active.as_ref().map_or_else(String::new, |p| p.title.clone())),
            "artist" => Value::Text(active.as_ref().map_or_else(String::new, |p| p.artist.clone())),
            "album" => Value::Text(active.as_ref().map_or_else(String::new, |p| p.album.clone())),
            "art_url" => Value::Text(active.as_ref().map_or_else(String::new, Player::cover_url)),
            "volume" => Value::Number(active.as_ref().map_or(0.0, |p| p.volume)),
            "length_s" => Value::Number(active.as_ref().map_or(0.0, |p| p.length_us as f64 / 1_000_000.0)),
            "position_s" => Value::Number(active.as_ref().map_or(0.0, |p| p.position_us as f64 / 1_000_000.0)),
            _ => return None,
        })
    }

    #[cfg(feature = "network")]
    fn read_network(&self, field: &str) -> Option<Value> {
        let mut slot = self.network.borrow_mut();
        if slot.is_unstarted() {
            *slot = match self.loop_handle.as_ref().and_then(|h| Network::start(h, BusKind::System, "acanthus").ok()) {
                Some(svc) => LazySlot::Running(svc),
                None => LazySlot::Offline(NetworkState::new()),
            };
        }
        let st = match &*slot {
            LazySlot::Running(svc) => &svc.state,
            LazySlot::Offline(st) => st,
            LazySlot::Unstarted => unreachable!(),
        };
        Some(match field {
            "ready" => Value::Bool(st.ready.get()),
            "available" => Value::Bool(st.available.get()),
            "wifi_enabled" => Value::Bool(st.wifi_enabled.get()),
            "scanning" => Value::Bool(st.scanning.get()),
            "connected" => Value::Bool(st.connected_network().is_some()),
            "ssid" => Value::Text(st.connected_network().map_or_else(String::new, |n| n.name)),
            "strength" => Value::Number(st.connected_network().map_or(0.0, |n| n.signal_strength)),
            _ => return None,
        })
    }

    #[cfg(feature = "bluetooth")]
    fn read_bluetooth(&self, field: &str) -> Option<Value> {
        let mut slot = self.bluetooth.borrow_mut();
        if slot.is_unstarted() {
            *slot = match self.loop_handle.as_ref().and_then(|h| Bluetooth::start(h, BusKind::System, "acanthus").ok())
            {
                Some(svc) => LazySlot::Running(svc),
                None => LazySlot::Offline(BluetoothState::new()),
            };
        }
        let st = match &*slot {
            LazySlot::Running(svc) => &svc.state,
            LazySlot::Offline(st) => st,
            LazySlot::Unstarted => unreachable!(),
        };
        Some(match field {
            "ready" => Value::Bool(st.ready.get()),
            "available" => Value::Bool(st.available.get()),
            "enabled" => Value::Bool(st.enabled.get()),
            "discovering" => Value::Bool(st.discovering.get()),
            "adapter_name" => Value::Text(st.adapter_name.get()),
            "connected_count" => Value::Number(st.connected_devices().len() as f64),
            _ => return None,
        })
    }

    #[cfg(feature = "pipewire")]
    fn read_audio(&self, field: &str) -> Option<Value> {
        let mut slot = self.pipewire.borrow_mut();
        if slot.is_unstarted() {
            *slot = match self.loop_handle.as_ref().and_then(|h| Pipewire::start(h, "").ok()) {
                Some(svc) => LazySlot::Running(svc),
                None => LazySlot::Offline(PipewireState {
                    ready: acanthus_core::Signal::new(false),
                    available: acanthus_core::Signal::new(false),
                    nodes: acanthus_core::Signal::new(Vec::new()),
                    default_sink: acanthus_core::Signal::new(None),
                    default_source: acanthus_core::Signal::new(None),
                    route: acanthus_core::Signal::new(String::new()),
                    virtual_sink: String::new(),
                }),
            };
        }
        let st = match &*slot {
            LazySlot::Running(svc) => &svc.state,
            LazySlot::Offline(st) => st,
            LazySlot::Unstarted => unreachable!(),
        };
        let sink_name = st.effective_default_sink();
        let sink = sink_name.as_deref().and_then(|name| st.nodes.get().into_iter().find(|n| n.name == name));
        Some(match field {
            "ready" => Value::Bool(st.ready.get()),
            "available" => Value::Bool(st.available.get()),
            "volume" => Value::Number(sink.as_ref().map_or(0.0, |n| f64::from(n.volume()))),
            "muted" => Value::Bool(sink.as_ref().is_some_and(|n| n.muted)),
            "sink_name" => Value::Text(sink.as_ref().map_or_else(String::new, |n| n.display_name().to_owned())),
            _ => return None,
        })
    }

    #[cfg(feature = "power-profiles")]
    fn read_power(&self, field: &str) -> Option<Value> {
        let mut slot = self.power.borrow_mut();
        if slot.is_unstarted() {
            *slot = match self.loop_handle.as_ref().and_then(|h| PowerProfiles::start(h, BusKind::System).ok()) {
                Some(svc) => LazySlot::Running(svc),
                None => LazySlot::Offline(PowerProfilesState {
                    ready: acanthus_core::Signal::new(false),
                    profile: acanthus_core::Signal::new(acanthus_services::platform::power_profiles::Profile::Balanced),
                    has_performance: acanthus_core::Signal::new(false),
                }),
            };
        }
        let st = match &*slot {
            LazySlot::Running(svc) => &svc.state,
            LazySlot::Offline(st) => st,
            LazySlot::Unstarted => unreachable!(),
        };
        Some(match field {
            "ready" => Value::Bool(st.ready.get()),
            "profile" => Value::Text(st.profile.get().name().to_owned()),
            "has_performance" => Value::Bool(st.has_performance.get()),
            _ => return None,
        })
    }
}

impl Scope for HostGlobals {
    fn roots(&self) -> Vec<String> {
        let mut out = builtin_global_names();
        for name in &self.extra {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        let [root, field] = path else { return None };
        match root.as_str() {
            "clock" => self.read_clock(field),
            "theme" => self.read_theme(field),
            #[cfg(feature = "upower")]
            "battery" => self.read_battery(field),
            #[cfg(feature = "mpris")]
            "media" => self.read_media(field),
            #[cfg(feature = "network")]
            "network" => self.read_network(field),
            #[cfg(feature = "bluetooth")]
            "bluetooth" => self.read_bluetooth(field),
            #[cfg(feature = "pipewire")]
            "audio" => self.read_audio(field),
            #[cfg(feature = "power-profiles")]
            "power" => self.read_power(field),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use acanthus_markup::{Functions, build, parse};
    use acanthus_scene::{Fonts, Scene};
    use acanthus_widgets::standard_registry;

    use super::*;

    #[test]
    fn builtin_service_globals_compile_and_update_reactively() {
        let theme = Theme::new();
        let globals = Rc::new(HostGlobals::offline(theme.clone(), Vec::new()));
        let roots = globals.roots();
        assert!(roots.contains(&"clock".to_owned()));
        assert!(roots.contains(&"theme".to_owned()));

        let src = if cfg!(feature = "upower") {
            "Column {\n  Text { id: clk; text: clock.time }\n  Rect { id: bar; width: battery.percentage; color: theme.primary }\n}"
        } else {
            "Column {\n  Text { id: clk; text: clock.time }\n  Rect { id: bar; width: 42; color: theme.primary }\n}"
        };
        let doc = parse(src).unwrap();
        let tokens = theme.tokens;
        let registry = standard_registry().with_colors(move |r| theme.role(r)).with_scales(move |s| tokens.scale(s));
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        let built = build(&doc, &registry, Rc::new(Functions::standard()), globals.clone(), &mut scene, root).unwrap();
        match built.prop("clk", "text") {
            Some(Value::Text(t)) => assert!(!t.is_empty()),
            other => panic!("expected clock text, got {other:?}"),
        }
        #[cfg(feature = "upower")]
        {
            assert_eq!(built.prop("bar", "width"), Some(Value::Number(0.0)));
            let pct = match &*globals.upower.borrow() {
                LazySlot::Offline(dev) => dev.percentage.clone(),
                _ => panic!("expected offline upower slot"),
            };
            pct.set(84.0);
            assert_eq!(built.prop("bar", "width"), Some(Value::Number(84.0)));
        }
    }

    #[test]
    fn unaccessed_services_remain_lazy() {
        let globals = HostGlobals::offline(Theme::new(), Vec::new());
        assert!(globals.clock.borrow().is_none());
        let _ = globals.get(&["clock".into(), "time".into()]);
        assert!(globals.clock.borrow().is_some());
        #[cfg(feature = "upower")]
        assert!(globals.upower.borrow().is_unstarted());
        #[cfg(feature = "mpris")]
        assert!(globals.mpris.borrow().is_unstarted());
    }
}
