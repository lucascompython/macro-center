mod graph;
mod run;
mod values;

use graph::{Program, Project};
use libmacrocenter::{
    capabilities::{Capability, DesktopCapabilities, desktop_capabilities},
    input::{EmitterBackend, InputSimulator, KeyIdentity, parse_key_identity},
    types::{ActionMode, MouseButton},
};
use rapidhash::RapidHashMap;
use serde::Serialize;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tauri::{
    AppHandle, Manager,
    ipc::{Channel, InvokeResponseBody, IpcResponse},
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tokio::sync::{Mutex, Notify, mpsc};
use values::{Persistent, Values};

const EMERGENCY: &str = "Ctrl+Shift+F12";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Control {
    Key(KeyIdentity),
    Button(MouseButton),
}

struct Held {
    name: String,
    owners: Vec<usize>,
}

struct Input {
    device: Box<dyn EmitterBackend>,
    held: RapidHashMap<Control, Held>,
}

impl Control {
    fn emit(
        self,
        device: &mut dyn EmitterBackend,
        name: &str,
        mode: ActionMode,
    ) -> Result<(), String> {
        match self {
            Self::Key(_) => device.key_action(name, mode),
            Self::Button(button) => device.mouse_click(button, mode),
        }
        .map_err(|e| e.to_string())
    }
}

impl Input {
    fn new(device: impl EmitterBackend + 'static) -> Self {
        Self {
            device: Box::new(device),
            held: RapidHashMap::default(),
        }
    }

    fn key(&mut self, name: &str, mode: ActionMode, owner: usize) -> Result<(), String> {
        let key = parse_key_identity(name).map_err(|e| e.to_string())?;
        self.act(Control::Key(key), name, mode, owner)
    }

    fn act(
        &mut self,
        control: Control,
        name: &str,
        mode: ActionMode,
        owner: usize,
    ) -> Result<(), String> {
        if let Some(held) = self.held.get_mut(&control) {
            match mode {
                ActionMode::Press => {
                    if !held.owners.contains(&owner) {
                        held.owners.push(owner);
                    }
                }
                ActionMode::Release => {
                    if held.owners.as_slice() == [owner] {
                        control.emit(&mut *self.device, &held.name, mode)?;
                        self.held.remove(&control);
                    } else {
                        held.owners.retain(|&id| id != owner);
                    }
                }
                // A click would send a key-up during an active hold.
                ActionMode::Click => {}
            }
            return Ok(());
        }
        // Standalone releases are intentional in some macros.
        control.emit(&mut *self.device, name, mode)?;
        if mode == ActionMode::Press {
            self.held.insert(
                control,
                Held {
                    name: name.into(),
                    owners: vec![owner],
                },
            );
        }
        Ok(())
    }

    fn release(&mut self, owner: Option<usize>) {
        self.held.retain(|control, held| {
            if let Some(owner) = owner {
                held.owners.retain(|&id| id != owner);
                if !held.owners.is_empty() {
                    return true;
                }
            }
            control
                .emit(&mut *self.device, &held.name, ActionMode::Release)
                .is_err()
        });
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.release(None);
    }
}

#[derive(Default)]
struct Stop {
    requested: AtomicBool,
    wake: Notify,
}

impl Stop {
    fn request(&self) {
        self.requested.store(true, Ordering::Release);
        self.wake.notify_one();
    }
}

// Serialize borrowed maps straight into Tauri's IPC buffer.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Update<'a> {
    Snapshot(&'a Values),
    Persistent(&'a Values),
    Error(&'a str),
    Stopped(bool),
}

fn send(channel: &Channel<InvokeResponseBody>, update: Update<'_>) -> tauri::Result<()> {
    channel.send(update.body()?)
}

// One executor thread owns the simulator and all mutable run state. No lock is
// held while emitting input, evaluating a graph, or sleeping between ticks.
struct Host {
    program: Program,
    input: RefCell<Input>,
    store: RefCell<Persistent>,
    stop: Arc<Stop>,
    updates: Channel<InvokeResponseBody>,
    app: Option<AppHandle>,
}

impl Host {
    fn stopping(&self) -> bool {
        self.stop.requested.load(Ordering::Acquire)
    }
    fn error(&self, message: String) {
        let _ = send(&self.updates, Update::Error(&message));
    }
    fn report(&self, vars: &Values) {
        let _ = send(&self.updates, Update::Snapshot(vars));
        self.flush();
    }
    fn flush(&self) {
        let mut store = self.store.borrow_mut();
        if store.dirty && send(&self.updates, Update::Persistent(&store.values)).is_ok() {
            store.dirty = false;
        }
    }
    async fn drive(self: Rc<Self>, receivers: Vec<mpsc::UnboundedReceiver<bool>>) {
        let tasks = tokio::task::LocalSet::new();
        for (index, events) in receivers.into_iter().enumerate() {
            tasks.spawn_local(run::listen(self.clone(), index, events));
        }
        tasks.run_until(self.stop.wake.notified()).await;
        drop(tasks);
        self.input.borrow_mut().release(None);
        self.flush();
    }
}

struct Session {
    stop: Arc<Stop>,
    shortcuts: Vec<Shortcut>,
    worker: thread::JoinHandle<()>,
}

// Only start, stop and emergency teardown touch this mutex.
#[derive(Default)]
pub struct Engine(Mutex<Option<Session>>);

fn unregister(app: &AppHandle, keys: Vec<Shortcut>) {
    for key in keys.into_iter().rev() {
        if let Err(error) = app.global_shortcut().unregister(key) {
            eprintln!("Shortcut cleanup: {error}");
        }
    }
}

fn shutdown(app: &AppHandle, session: Session) {
    session.stop.request();
    unregister(app, session.shortcuts);
    if session.worker.join().is_err() {
        eprintln!("Macro worker failed");
    }
}

#[tauri::command]
pub async fn stop_macros(app: AppHandle, state: tauri::State<'_, Engine>) -> Result<(), String> {
    let mut slot = state.0.lock().await;
    if let Some(session) = slot.take() {
        shutdown(&app, session);
    }
    Ok(())
}

fn available_shortcut(app: &AppHandle, name: &str) -> Result<Shortcut, String> {
    let key = name
        .parse::<Shortcut>()
        .map_err(|e| format!("Invalid shortcut {name}: {e}"))?;
    let manager = app.global_shortcut();
    if manager.is_registered(key) {
        return Err(format!("Shortcut {name} is already in use"));
    }
    Ok(key)
}

#[derive(Serialize)]
pub struct CompatibilityReport {
    blocked: bool,
    summary: String,
}

fn describe(status: &Capability) -> String {
    match status {
        Capability::Available => "Backend ready".into(),
        Capability::Unverified(reason) => format!("Unverified. {reason}"),
        Capability::PermissionDenied(reason) => format!("Permission denied. {reason}"),
        Capability::Unsupported(reason) => format!("Unsupported. {reason}"),
        Capability::Unavailable(reason) => format!("Unavailable. {reason}"),
    }
}

fn report(caps: DesktopCapabilities, warnings: &[String]) -> CompatibilityReport {
    let blocked = caps.input.blocks_use() || caps.shortcuts.blocks_use();
    let mut lines = vec![
        caps.desktop.to_string(),
        format!("Keyboard and pointer: {}", describe(&caps.input)),
        format!(
            "Global shortcuts and emergency stop ({EMERGENCY}): {}",
            describe(&caps.shortcuts)
        ),
        format!("Recording (optional): {}", describe(&caps.recording)),
    ];
    lines.extend_from_slice(warnings);
    CompatibilityReport {
        blocked,
        summary: lines.join("\n\n"),
    }
}

#[tauri::command]
pub async fn project_compatibility(
    app: AppHandle,
    project: Project,
) -> Result<CompatibilityReport, String> {
    let program = project.compile()?;
    let mut caps = desktop_capabilities();
    if !caps.shortcuts.blocks_use() {
        let mut seen = std::collections::HashSet::new();
        for name in
            std::iter::once(EMERGENCY).chain(program.bindings.iter().map(|b| b.shortcut.as_str()))
        {
            match available_shortcut(&app, name) {
                Ok(key) if seen.insert(key.id()) => continue,
                Ok(_) => {
                    caps.shortcuts =
                        Capability::Unavailable(format!("Duplicate or reserved shortcut {name}."))
                }
                Err(error) => caps.shortcuts = Capability::Unavailable(error),
            }
            break;
        }
    }
    Ok(report(caps, &app.state::<crate::RecordingWarnings>().0))
}

fn register(
    app: &AppHandle,
    name: &str,
    keys: &mut Vec<Shortcut>,
    callback: impl Fn(bool) + Send + Sync + 'static,
) -> Result<(), String> {
    let key = available_shortcut(app, name)?;
    let manager = app.global_shortcut();
    let down = AtomicBool::new(false);
    manager
        .on_shortcut(key, move |_, _, event| {
            let pressed = event.state == ShortcutState::Pressed;
            if down.swap(pressed, Ordering::Relaxed) != pressed {
                callback(pressed);
            }
        })
        .map_err(|e| format!("Cannot register {name}: {e}"))?;
    keys.push(key);
    Ok(())
}

#[tauri::command]
pub async fn start_macros(
    app: AppHandle,
    state: tauri::State<'_, Engine>,
    project: Project,
    persistent: Values,
    updates: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let mut slot = state.0.lock().await;
    if let Some(session) = slot.take() {
        shutdown(&app, session);
    }
    let program = project.compile()?;
    let device = InputSimulator::new().map_err(|e| e.to_string())?;
    let stop = Arc::new(Stop::default());
    let mut shortcuts = Vec::with_capacity(program.bindings.len() + 1);
    let mut receivers = Vec::with_capacity(program.bindings.len());
    let emergency = stop.clone();
    register(&app, EMERGENCY, &mut shortcuts, move |pressed| {
        if pressed {
            emergency.request()
        }
    })?;
    for binding in &program.bindings {
        let (tx, rx) = mpsc::unbounded_channel();
        if let Err(e) = register(&app, &binding.shortcut, &mut shortcuts, move |pressed| {
            let _ = tx.send(pressed);
        }) {
            unregister(&app, shortcuts);
            return Err(e);
        }
        receivers.push(rx);
    }
    let signal = stop.clone();
    let handle = app.clone();
    let result = thread::Builder::new()
        .name("macro-engine".into())
        .spawn(move || {
            let host = Rc::new(Host {
                program,
                app: Some(handle.clone()),
                stop: signal.clone(),
                updates: updates.clone(),
                store: RefCell::new(Persistent {
                    values: persistent,
                    dirty: false,
                }),
                input: RefCell::new(Input::new(device)),
            });
            match tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
            {
                Ok(runtime) => runtime.block_on(host.drive(receivers)),
                Err(error) => host.error(error.to_string()),
            }
            let _ = send(&updates, Update::Stopped(true));
            // The plugin calls handlers under its registry lock. Unregister only
            // after leaving the handler and never tear down a replacement session.
            tauri::async_runtime::spawn(async move {
                let engine = handle.state::<Engine>();
                let mut slot = engine.0.lock().await;
                if slot.as_ref().is_some_and(|s| Arc::ptr_eq(&signal, &s.stop))
                    && let Some(session) = slot.take()
                {
                    unregister(&handle, session.shortcuts);
                }
            });
        });
    let worker = match result {
        Ok(worker) => worker,
        Err(e) => {
            unregister(&app, shortcuts);
            return Err(e.to_string());
        }
    };
    *slot = Some(Session {
        stop,
        shortcuts,
        worker,
    });
    Ok(())
}

#[cfg(test)]
mod tests;
