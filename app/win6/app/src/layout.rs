//! Keep the existing webview, editor session and drag/drop listeners when
//! switching to the compact setup window. All sizes are in logical pixels.
use std::sync::Mutex;
use tauri::{LogicalSize, PhysicalPosition, State, WebviewWindow};

const WELCOME: LogicalSize<f64> = LogicalSize::new(456., 490.);
const WELCOME_MIN: LogicalSize<f64> = LogicalSize::new(406., 450.);
const EDITOR_MIN: LogicalSize<f64> = LogicalSize::new(740., 500.);

#[derive(Default)]
pub(super) struct Layout(Mutex<Option<LogicalSize<f64>>>);

#[tauri::command]
pub(super) fn preview_welcome() -> bool {
    std::env::args_os().skip(1).any(|arg| arg == "--welcome")
}

// Anchor both views to the same center, including on monitors left of the
// primary display. Keep the title bar reachable when expanding near an edge.
fn offset(origin: i32, old: u32, new: u32, start: i32, span: u32) -> i32 {
    let center = origin as i64 + (old as i64 - new as i64) / 2;
    let lower = start as i64;
    center.clamp(lower, lower + span.saturating_sub(new) as i64) as i32
}

fn resize(window: &WebviewWindow, welcome: bool, layout: &Layout) -> tauri::Result<()> {
    let mut saved = layout.0.lock().unwrap_or_else(|e| e.into_inner());
    if welcome == saved.is_some() {
        return Ok(());
    }
    // The OS controls the frame in a full-screen space or a maximized window.
    // Leave that user choice alone, even if setup was reopened from settings.
    if window.is_fullscreen()? || window.is_maximized()? {
        if !welcome {
            window.set_min_size(Some(EDITOR_MIN))?;
            saved.take();
        }
        return Ok(());
    }
    let scale = window.scale_factor()?;
    let inner = window.inner_size()?;
    let outer = window.outer_size()?;
    let position = window.outer_position()?;
    let monitor = window.current_monitor()?;
    let target = match *saved {
        None => WELCOME,
        Some(size) => size,
    };
    if welcome {
        window.set_min_size(Some(WELCOME_MIN))?;
        *saved = Some(inner.to_logical(scale));
    }
    window.set_size(target)?;
    if !welcome {
        window.set_min_size(Some(EDITOR_MIN))?;
        saved.take();
    }
    if let Some(monitor) = monitor {
        let area = monitor.work_area();
        let next = target.to_physical::<u32>(scale);
        let width = next.width + outer.width.saturating_sub(inner.width);
        let height = next.height + outer.height.saturating_sub(inner.height);
        window.set_position(PhysicalPosition::new(
            offset(
                position.x,
                outer.width,
                width,
                area.position.x,
                area.size.width,
            ),
            offset(
                position.y,
                outer.height,
                height,
                area.position.y,
                area.size.height,
            ),
        ))?;
    }
    Ok(())
}

// The window starts hidden so an existing user never sees setup and a new
// user never sees a full-width editor flash. A resize error must not strand it.
#[tauri::command]
pub(super) fn present_window(
    window: WebviewWindow,
    welcome: bool,
    layout: State<'_, Layout>,
) -> Result<(), String> {
    let resized = resize(&window, welcome, &layout);
    if !window.is_visible().unwrap_or(false) {
        window.show().map_err(|err| err.to_string())?;
        let _ = window.set_focus();
    }
    resized.map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_on_same_or_negative_origin_display() {
        for x in [480, -1440] {
            let screen = if x > 0 { 0 } else { -1920 };
            let start = offset(x, 980, 456, screen, 1920);
            assert_eq!(start, x + 262);
            assert_eq!(offset(start, 456, 980, screen, 1920), x);
        }
    }
    #[test]
    fn keep_expanded_editor_within_work_area() {
        assert_eq!(offset(0, 456, 980, 0, 1920), 0);
        assert_eq!(offset(1450, 456, 980, 0, 1920), 940);
        assert_eq!(offset(400, 490, 620, 32, 500), 32);
    }
}
