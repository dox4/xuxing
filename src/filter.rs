use core_graphics::event::{CGEvent, EventField};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::{info, trace};

use crate::config::KEYCODE_NAMES;

// CGEventType 的原始数值。
// core_graphics crate 的 CGEventType 没有实现 PartialEq，
// 所以直接用 i64 比较。
//   10 = KeyDown（按键按下）
//   11 = KeyUp  （按键松开）
//   12 = FlagsChanged（修饰键变化）
const KEY_DOWN: i64 = 10;
const KEY_UP: i64 = 11;
const FLAGS_CHANGED: i64 = 12;

// 鼠标事件类型
const LEFT_DOWN: i64 = 1;
const LEFT_UP: i64 = 2;
const RIGHT_DOWN: i64 = 3;
const RIGHT_UP: i64 = 4;

/// 鼠标按键 bounce 检测的硬编码延迟（毫秒）。
/// 鼠标按键 bounce 通常比键盘按键慢，20ms 是一个合理的默认值。
const MOUSE_BOUNCE_DELAY_MS: f64 = 20.0;

/// 将鼠标 CGEventType 原始值映射为可读的事件类型名称。
fn mouse_event_name(event_type: i64) -> &'static str {
    match event_type {
        1 => "LeftDown",
        2 => "LeftUp",
        3 => "RightDown",
        4 => "RightUp",
        5 => "Moved",
        22 => "ScrollWheel",
        _ => "Unknown",
    }
}

/// 防抖过滤器的只读配置，从 `Config` 构建。
///
/// 这部分数据在程序启动时确定，运行期间不会改变。
/// 存储在全局 `OnceLock` 中，所有线程只读访问。
pub struct FilterConfig {
    /// 是否启用防抖过滤。false 时只监听不拦截。
    pub enabled: bool,
    /// 每个键的防抖延迟（毫秒），0 表示不拦截该键
    pub key_delays: [u32; 146],
    /// 丢弃抖动事件的配对 KeyUp 时也更新时间戳，
    /// 使后续事件更容易被继续判定为抖动，形成链式拦截。
    pub use_dropped_timestamp: bool,
    /// 跳过指定 keyboard_type 的事件，不进行防抖过滤
    pub skip_keyboard_types: Vec<i64>,
}

impl FilterConfig {
    pub fn new(
        key_delays: [u32; 146],
        enabled: bool,
        use_dropped_timestamp: bool,
        skip_keyboard_types: Vec<i64>,
    ) -> Self {
        FilterConfig {
            key_delays,
            enabled,
            use_dropped_timestamp,
            skip_keyboard_types,
        }
    }
}

// ============================================================
// 可变状态（运行时持续更新）
// ============================================================

/// 单个按键的状态。
#[derive(Clone)]
struct KeyRecord {
    /// 上一次事件的时间戳（秒，f64）
    timestamp: f64,
    /// 上一次事件的类型（KEY_DOWN 或 KEY_UP）
    event_type: i64,
    /// 标记：下一个事件（KeyUp）需要被丢弃
    dismiss_next: bool,
}

impl KeyRecord {
    fn should_check(&self, input_event_type: i64) -> bool {
        return input_event_type == KEY_DOWN && self.event_type == KEY_UP && self.timestamp != 0.0;
    }
}

impl Default for KeyRecord {
    fn default() -> Self {
        KeyRecord {
            timestamp: 0.0,
            event_type: 0,
            dismiss_next: false,
        }
    }
}

/// 单个键盘设备的按键状态。
///
/// macOS 的虚拟键码（keycode）范围是 0-145，所以用长度为 146 的数组做 O(1) 查找。
#[derive(Clone)]
pub struct KeyMark {
    records: [KeyRecord; 146],
}

impl Default for KeyMark {
    fn default() -> Self {
        KeyMark {
            records: [const {
                KeyRecord {
                    timestamp: 0.0,
                    event_type: 0,
                    dismiss_next: false,
                }
            }; 146],
        }
    }
}

/// 单个鼠标按键的状态。
#[derive(Clone)]
struct MouseRecord {
    /// 上一次事件的时间戳（秒，f64）
    timestamp: f64,
    /// 上一次事件的类型（LEFT_DOWN / LEFT_UP / RIGHT_DOWN / RIGHT_UP）
    event_type: i64,
    /// 标记：下一个配对事件需要被丢弃
    dismiss_next: bool,
}

impl Default for MouseRecord {
    fn default() -> Self {
        MouseRecord {
            timestamp: 0.0,
            event_type: 0,
            dismiss_next: false,
        }
    }
}

/// 鼠标按键状态（左右键各一个记录）。
#[derive(Clone, Default)]
pub struct MouseState {
    left: MouseRecord,
    right: MouseRecord,
}

// ============================================================
// 抖动检测逻辑
// ============================================================

/// 判断一个键盘事件是否应该被丢弃。
///
/// 返回 `true` 表示该事件是抖动，应该丢弃（应用不会收到该事件）。
/// 返回 `false` 表示正常事件，放行。
///
/// 判断流程（翻译自 Unshaky 的 ShakyPressPreventer.m）：
///
/// 0. 未启用过滤 → 放行（只监听不拦截）
/// 1. keyboard_type 在跳过列表中 → 放行
/// 2. 键码越界或延迟为 0 → 放行
/// 3. 更新该键的状态（时间戳、事件类型）
/// 4. 如果该键被标记为"丢弃下一个配对 KeyUp" → 丢弃
/// 5. 抖动检测核心：KeyDown 紧跟在 KeyUp 之后，且间隔 < 配置的延迟 → 丢弃
pub fn should_drop(
    config: &FilterConfig,
    state: &mut HashMap<i64, KeyMark>,
    mouse_state: &mut MouseState,
    event: &CGEvent,
) -> bool {
    let event_type = event.get_type() as i64;
    let timestamp = event_timestamp();

    // 鼠标按键事件：应用 bounce 检测
    if event_type == LEFT_DOWN
        || event_type == LEFT_UP
        || event_type == RIGHT_DOWN
        || event_type == RIGHT_UP
    {
        let (record, button_name) = if event_type == LEFT_DOWN || event_type == LEFT_UP {
            (&mut mouse_state.left, "Left")
        } else {
            (&mut mouse_state.right, "Right")
        };

        let type_name = mouse_event_name(event_type);
        let interval_ms = (timestamp - record.timestamp) * 1000.0;

        if !config.enabled {
            record.timestamp = timestamp;
            record.event_type = event_type;
            info!("MOUSE {:<10} interval={:>20.2}ms", type_name, interval_ms);
            return false;
        }

        // 丢弃被标记的下一个事件
        if record.dismiss_next {
            record.dismiss_next = false;
            if config.use_dropped_timestamp {
                record.timestamp = timestamp;
            }
            info!(
                "MOUSE {:<10} interval={:>20.2}ms, dismissed for paired down/up.",
                type_name, interval_ms
            );
            return true;
        }

        // 抖动检测：MouseDown 紧跟在 MouseUp 之后，间隔 < 延迟
        let (down_type, up_type) = if button_name == "Left" {
            (LEFT_DOWN, LEFT_UP)
        } else {
            (RIGHT_DOWN, RIGHT_UP)
        };
        if event_type == down_type
            && record.event_type == up_type
            && record.timestamp != 0.0
            && interval_ms < MOUSE_BOUNCE_DELAY_MS
        {
            record.dismiss_next = true;
            info!(
                "MOUSE {:<10} interval={:>20.2}ms, dismissed for bounce detected (delay: {}ms).",
                type_name, interval_ms, MOUSE_BOUNCE_DELAY_MS
            );
            return true;
        }

        info!(
            "MOUSE {:<10} interval={:>20.2}ms, passed.",
            type_name, interval_ms
        );

        record.timestamp = timestamp;
        record.event_type = event_type;
        return false;
    }

    // 其他非键盘事件（Moved、ScrollWheel 等）：只记录日志，始终放行
    if event_type != KEY_DOWN && event_type != KEY_UP && event_type != FLAGS_CHANGED {
        let location = event.location();
        let type_name = mouse_event_name(event_type);
        info!(
            "MOUSE {} at ({:.1}, {:.1})",
            type_name, location.x, location.y
        );
        return false;
    }

    let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as usize;
    let keyboard_type = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYBOARD_TYPE);

    // 每个按键事件都输出日志
    let evtype = match event_type {
        KEY_DOWN => "DOWN",
        KEY_UP => "UP  ",
        _ => "FLAG",
    };
    let name = if keycode < KEYCODE_NAMES.len() {
        KEYCODE_NAMES[keycode]
    } else {
        "?"
    };

    // // 0. 未启用过滤 → 放行所有事件，只监听不拦截
    // if !config.enabled {
    //     info!(
    //         "{} {:<8} interval={:>8.1}ms @ kb: {}",
    //         type_str, name, 0.0, keyboard_type
    //     );
    //     return false;
    // }

    // 1. 跳过指定 keyboard_type 的事件
    if config.skip_keyboard_types.contains(&keyboard_type) {
        trace!(
            "keycode={} pass: keyboard_type={} in skip list",
            keycode, keyboard_type
        );
        return false;
    }

    // 2. 键码越界（macOS 键码范围 0-145）或该键延迟为 0（不拦截）→ 放行
    if keycode >= 146 || config.key_delays[keycode] == 0 {
        trace!("keycode={} pass: out of range or delay=0", keycode);
        return false;
    }

    // 获取或创建该键盘设备的状态
    let ks = state.entry(keyboard_type).or_insert_with(KeyMark::default);
    let record = &mut ks.records[keycode];

    // 计算当前键与上一次事件的时间间隔（毫秒）
    let interval_ms = (timestamp - record.timestamp) * 1000.0;

    if !config.enabled {
        // 即使不过滤也要更新状态，保证 interval 计算正确
        record.timestamp = timestamp;
        if event_type == KEY_DOWN || event_type == KEY_UP {
            record.event_type = event_type;
        }
        info!("{} {:<10} interval={:>20.2}ms", evtype, name, interval_ms);
        return false;
    }

    // 4. 只丢弃与被拦截 KeyDown 配对的 KeyUp。
    // KeyUp 未到达时，新的 KeyDown 表示一次新的按键序列，必须放行并清除残留标记。
    if record.dismiss_next && event_type == KEY_DOWN {
        record.dismiss_next = false;
        record.event_type = KEY_DOWN;
    }
    if record.dismiss_next {
        record.dismiss_next = false;
        if config.use_dropped_timestamp {
            record.timestamp = timestamp;
        }
        info!(
            "{} {:<10} interval={:>20.2}ms, dismissed for paired down/up.",
            evtype, name, interval_ms
        );
        return true;
    }

    // 5. 抖动检测核心逻辑
    if record.should_check(event_type) {
        let delay = config.key_delays[keycode] as f64;
        if interval_ms < delay {
            record.dismiss_next = true;
            info!(
                "{} {:<10} interval={:>20.2}ms, dismissed for dounce detected (delay: {}ms).",
                evtype, name, interval_ms, delay
            );
            return true;
        }
    }
    info!(
        "{} {:<10} interval={:>20.2}ms, passed.",
        evtype, name, interval_ms
    );

    // 6. 更新该键的状态，供下一次事件判断使用
    // 注意：FlagsChanged 事件（修饰键/输入法状态变化）不应覆盖 event_type，
    // 否则会破坏后续的 KeyDown-after-KeyUp 抖动检测。
    record.timestamp = timestamp;
    if event_type == KEY_DOWN || event_type == KEY_UP {
        record.event_type = event_type;
    }

    false
}

fn event_timestamp() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

    fn key_event(keycode: u16, key_down: bool) -> CGEvent {
        let source = CGEventSource::new(CGEventSourceStateID::Private).expect("test event source");
        CGEvent::new_keyboard_event(source, keycode, key_down).expect("test keyboard event")
    }

    fn filter_with_delay(delay_ms: u32) -> FilterConfig {
        let mut delays = [0; 146];
        delays[0] = delay_ms;
        FilterConfig::new(delays, true, true, Vec::new())
    }

    #[test]
    fn passes_down_then_up_then_applies_delay() {
        let config = filter_with_delay(60_000);
        let mut state = HashMap::new();
        let mut mouse_state = MouseState::default();

        assert!(!should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, true)
        ));
        assert!(!should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, false)
        ));
        assert!(should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, true)
        ));
    }

    #[test]
    fn missing_keyup_does_not_drop_next_down() {
        let config = filter_with_delay(60_000);
        let mut state = HashMap::new();
        let mut mouse_state = MouseState::default();

        assert!(!should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, true)
        ));
        assert!(!should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, false)
        ));
        assert!(should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, true)
        ));
        assert!(!should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, true)
        ));
    }

    #[test]
    fn dropped_down_still_drops_paired_keyup() {
        let config = filter_with_delay(60_000);
        let mut state = HashMap::new();
        let mut mouse_state = MouseState::default();

        should_drop(&config, &mut state, &mut mouse_state, &key_event(0, false));
        assert!(should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, true)
        ));
        assert!(should_drop(
            &config,
            &mut state,
            &mut mouse_state,
            &key_event(0, false)
        ));
    }
}
