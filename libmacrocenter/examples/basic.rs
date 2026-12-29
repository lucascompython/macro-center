use libmacrocenter::hotkey::HotkeyManager;
use libmacrocenter::input::InputSimulator;
use libmacrocenter::types::{ActionMode, CoordinateMode, MouseButton, ScrollAxis};
use std::thread;
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("--emit") => {
            println!("Sending keyboard and mouse input in 3 seconds. Focus a safe test window.");
            thread::sleep(Duration::from_secs(3));
            let mut sim = InputSimulator::new()?;
            sim.type_text("Hello from libmacrocenter!")?;
            sim.key_action("enter", ActionMode::Click)?;
            sim.mouse_move(500, 500, CoordinateMode::Absolute)?;
            sim.mouse_click(MouseButton::Left, ActionMode::Click)?;
            sim.scroll(ScrollAxis::Vertical, 3)?;
            return Ok(());
        }
        Some("--listen") => {}
        _ => {
            println!(
                "Use --listen for global hotkeys or --emit to send real keyboard and mouse input."
            );
            return Ok(());
        }
    }

    // NOTE: global-hotkey requires an event loop on the current thread.
    // on Linux (X11), this example should work. On macOS/Windows,
    // you need a proper event loop running.
    let mut mgr = HotkeyManager::new()?;

    // register a hotkey
    let id = mgr.register("Ctrl+Shift+M")?;
    println!("Registered hotkey Ctrl+Shift+M with id: {id}");

    let f5_id = mgr.register("F5")?;
    println!("Registered hotkey F5 with id: {f5_id}");

    println!("\nListening for hotkeys... Press Ctrl+C to exit.");
    println!("Try pressing Ctrl+Shift+M or F5!\n");

    loop {
        if let Some(event) = mgr.poll_event() {
            let name = if event.id == id {
                "Ctrl+Shift+M"
            } else if event.id == f5_id {
                "F5"
            } else {
                "Unknown"
            };
            println!("Hotkey event: {name} -> {:?}", event.state);
        }

        thread::sleep(Duration::from_millis(10));
    }
}
