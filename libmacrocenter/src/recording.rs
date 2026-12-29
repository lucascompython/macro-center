use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use rdev::{Button, Event, EventType, Key, listen};
use serde::{Deserialize, Serialize};

use crate::error::{MacroCenterError, Result};
use crate::input::EmitterBackend;
use crate::types::{ActionMode, CoordinateMode, MouseButton, ScrollAxis};

const ALL_MOVES_MIN_INTERVAL: Duration = Duration::from_millis(50);
const ALL_MOVES_MIN_DISTANCE_PX: i32 = 8;
const MOUSE_LISTENER_MIN_INTERVAL: Duration = Duration::from_millis(16);

type MousePositionCallback = Arc<dyn Fn(MousePositionEvent) + Send + Sync + 'static>;

/// Mouse movement policy used while recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecordingMouseMode {
    /// Keep drag paths and the last position before button or wheel events.
    MovesBeforeClicks,
    /// Sample movement and keep the final position.
    AllMoves,
}

impl FromStr for RecordingMouseMode {
    type Err = MacroCenterError;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "movesbeforeclicks" | "clicks" | "clicksonly" | "beforeclicks" => {
                Ok(Self::MovesBeforeClicks)
            }
            "allmoves" | "all" | "mousemove" | "mousemoves" => Ok(Self::AllMoves),
            _ => Err(MacroCenterError::ParseError(format!(
                "Unknown recording mouse mode: '{s}'. Expected 'movesBeforeClicks' or 'allMoves'"
            ))),
        }
    }
}

/// A serializable macro captured from global input events.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedMacro {
    pub actions: Vec<RecordedAction>,
}

impl RecordedMacro {
    pub fn new(actions: Vec<RecordedAction>) -> Self {
        Self { actions }
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|e| MacroCenterError::SerializationError(e.to_string()))
    }

    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| MacroCenterError::SerializationError(e.to_string()))
    }

    pub fn from_json(json: &str) -> Result<Self> {
        serde_json::from_str(json).map_err(|e| MacroCenterError::SerializationError(e.to_string()))
    }

    /// Playback the recorded macro at normal speed.
    pub fn playback<B: EmitterBackend>(&self, emitter: &mut B) -> Result<()> {
        self.playback_at_speed(emitter, 1.0)
    }

    /// Playback the recorded macro with a speed multiplier.
    ///
    /// `2.0` plays twice as fast, `0.5` plays at half speed. Invalid speed
    /// values fall back to normal speed.
    pub fn playback_at_speed<B: EmitterBackend>(&self, emitter: &mut B, speed: f64) -> Result<()> {
        for action in &self.actions {
            if let RecordedActionKind::Key { key, .. } = &action.kind {
                emitter.validate_key(key)?;
            }
        }
        let start = Instant::now();
        self.play_scheduled(emitter, speed, |deadline| {
            if let Some(wait) = deadline.checked_sub(start.elapsed()) {
                thread::sleep(wait);
            }
        })
    }

    fn play_scheduled<B: EmitterBackend>(
        &self,
        emitter: &mut B,
        speed: f64,
        mut wait_until: impl FnMut(Duration),
    ) -> Result<()> {
        let speed = if speed.is_finite() && speed > 0.0 {
            speed
        } else {
            1.0
        };
        let mut elapsed_ms = 0u64;
        for action in &self.actions {
            elapsed_ms = elapsed_ms.saturating_add(action.delay_ms);
            let deadline = Duration::try_from_secs_f64(elapsed_ms as f64 / 1000.0 / speed)
                .map_err(|_| {
                    MacroCenterError::RecorderError("Playback duration out of range".into())
                })?;
            wait_until(deadline);
            action.kind.emit(emitter)?;
        }
        Ok(())
    }

    /// Remove the trailing click used to press an in-app Stop button.
    ///
    /// This is intentionally separate from `stop_recording` because library
    /// consumers may stop recording via another channel and want the raw event
    /// stream.
    pub fn trim_trailing_mouse_click(&mut self) {
        let mut remove_end = self.actions.len();
        while remove_end > 0 && self.actions[remove_end - 1].kind.is_mouse_move() {
            remove_end -= 1;
        }

        let Some((stop_button, stop_mode)) = self
            .actions
            .get(remove_end.saturating_sub(1))
            .and_then(|action| action.kind.mouse_button())
        else {
            return;
        };

        let mut remove_start = remove_end - 1;

        if stop_mode == ActionMode::Release {
            let mut candidate = remove_start;
            while candidate > 0 && self.actions[candidate - 1].kind.is_mouse_move() {
                candidate -= 1;
            }

            if candidate > 0
                && self.actions[candidate - 1].kind.mouse_button()
                    == Some((stop_button, ActionMode::Press))
            {
                remove_start = candidate - 1;
            }
        }

        let stop_move_start = preceding_mouse_move_start(&self.actions, remove_start);
        for action in &self.actions[..stop_move_start] {
            if !action.kind.is_mouse_move() {
                remove_start = stop_move_start;
                break;
            }
        }

        self.actions.drain(remove_start..self.actions.len());
    }

    pub fn trim_trailing_recording_shortcut(&mut self) {
        let mut remove_start = self.actions.len();
        let mut saw_toggle_key = false;
        let mut saw_modifier = false;

        while remove_start > 0 {
            let action = &self.actions[remove_start - 1];
            match action.kind.recording_shortcut_key() {
                Some("F1" | "F2") => {
                    saw_toggle_key = true;
                    remove_start -= 1;
                }
                Some("Control" | "Shift") => {
                    saw_modifier = true;
                    remove_start -= 1;
                }
                _ => break,
            }
        }

        if saw_toggle_key && saw_modifier {
            self.actions.drain(remove_start..self.actions.len());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedAction {
    pub delay_ms: u64,
    pub kind: RecordedActionKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MousePositionEvent {
    pub x: i32,
    pub y: i32,
    pub clicked: bool,
    pub button: Option<MouseButton>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RecordedActionKind {
    Key {
        key: String,
        mode: ActionMode,
    },
    MouseButton {
        button: MouseButton,
        mode: ActionMode,
    },
    MouseMove {
        x: i32,
        y: i32,
        coordinate_mode: CoordinateMode,
    },
    Scroll {
        axis: ScrollAxis,
        amount: i32,
    },
}

impl RecordedActionKind {
    fn is_mouse_move(&self) -> bool {
        matches!(self, Self::MouseMove { .. })
    }

    fn mouse_button(&self) -> Option<(MouseButton, ActionMode)> {
        match self {
            Self::MouseButton { button, mode } => Some((*button, *mode)),
            _ => None,
        }
    }

    fn recording_shortcut_key(&self) -> Option<&str> {
        match self {
            Self::Key { key, .. } if matches!(key.as_str(), "Control" | "Shift" | "F1" | "F2") => {
                Some(key.as_str())
            }
            _ => None,
        }
    }

    fn emit<B: EmitterBackend>(&self, emitter: &mut B) -> Result<()> {
        match self {
            Self::Key { key, mode } => emitter.key_action(key, *mode),
            Self::MouseButton { button, mode } => emitter.mouse_click(*button, *mode),
            Self::MouseMove {
                x,
                y,
                coordinate_mode,
            } => emitter.mouse_move(*x, *y, *coordinate_mode),
            Self::Scroll { axis, amount } => emitter.scroll(*axis, *amount),
        }
    }
}

/// Backend abstraction for recording global keyboard and mouse actions.
pub trait RecorderBackend {
    fn start_recording(&self, mode: RecordingMouseMode) -> Result<()>;
    fn stop_recording(&self) -> Result<RecordedMacro>;
    fn is_recording(&self) -> bool;
    fn start_mouse_listening<F>(&self, callback: F) -> Result<()>
    where
        F: Fn(MousePositionEvent) + Send + Sync + 'static;
    fn stop_mouse_listening(&self);
    fn is_mouse_listening(&self) -> bool;
}

#[derive(Clone)]
pub struct RdevRecorder {
    state: Arc<Mutex<RecorderState>>,
    listener_started: Arc<AtomicBool>,
    event_interest: Arc<AtomicBool>,
}

impl RdevRecorder {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(RecorderState::default())),
            listener_started: Arc::new(AtomicBool::new(false)),
            event_interest: Arc::new(AtomicBool::new(false)),
        }
    }

    fn ensure_listener_started(&self) -> Result<()> {
        if self
            .listener_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(());
        }

        let state = Arc::clone(&self.state);
        let listener_started = Arc::clone(&self.listener_started);
        let event_interest = Arc::clone(&self.event_interest);
        thread::Builder::new()
            .name("macro-center-rdev-listener".to_string())
            .spawn(move || {
                let callback_state = Arc::clone(&state);
                let callback_interest = Arc::clone(&event_interest);
                if let Err(error) =
                    listen(move |event| record_event(&callback_state, &callback_interest, event))
                {
                    if let Ok(mut state) = state.lock() {
                        state.active = false;
                        state.listener_error = Some(format!("{error:?}"));
                    }
                    event_interest.store(false, Ordering::Release);
                    listener_started.store(false, Ordering::Release);
                }
            })
            .map_err(|e| {
                self.listener_started.store(false, Ordering::Release);
                MacroCenterError::RecorderError(e.to_string())
            })?;

        Ok(())
    }
}

impl Default for RdevRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl RecorderBackend for RdevRecorder {
    fn start_recording(&self, mode: RecordingMouseMode) -> Result<()> {
        {
            let mut state = self
                .state
                .lock()
                .map_err(|e| MacroCenterError::RecorderError(e.to_string()))?;
            if state.active {
                return Err(MacroCenterError::RecorderError(
                    "A recording is already active".to_string(),
                ));
            }
            state.listener_error = None;
        }

        self.ensure_listener_started()?;

        let mut state = self
            .state
            .lock()
            .map_err(|e| MacroCenterError::RecorderError(e.to_string()))?;
        state.active = true;
        state.mode = mode;
        state.started_at = Some(SystemTime::now());
        state.last_action_time = None;
        state.pending_mouse_move = None;
        state.last_mouse_position = None;
        state.last_mouse_move_time = None;
        state.buttons_down = [false; 5];
        state.actions.clear();
        self.event_interest.store(true, Ordering::Release);
        Ok(())
    }

    fn stop_recording(&self) -> Result<RecordedMacro> {
        let mut state = self
            .state
            .lock()
            .map_err(|e| MacroCenterError::RecorderError(e.to_string()))?;

        if let Some(error) = state.listener_error.take() {
            state.active = false;
            state.pending_mouse_move = None;
            let mouse_listener_active = state.mouse_listener_active;
            self.event_interest
                .store(mouse_listener_active, Ordering::Release);
            return Err(MacroCenterError::RecorderError(error));
        }

        if state.mode == RecordingMouseMode::AllMoves || state.buttons_down.contains(&true) {
            commit_pending_mouse_move(&mut state);
        }
        state.active = false;
        state.pending_mouse_move = None;
        self.event_interest
            .store(state.mouse_listener_active, Ordering::Release);
        Ok(RecordedMacro::new(std::mem::take(&mut state.actions)))
    }

    fn is_recording(&self) -> bool {
        self.state.lock().map(|state| state.active).unwrap_or(false)
    }

    fn start_mouse_listening<F>(&self, callback: F) -> Result<()>
    where
        F: Fn(MousePositionEvent) + Send + Sync + 'static,
    {
        self.ensure_listener_started()?;

        let mut state = self
            .state
            .lock()
            .map_err(|e| MacroCenterError::RecorderError(e.to_string()))?;
        state.mouse_listener_active = true;
        state.mouse_listener_callback = Some(Arc::new(callback));
        state.mouse_listener_last_position = None;
        state.mouse_listener_last_emit_time = None;
        self.event_interest.store(true, Ordering::Release);
        Ok(())
    }

    fn stop_mouse_listening(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.mouse_listener_active = false;
            state.mouse_listener_callback = None;
            state.mouse_listener_last_position = None;
            state.mouse_listener_last_emit_time = None;
            self.event_interest.store(state.active, Ordering::Release);
        }
    }

    fn is_mouse_listening(&self) -> bool {
        self.state
            .lock()
            .map(|state| state.mouse_listener_active)
            .unwrap_or(false)
    }
}

struct RecorderState {
    active: bool,
    mode: RecordingMouseMode,
    started_at: Option<SystemTime>,
    last_action_time: Option<SystemTime>,
    actions: Vec<RecordedAction>,
    pending_mouse_move: Option<PendingMouseMove>,
    buttons_down: [bool; 5],
    last_mouse_position: Option<(i32, i32)>,
    last_mouse_move_time: Option<SystemTime>,
    listener_error: Option<String>,
    mouse_listener_active: bool,
    mouse_listener_callback: Option<MousePositionCallback>,
    mouse_listener_last_position: Option<(i32, i32)>,
    mouse_listener_last_emit_time: Option<SystemTime>,
}

impl Default for RecorderState {
    fn default() -> Self {
        Self {
            active: false,
            mode: RecordingMouseMode::MovesBeforeClicks,
            started_at: None,
            last_action_time: None,
            actions: Vec::new(),
            pending_mouse_move: None,
            buttons_down: [false; 5],
            last_mouse_position: None,
            last_mouse_move_time: None,
            listener_error: None,
            mouse_listener_active: false,
            mouse_listener_callback: None,
            mouse_listener_last_position: None,
            mouse_listener_last_emit_time: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PendingMouseMove {
    time: SystemTime,
    x: i32,
    y: i32,
}

fn record_event(state: &Arc<Mutex<RecorderState>>, event_interest: &AtomicBool, event: Event) {
    if !event_interest.load(Ordering::Acquire) {
        return;
    }

    let mouse_listener_event = {
        let Ok(mut state) = state.lock() else {
            return;
        };

        // Preserve order when a sampled move is followed by a key, including
        // the shortcut that stops recording.
        if state.active
            && state.mode == RecordingMouseMode::AllMoves
            && matches!(
                event.event_type,
                EventType::KeyPress(_) | EventType::KeyRelease(_)
            )
        {
            commit_pending_mouse_move(&mut state);
        }
        match event.event_type {
            EventType::KeyPress(key) => {
                if state.active
                    && let Some(key) = rdev_key_to_macro_key(key)
                {
                    commit_action(
                        &mut state,
                        event.time,
                        RecordedActionKind::Key {
                            key: key.to_owned(),
                            mode: ActionMode::Press,
                        },
                    );
                }
                None
            }
            EventType::KeyRelease(key) => {
                if state.active
                    && let Some(key) = rdev_key_to_macro_key(key)
                {
                    commit_action(
                        &mut state,
                        event.time,
                        RecordedActionKind::Key {
                            key: key.to_owned(),
                            mode: ActionMode::Release,
                        },
                    );
                }
                None
            }
            EventType::ButtonPress(button) => {
                let button = rdev_button_to_macro_button(button);
                let mouse_event = if state.mouse_listener_active {
                    state
                        .mouse_listener_last_position
                        .zip(state.mouse_listener_callback.as_ref())
                        .map(|((x, y), callback)| {
                            (
                                callback.clone(),
                                MousePositionEvent {
                                    x,
                                    y,
                                    clicked: true,
                                    button,
                                },
                            )
                        })
                } else {
                    None
                };

                if state.active
                    && let Some(button) = button
                {
                    commit_pending_mouse_move(&mut state);
                    state.buttons_down[button as usize] = true;
                    commit_action(
                        &mut state,
                        event.time,
                        RecordedActionKind::MouseButton {
                            button,
                            mode: ActionMode::Press,
                        },
                    );
                }

                mouse_event
            }
            EventType::ButtonRelease(button) => {
                if state.active
                    && let Some(button) = rdev_button_to_macro_button(button)
                {
                    commit_pending_mouse_move(&mut state);
                    state.buttons_down[button as usize] = false;
                    commit_action(
                        &mut state,
                        event.time,
                        RecordedActionKind::MouseButton {
                            button,
                            mode: ActionMode::Release,
                        },
                    );
                }
                None
            }
            EventType::MouseMove { x, y } => {
                let x = saturating_f64_to_i32(x);
                let y = saturating_f64_to_i32(y);
                let mouse_event = if state.mouse_listener_active {
                    let previous_position = state.mouse_listener_last_position;
                    state.mouse_listener_last_position = Some((x, y));
                    if should_emit_mouse_listener_move(&state, previous_position, event.time, x, y)
                    {
                        state.mouse_listener_last_emit_time = Some(event.time);
                        state.mouse_listener_callback.as_ref().map(|callback| {
                            (
                                callback.clone(),
                                MousePositionEvent {
                                    x,
                                    y,
                                    clicked: false,
                                    button: None,
                                },
                            )
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };

                if state.active {
                    if state.buttons_down.contains(&true)
                        || (state.mode == RecordingMouseMode::AllMoves
                            && should_commit_sampled_mouse_move(&state, event.time, x, y))
                    {
                        state.pending_mouse_move = None;
                        commit_mouse_move(&mut state, event.time, x, y);
                    } else {
                        state.pending_mouse_move = Some(PendingMouseMove {
                            time: event.time,
                            x,
                            y,
                        });
                    }
                }

                mouse_event
            }
            EventType::Wheel { delta_x, delta_y } => {
                if state.active {
                    commit_pending_mouse_move(&mut state);
                    if delta_y != 0 {
                        commit_action(
                            &mut state,
                            event.time,
                            RecordedActionKind::Scroll {
                                axis: ScrollAxis::Vertical,
                                // rdev reports positive vertical wheel movement as up;
                                // enigo uses positive values for down.
                                amount: saturating_i64_to_i32(delta_y.saturating_neg()),
                            },
                        );
                    }
                    if delta_x != 0 {
                        commit_action(
                            &mut state,
                            event.time,
                            RecordedActionKind::Scroll {
                                axis: ScrollAxis::Horizontal,
                                amount: saturating_i64_to_i32(delta_x),
                            },
                        );
                    }
                }
                None
            }
        }
    };

    if let Some((callback, event)) = mouse_listener_event {
        callback(event);
    }
}

fn commit_pending_mouse_move(state: &mut RecorderState) {
    if let Some(pending) = state.pending_mouse_move.take() {
        commit_mouse_move(state, pending.time, pending.x, pending.y);
    }
}

fn commit_mouse_move(state: &mut RecorderState, time: SystemTime, x: i32, y: i32) {
    if state.last_mouse_position == Some((x, y)) {
        return;
    }

    state.last_mouse_position = Some((x, y));
    state.last_mouse_move_time = Some(time);
    commit_action(
        state,
        time,
        RecordedActionKind::MouseMove {
            x,
            y,
            coordinate_mode: CoordinateMode::Absolute,
        },
    );
}

fn should_commit_sampled_mouse_move(
    state: &RecorderState,
    time: SystemTime,
    x: i32,
    y: i32,
) -> bool {
    let Some((last_x, last_y)) = state.last_mouse_position else {
        return true;
    };

    if (last_x, last_y) == (x, y) {
        return false;
    }

    let elapsed_ok = state
        .last_mouse_move_time
        .and_then(|last_time| time.duration_since(last_time).ok())
        .map(|elapsed| elapsed >= ALL_MOVES_MIN_INTERVAL)
        .unwrap_or(true);
    let dx = x.saturating_sub(last_x);
    let dy = y.saturating_sub(last_y);
    let distance_squared = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy));
    let min_distance_squared = ALL_MOVES_MIN_DISTANCE_PX * ALL_MOVES_MIN_DISTANCE_PX;

    elapsed_ok && distance_squared >= min_distance_squared
}

fn should_emit_mouse_listener_move(
    state: &RecorderState,
    previous_position: Option<(i32, i32)>,
    time: SystemTime,
    x: i32,
    y: i32,
) -> bool {
    let Some(last_time) = state.mouse_listener_last_emit_time else {
        return true;
    };

    if previous_position == Some((x, y)) {
        return false;
    }

    time.duration_since(last_time)
        .map(|elapsed| elapsed >= MOUSE_LISTENER_MIN_INTERVAL)
        .unwrap_or(true)
}

fn commit_action(state: &mut RecorderState, time: SystemTime, kind: RecordedActionKind) {
    let delay_ms = state
        .last_action_time
        .or(state.started_at)
        .and_then(|last_time| time.duration_since(last_time).ok())
        .map(duration_millis)
        .unwrap_or(0);

    if should_advance_time(state.last_action_time, time) {
        state.last_action_time = Some(time);
    }

    state.actions.push(RecordedAction { delay_ms, kind });
}

fn should_advance_time(current: Option<SystemTime>, next: SystemTime) -> bool {
    current
        .map(|current| next.duration_since(current).is_ok())
        .unwrap_or(true)
}

fn duration_millis(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}

fn saturating_f64_to_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

fn saturating_i64_to_i32(value: i64) -> i32 {
    value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn preceding_mouse_move_start(actions: &[RecordedAction], index: usize) -> usize {
    let mut start = index;
    while start > 0 && actions[start - 1].kind.is_mouse_move() {
        start -= 1;
    }
    start
}

fn rdev_button_to_macro_button(button: Button) -> Option<MouseButton> {
    match button {
        Button::Left => Some(MouseButton::Left),
        Button::Right => Some(MouseButton::Right),
        Button::Middle => Some(MouseButton::Middle),
        Button::Unknown(4) => Some(MouseButton::Mouse4),
        Button::Unknown(5) => Some(MouseButton::Mouse5),
        Button::Unknown(_) => None,
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

fn rdev_key_to_macro_key(key: Key) -> Option<&'static str> {
    let key = match key {
        Key::Alt | Key::AltGr => "Alt",
        Key::Backspace => "Backspace",
        Key::CapsLock => "CapsLock",
        Key::ControlLeft | Key::ControlRight => "Control",
        Key::Delete => "Delete",
        Key::DownArrow => "ArrowDown",
        Key::End => "End",
        Key::Escape => "Escape",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Home => "Home",
        Key::Insert => "Insert",
        Key::LeftArrow => "ArrowLeft",
        Key::MetaLeft | Key::MetaRight => "Meta",
        Key::PageDown => "PageDown",
        Key::PageUp => "PageUp",
        Key::Return | Key::KpReturn => "Enter",
        Key::RightArrow => "ArrowRight",
        Key::ShiftLeft | Key::ShiftRight => "Shift",
        Key::Space => "Space",
        Key::Tab => "Tab",
        Key::UpArrow => "ArrowUp",
        Key::PrintScreen => "PrintScreen",
        Key::ScrollLock => "ScrollLock",
        Key::Pause => "Pause",
        Key::NumLock => "NumLock",
        Key::BackQuote => "`",
        Key::Num1 | Key::Kp1 => "1",
        Key::Num2 | Key::Kp2 => "2",
        Key::Num3 | Key::Kp3 => "3",
        Key::Num4 | Key::Kp4 => "4",
        Key::Num5 | Key::Kp5 => "5",
        Key::Num6 | Key::Kp6 => "6",
        Key::Num7 | Key::Kp7 => "7",
        Key::Num8 | Key::Kp8 => "8",
        Key::Num9 | Key::Kp9 => "9",
        Key::Num0 | Key::Kp0 => "0",
        Key::Minus | Key::KpMinus => "-",
        Key::Equal => "=",
        Key::KeyQ => "q",
        Key::KeyW => "w",
        Key::KeyE => "e",
        Key::KeyR => "r",
        Key::KeyT => "t",
        Key::KeyY => "y",
        Key::KeyU => "u",
        Key::KeyI => "i",
        Key::KeyO => "o",
        Key::KeyP => "p",
        Key::LeftBracket => "[",
        Key::RightBracket => "]",
        Key::KeyA => "a",
        Key::KeyS => "s",
        Key::KeyD => "d",
        Key::KeyF => "f",
        Key::KeyG => "g",
        Key::KeyH => "h",
        Key::KeyJ => "j",
        Key::KeyK => "k",
        Key::KeyL => "l",
        Key::SemiColon => ";",
        Key::Quote => "'",
        Key::BackSlash | Key::IntlBackslash => "\\",
        Key::KeyZ => "z",
        Key::KeyX => "x",
        Key::KeyC => "c",
        Key::KeyV => "v",
        Key::KeyB => "b",
        Key::KeyN => "n",
        Key::KeyM => "m",
        Key::Comma => ",",
        Key::Dot | Key::KpDelete => ".",
        Key::Slash | Key::KpDivide => "/",
        Key::KpPlus => "+",
        Key::KpMultiply => "*",
        Key::Function | Key::Unknown(_) => return None,
        #[allow(unreachable_patterns)]
        _ => return None,
    };

    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct MockEmitter {
        elapsed: std::rc::Rc<std::cell::Cell<Duration>>,
        emitted: Vec<Duration>,
    }

    impl EmitterBackend for MockEmitter {
        fn validate_key(&self, key: &str) -> Result<()> {
            crate::input::parse_key(key).map(|_| ())
        }
        fn key_action(&mut self, _: &str, _: ActionMode) -> Result<()> {
            self.emitted.push(self.elapsed.get());
            self.elapsed
                .set(self.elapsed.get() + Duration::from_millis(1));
            Ok(())
        }
        fn type_text(&mut self, _: &str) -> Result<()> {
            unreachable!()
        }
        fn mouse_click(&mut self, _: MouseButton, _: ActionMode) -> Result<()> {
            unreachable!()
        }
        fn mouse_move(&mut self, _: i32, _: i32, _: CoordinateMode) -> Result<()> {
            unreachable!()
        }
        fn scroll(&mut self, _: ScrollAxis, _: i32) -> Result<()> {
            unreachable!()
        }
    }

    fn key_action(key: &str) -> RecordedAction {
        RecordedAction {
            delay_ms: 5,
            kind: RecordedActionKind::Key {
                key: key.into(),
                mode: ActionMode::Click,
            },
        }
    }

    #[test]
    fn deadlines_include_initial_pause_without_emission_or_rounding_drift() {
        let recorded = RecordedMacro::new(vec![key_action("A"); 1000]);
        for (speed, total_ms) in [(0.5, 10000), (1.0, 5000), (2.0, 2500), (f64::NAN, 5000)] {
            let mut emitter = MockEmitter::default();
            let clock = emitter.elapsed.clone();
            recorded
                .play_scheduled(&mut emitter, speed, |deadline| {
                    clock.set(clock.get().max(deadline));
                })
                .unwrap();
            assert_eq!(emitter.emitted[0], Duration::from_micros(total_ms));
            assert_eq!(emitter.emitted[999], Duration::from_millis(total_ms));
        }
    }

    #[test]
    fn invalid_key_prevents_partial_playback() {
        let mut emitter = MockEmitter::default();
        let recording = RecordedMacro::new(vec![key_action("Ctrl"), key_action("not-a-key")]);
        assert!(recording.playback(&mut emitter).is_err());
        assert!(emitter.emitted.is_empty());
    }

    #[test]
    fn platform_specific_recorded_keys_are_checked() {
        for key in [
            Key::Insert,
            Key::PrintScreen,
            Key::Pause,
            Key::NumLock,
            Key::ScrollLock,
        ] {
            let name = rdev_key_to_macro_key(key).unwrap();
            assert_eq!(
                crate::input::parse_key(name).is_ok(),
                !cfg!(target_os = "macos"),
                "{name}"
            );
        }
    }

    fn capture(mode: RecordingMouseMode, events: &[EventType]) -> Vec<RecordedActionKind> {
        let recorder = RdevRecorder::new();
        {
            let mut state = recorder.state.lock().unwrap();
            state.active = true;
            state.mode = mode;
        }
        recorder.event_interest.store(true, Ordering::Release);
        for (i, event_type) in events.iter().enumerate() {
            record_event(
                &recorder.state,
                &recorder.event_interest,
                Event {
                    time: SystemTime::UNIX_EPOCH + Duration::from_millis(i as u64),
                    name: None,
                    event_type: *event_type,
                },
            );
        }
        recorder
            .stop_recording()
            .unwrap()
            .actions
            .into_iter()
            .map(|a| a.kind)
            .collect()
    }

    #[test]
    fn drag_paths_and_wheel_targets_survive_both_sampling_modes() {
        use EventType::*;
        let move_to = |x: f64| MouseMove { x, y: 0.0 };
        for mode in [
            RecordingMouseMode::MovesBeforeClicks,
            RecordingMouseMode::AllMoves,
        ] {
            let actions = capture(
                mode,
                &[
                    move_to(1.),
                    ButtonPress(Button::Left),
                    move_to(2.),
                    move_to(3.),
                    ButtonRelease(Button::Left),
                    move_to(4.),
                    Wheel {
                        delta_x: 0,
                        delta_y: 1,
                    },
                ],
            );
            use RecordedActionKind as A;
            assert!(matches!(
                actions.as_slice(),
                [
                    A::MouseMove { x: 1, .. },
                    A::MouseButton {
                        mode: ActionMode::Press,
                        ..
                    },
                    A::MouseMove { x: 2, .. },
                    A::MouseMove { x: 3, .. },
                    A::MouseButton {
                        mode: ActionMode::Release,
                        ..
                    },
                    A::MouseMove { x: 4, .. },
                    A::Scroll { amount: -1, .. }
                ]
            ));
        }
    }

    #[test]
    fn stop_flushes_final_sampled_move() {
        let actions = capture(
            RecordingMouseMode::AllMoves,
            &[
                EventType::MouseMove { x: 2., y: 3. },
                EventType::MouseMove { x: 3., y: 4. },
            ],
        );
        assert!(matches!(
            actions.last(),
            Some(RecordedActionKind::MouseMove { x: 3, y: 4, .. })
        ));
    }

    #[test]
    fn trim_trailing_stop_click_removes_button_pair_and_moves() {
        let mut recorded = RecordedMacro::new(vec![
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "a".to_string(),
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 10,
                kind: RecordedActionKind::MouseMove {
                    x: 10,
                    y: 10,
                    coordinate_mode: CoordinateMode::Absolute,
                },
            },
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 1,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Release,
                },
            },
        ]);

        recorded.trim_trailing_mouse_click();

        assert_eq!(recorded.actions.len(), 1);
    }

    #[test]
    fn trim_trailing_stop_click_keeps_prior_mouse_click() {
        let mut recorded = RecordedMacro::new(vec![
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::MouseMove {
                    x: 100,
                    y: 100,
                    coordinate_mode: CoordinateMode::Absolute,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Release,
                },
            },
            RecordedAction {
                delay_ms: 100,
                kind: RecordedActionKind::MouseMove {
                    x: 20,
                    y: 20,
                    coordinate_mode: CoordinateMode::Absolute,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Release,
                },
            },
        ]);

        recorded.trim_trailing_mouse_click();

        assert_eq!(recorded.actions.len(), 3);
        assert!(matches!(
            recorded.actions.last().map(|action| &action.kind),
            Some(RecordedActionKind::MouseButton {
                mode: ActionMode::Release,
                ..
            })
        ));
    }

    #[test]
    fn trim_trailing_stop_click_keeps_mouse_move_only_macro() {
        let mut recorded = RecordedMacro::new(vec![
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::MouseMove {
                    x: 100,
                    y: 100,
                    coordinate_mode: CoordinateMode::Absolute,
                },
            },
            RecordedAction {
                delay_ms: 25,
                kind: RecordedActionKind::MouseMove {
                    x: 140,
                    y: 130,
                    coordinate_mode: CoordinateMode::Absolute,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::MouseButton {
                    button: MouseButton::Left,
                    mode: ActionMode::Release,
                },
            },
        ]);

        recorded.trim_trailing_mouse_click();

        assert_eq!(recorded.actions.len(), 2);
        assert!(
            recorded
                .actions
                .iter()
                .all(|action| action.kind.is_mouse_move())
        );
    }

    #[test]
    fn trim_trailing_recording_shortcut_removes_global_stop_hotkey_tail() {
        let mut recorded = RecordedMacro::new(vec![
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "a".to_string(),
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 10,
                kind: RecordedActionKind::Key {
                    key: "Control".to_string(),
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "Shift".to_string(),
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "F1".to_string(),
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 5,
                kind: RecordedActionKind::Key {
                    key: "F1".to_string(),
                    mode: ActionMode::Release,
                },
            },
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "Shift".to_string(),
                    mode: ActionMode::Release,
                },
            },
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "Control".to_string(),
                    mode: ActionMode::Release,
                },
            },
        ]);

        recorded.trim_trailing_recording_shortcut();

        assert_eq!(recorded.actions.len(), 1);
        assert!(matches!(
            recorded.actions.last().map(|action| &action.kind),
            Some(RecordedActionKind::Key { key, .. }) if key == "a"
        ));
    }

    #[test]
    fn trim_trailing_recording_shortcut_keeps_normal_modifier_tail() {
        let mut recorded = RecordedMacro::new(vec![
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "Control".to_string(),
                    mode: ActionMode::Press,
                },
            },
            RecordedAction {
                delay_ms: 0,
                kind: RecordedActionKind::Key {
                    key: "Shift".to_string(),
                    mode: ActionMode::Release,
                },
            },
        ]);

        recorded.trim_trailing_recording_shortcut();

        assert_eq!(recorded.actions.len(), 2);
    }

    #[test]
    fn json_round_trip_keeps_actions() {
        let recorded = RecordedMacro::new(vec![RecordedAction {
            delay_ms: 25,
            kind: RecordedActionKind::Scroll {
                axis: ScrollAxis::Vertical,
                amount: -1,
            },
        }]);

        let json = recorded.to_json().unwrap();
        let restored = RecordedMacro::from_json(&json).unwrap();

        assert_eq!(recorded, restored);
    }
}
