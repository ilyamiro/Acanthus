use acanthus_core::Rect;
use acanthus_scene::{ImeEvent, Preedit};
use smithay_client_toolkit::dispatch2::Dispatch2;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{self, ZwpTextInputV3};

use crate::app::{State, SurfaceId};

/// Double-buffered `zwp_text_input_v3` state that accumulates preedit, commit and delete-surrounding events until `done`.
#[derive(Debug, Default)]
pub struct ImeState {
    pending_preedit: Option<Option<Preedit>>,
    pending_commit: Option<String>,
    pending_delete: Option<(usize, usize)>,
    enabled: bool,
    serial: u32,
}

impl ImeState {
    /// Creates an idle IME state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the text input is currently enabled for a focused editable field.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Marks the text input enabled or disabled and advances the commit serial.
    pub fn set_enabled(&mut self, enabled: bool) -> u32 {
        self.enabled = enabled;
        if !enabled {
            self.pending_preedit = None;
            self.pending_commit = None;
            self.pending_delete = None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// Records a pending `preedit_string` event, converting byte offsets to character offsets.
    pub fn preedit_string(&mut self, text: Option<String>, cursor_begin: i32, cursor_end: i32) {
        let preedit = text.filter(|t| !t.is_empty()).map(|text| {
            let begin = byte_to_char(&text, cursor_begin.max(0) as usize);
            let end = byte_to_char(&text, cursor_end.max(0) as usize);
            Preedit { text, cursor_begin: begin, cursor_end: end }
        });
        self.pending_preedit = Some(preedit);
    }

    /// Records a pending `commit_string` event.
    pub fn commit_string(&mut self, text: Option<String>) {
        self.pending_commit = text;
    }

    /// Records a pending `delete_surrounding_text` event.
    pub fn delete_surrounding_text(&mut self, before_length: u32, after_length: u32) {
        self.pending_delete = Some((before_length as usize, after_length as usize));
    }

    /// Flushes all pending events on `done` in `text-input-v3` order: delete surrounding, commit, then preedit.
    pub fn done(&mut self) -> Vec<ImeEvent> {
        let mut out = Vec::new();
        if let Some((before_bytes, after_bytes)) = self.pending_delete.take() {
            out.push(ImeEvent::DeleteSurrounding { before_bytes, after_bytes });
        }
        if let Some(commit) = self.pending_commit.take() {
            out.push(ImeEvent::Commit(commit));
        }
        if let Some(preedit) = self.pending_preedit.take() {
            out.push(ImeEvent::Preedit(preedit));
        }
        out
    }
}

fn byte_to_char(s: &str, byte_idx: usize) -> usize {
    let mut clamped = byte_idx.min(s.len());
    while clamped > 0 && !s.is_char_boundary(clamped) {
        clamped -= 1;
    }
    s[..clamped].chars().count()
}

pub(crate) struct ImeManagerData;
pub(crate) struct ImeInputData;

pub(crate) struct Ime {
    manager: Option<ZwpTextInputManagerV3>,
    input: Option<ZwpTextInputV3>,
    surface: Option<SurfaceId>,
    state: ImeState,
    last_rect: Option<[i32; 4]>,
}

impl Ime {
    pub(crate) fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> Self {
        let manager = globals.bind(qh, 1..=1, ImeManagerData).ok();
        Ime { manager, input: None, surface: None, state: ImeState::new(), last_rect: None }
    }

    pub(crate) fn ensure_device(&mut self, seat: &WlSeat, qh: &QueueHandle<State>) {
        if self.input.is_some() {
            return;
        }
        if let Some(manager) = &self.manager {
            self.input = Some(manager.get_text_input(seat, qh, ImeInputData));
        }
    }

    pub(crate) fn sync(&mut self, cursor_rect: Option<Rect>) {
        let Some(input) = &self.input else { return };
        if self.surface.is_none() {
            if self.state.is_enabled() {
                self.state.set_enabled(false);
                self.last_rect = None;
                input.disable();
                input.commit();
            }
            return;
        }
        match cursor_rect {
            Some(r) => {
                let rect =
                    [r.x.round() as i32, r.y.round() as i32, r.w.round().max(1.0) as i32, r.h.round().max(1.0) as i32];
                let need_enable = !self.state.is_enabled();
                let need_rect = self.last_rect != Some(rect);
                if need_enable || need_rect {
                    if need_enable {
                        self.state.set_enabled(true);
                        input.enable();
                    }
                    input.set_cursor_rectangle(rect[0], rect[1], rect[2], rect[3]);
                    input.commit();
                    self.last_rect = Some(rect);
                }
            }
            None => {
                if self.state.is_enabled() {
                    self.state.set_enabled(false);
                    self.last_rect = None;
                    input.disable();
                    input.commit();
                }
            }
        }
    }
}

impl Dispatch2<ZwpTextInputManagerV3, State> for ImeManagerData {
    fn event(
        &self,
        _: &mut State,
        _: &ZwpTextInputManagerV3,
        _: <ZwpTextInputManagerV3 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
    }
}

impl Dispatch2<ZwpTextInputV3, State> for ImeInputData {
    fn event(
        &self,
        state: &mut State,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                state.ime.surface = state.surface_by_wl(&surface);
            }
            zwp_text_input_v3::Event::Leave { .. } => {
                state.ime.surface = None;
                state.ime.last_rect = None;
                if let Some(id) = state.keyboard_focus
                    && let Some(surf) = state.surfaces.get_mut(id)
                {
                    surf.scene.ime_event(ImeEvent::Preedit(None));
                }
            }
            zwp_text_input_v3::Event::PreeditString { text, cursor_begin, cursor_end } => {
                state.ime.state.preedit_string(text, cursor_begin, cursor_end);
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                state.ime.state.commit_string(text);
            }
            zwp_text_input_v3::Event::DeleteSurroundingText { before_length, after_length } => {
                state.ime.state.delete_surrounding_text(before_length, after_length);
            }
            zwp_text_input_v3::Event::Done { .. } => {
                let events = state.ime.state.done();
                if let Some(id) = state.ime.surface.or(state.keyboard_focus)
                    && let Some(surf) = state.surfaces.get_mut(id)
                {
                    for ev in events {
                        surf.scene.ime_event(ev);
                    }
                    surf.dirty = true;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acanthus_scene::TextInput;

    #[test]
    fn text_input_v3_done_applies_in_spec_order() {
        let mut ime = ImeState::new();
        ime.set_enabled(true);
        ime.preedit_string(Some("日本".into()), 0, 6);
        ime.commit_string(Some("語".into()));
        ime.delete_surrounding_text(1, 0);

        let events = ime.done();
        assert_eq!(events.len(), 3);
        assert!(matches!(events[0], ImeEvent::DeleteSurrounding { before_bytes: 1, after_bytes: 0 }));
        assert!(matches!(events[1], ImeEvent::Commit(ref s) if s == "語"));
        assert!(matches!(
            events[2],
            ImeEvent::Preedit(Some(Preedit { ref text, cursor_begin: 0, cursor_end: 2 })) if text == "日本"
        ));

        let input = TextInput::new("a!");
        for ev in events {
            input.apply_ime(ev);
        }
        assert_eq!(input.text().get_untracked(), "a語");
        assert_eq!(input.preedit().get_untracked().unwrap().text, "日本");
    }
}
