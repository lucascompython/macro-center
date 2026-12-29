//! rdev converts Windows keyboard events to virtual keys, losing both the
//! hardware position and the extended bit. Use the same listener thread and
//! message loop for scan codes, and keep rdev's mouse events only.
use rdev::{Event, EventType, Key, ListenError};
use std::{cell::OnceCell, ptr::null_mut, time::SystemTime};
use windows_sys::Win32::{
    Foundation::{GetLastError, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{VK_NUMLOCK, VK_PAUSE},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static RECORD: OnceCell<Box<dyn Fn(Event)>> = const { OnceCell::new() };
}

pub(crate) fn listen(record: impl Fn(Event) + 'static) -> Result<(), ListenError> {
    // The recorder creates a fresh thread for each listener.
    RECORD.with(|slot| {
        slot.set(Box::new(record))
            .map_err(|_| ListenError::KeyboardError)
    })?;
    // SAFETY: low-level keyboard callbacks run on the installing thread.
    // The callback and thread-local state live through the message loop.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_event), null_mut(), 0) };
    if hook.is_null() {
        return Err(ListenError::KeyHookError(unsafe { GetLastError() }));
    }
    let result = rdev::listen(|event| {
        if !matches!(
            event.event_type,
            EventType::KeyPress(_) | EventType::KeyRelease(_)
        ) {
            dispatch(event);
        }
    });
    // SAFETY: hook was successfully installed above and is removed once.
    unsafe {
        UnhookWindowsHookEx(hook);
    }
    result
}

fn dispatch(event: Event) {
    RECORD.with(|slot| {
        if let Some(record) = slot.get() {
            record(event);
        }
    });
}

unsafe extern "system" fn key_event(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: WH_KEYBOARD_LL supplies a KBDLLHOOKSTRUCT for HC_ACTION.
        let info = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        let key = match info.vkCode as u16 {
            VK_PAUSE => Some(Key::Pause),
            VK_NUMLOCK => Some(Key::NumLock),
            _ => crate::physical::from_scan(info.scanCode as u16, info.flags & LLKHF_EXTENDED != 0),
        };
        if let Some(key) = key {
            let event_type = if info.flags & LLKHF_UP == 0 {
                EventType::KeyPress(key)
            } else {
                EventType::KeyRelease(key)
            };
            dispatch(Event {
                event_type,
                time: SystemTime::now(),
                name: None,
            });
        }
    }
    // SAFETY: forward the original arguments without suppressing input.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}
