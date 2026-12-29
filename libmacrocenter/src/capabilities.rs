//! Non-interactive checks for the built-in desktop backends.
use enigo::{Enigo, NewConError, Settings};
use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", content = "detail", rename_all = "camelCase")]
pub enum Capability {
    Available,
    Unverified(String),
    Unsupported(String),
    PermissionDenied(String),
    Unavailable(String),
}

impl Capability {
    pub fn blocks_use(&self) -> bool {
        !matches!(self, Self::Available | Self::Unverified(_))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopCapabilities {
    pub desktop: &'static str,
    /// Keyboard, text and pointer actions share one Enigo connection.
    pub input: Capability,
    /// Includes the emergency stop. Individual bindings still need registration.
    pub shortcuts: Capability,
    pub recording: Capability,
}

fn input_status(result: Result<(), NewConError>) -> Capability {
    match result {
        Ok(()) => Capability::Available,
        Err(NewConError::NoPermission) => Capability::PermissionDenied(
            "Allow input simulation in system settings (Accessibility on macOS).".into(),
        ),
        Err(error) => Capability::Unavailable(error.to_string()),
    }
}

#[cfg(target_os = "linux")]
fn device_access() -> Capability {
    // Check access without opening a device or starting a keyboard listener.
    use rustix::fs::{Access, access};
    let unknown = Capability::Unverified("Recording requires access to input devices.".into());
    let entries = match std::fs::read_dir("/dev/input") {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Capability::PermissionDenied(e.to_string());
        }
        Err(_) => return unknown,
    };
    let mut denied = false;
    for entry in entries.flatten() {
        if !entry.file_name().as_encoded_bytes().starts_with(b"event") {
            continue;
        }
        match access(entry.path(), Access::READ_OK) {
            Ok(()) => return unknown,
            Err(rustix::io::Errno::ACCESS) => denied = true,
            Err(_) => {}
        }
    }
    if denied {
        Capability::PermissionDenied("Cannot read /dev/input/event* for recording.".into())
    } else {
        unknown
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
}

/// Checks backend initialization without emitting events, reserving shortcuts,
/// prompting for access or capturing user input. Availability is not an
/// end-to-end test of a particular target application.
pub fn desktop_capabilities() -> DesktopCapabilities {
    #[cfg(target_os = "linux")]
    {
        if wayland() {
            return DesktopCapabilities {
                desktop: "Linux Wayland",
                input: Capability::Unsupported("Playback targets X11 windows only.".into()),
                shortcuts: Capability::Unsupported(
                    "Global shortcuts and emergency stop require an X11 session.".into(),
                ),
                recording: device_access(),
            };
        }
        if std::env::var_os("DISPLAY").is_none_or(|v| v.is_empty()) {
            return DesktopCapabilities {
                desktop: "Linux without DISPLAY",
                input: Capability::Unavailable("No X11 display.".into()),
                shortcuts: Capability::Unavailable("No X11 display.".into()),
                recording: Capability::Unavailable("No X11 display.".into()),
            };
        }
    }

    let settings = Settings {
        open_prompt_to_get_permissions: false,
        ..Settings::default()
    };
    DesktopCapabilities {
        desktop: if cfg!(target_os = "linux") {
            "Linux X11"
        } else {
            std::env::consts::OS
        },
        input: input_status(Enigo::new(&settings).map(drop)),
        shortcuts: Capability::Unverified(
            "Bindings are registered when you arm the project.".into(),
        ),
        recording: Capability::Unverified(
            "Capture is checked separately when recording starts.".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permission_errors_are_distinct_from_connection_failures() {
        let status = input_status(Err(NewConError::NoPermission));
        assert!(matches!(status, Capability::PermissionDenied(_)));
        assert!(status.blocks_use());
        assert!(matches!(
            input_status(Err(NewConError::Reply)),
            Capability::Unavailable(_)
        ));
        assert!(!input_status(Ok(())).blocks_use());
        assert!(!Capability::Unverified(String::new()).blocks_use());
    }
}
