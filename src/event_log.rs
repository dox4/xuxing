use core_graphics::event::{CGEvent, CGEventType, EventField};
use foreign_types_shared::ForeignType;
use tracing::info;

unsafe extern "C" {
    fn CGEventGetTimestamp(event: *const core_graphics::sys::CGEvent) -> u64;
}

/// Records the original event fields and the value returned by the event tap callback.
pub fn log_callback_result(callback_type: CGEventType, event: &CGEvent, result: &str) {
    let event_type = event.get_type() as u32;
    let flags = event.get_flags().bits();
    let timestamp_ns = unsafe { CGEventGetTimestamp(event.as_ptr()) };

    match event_type {
        10..=12 => info!(
            "KEY_EVENT callback_type={callback_type:?} event_type={event_type} keycode={} keyboard_type={} flags={flags:#010X} event_timestamp_ns={timestamp_ns} callback_result={result}",
            event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE),
            event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYBOARD_TYPE),
        ),
        _ => info!(
            "TAP_EVENT callback_type={callback_type:?} event_type={event_type:#010X} flags={flags:#010X} event_timestamp_ns={timestamp_ns} callback_result={result}",
        ),
    }
}
