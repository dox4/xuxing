use core_graphics::event::{CGEvent, CGEventFlags, EventField};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::{info, trace};

use crate::config::KEYCODE_NAMES;

// ============================================================
// macOS 键盘类型常量
//
// macOS 为每个键盘设备分配一个 keyboard_type 值，
// 可以通过 CGEvent 的 KEYBOARD_EVENT_KEYBOARD_TYPE 字段读取。
//
//   58 / 59  — MacBook 内置键盘（不同型号可能用 58 或 59）
//   93       — 软件模拟的虚拟键盘（如 Karabiner、BetterTouchTool 等工具生成的事件）
//   其他值   — 外接 USB/蓝牙键盘
// ============================================================
const SYNTHETIC_KB_ID: i64 = 93;
const INTERNAL_KB_LOW: i64 = 58;
const INTERNAL_KB_HIGH: i64 = 59;

// CGEventType 的原始数值。
// core_graphics crate 的 CGEventType 没有实现 PartialEq，
// 所以直接用 i64 比较。
//   10 = KeyDown（按键按下）
//   11 = KeyUp  （按键松开）
const KEY_DOWN: i64 = 10;
const KEY_UP: i64 = 11;

/// 按键防抖过滤器。
///
/// 核心思路（来自 Unshaky）：
/// 为每个按键独立维护状态。当检测到一次 KeyDown 距离上一次 KeyUp 的时间
/// 小于配置的延迟阈值时，判定为"抖动"，丢弃该 KeyDown 以及紧随其后的 KeyUp。
///
/// macOS 的虚拟键码（keycode）范围是 0-145，所以用长度为 146 的数组做 O(1) 查找。
/// 常见键码示例：A=0, S=1, Space=49, Return=36, Delete=51。
pub struct Filter {
    /// 是否启用防抖过滤。false 时只监听不拦截。
    enabled: bool,
    /// 每个键的防抖延迟（毫秒），0 表示不拦截该键
    key_delays: [u32; 146],
    /// 是否忽略外接键盘的事件
    ignore_external: bool,
    /// 是否忽略内置键盘的事件
    ignore_internal: bool,
    /// 是否启用 Cmd+Space 快捷键的防误杀机制
    workaround_cmd_space: bool,
    /// 激进模式：丢弃抖动事件的配对 KeyUp 时也更新时间戳，
    /// 使后续事件更容易被继续判定为抖动，形成链式拦截。
    /// 非激进模式下只丢弃当前这一对（KeyDown + KeyUp），
    /// 后续事件仍与最初正常 KeyUp 的时间戳比较。
    aggressive_mode: bool,

    // ---- 每个按键独立的状态（Unshaky 风格） ----
    /// 每个键上一次事件的时间戳（秒，f64）
    last_timestamps: [f64; 146],
    /// 每个键上一次事件的类型（KEY_DOWN 或 KEY_UP）
    last_event_types: [i64; 146],
    /// 标记：下一个事件（KeyUp）需要被丢弃
    /// 当 KeyDown 被判定为抖动并丢弃后，紧随的 KeyUp 也应该丢弃，
    /// 否则应用会看到一个没有对应 KeyDown 的 KeyUp，可能导致状态错乱。
    dismiss_next: [bool; 146],

    // ---- Cmd+Space 快捷键的特殊处理 ----
    /// 是否允许 Cmd+Space 通过（用于防止误杀正常的快捷键操作）
    cmd_space_allowance: bool,
    /// 上一次 Space 键事件时的修饰键状态
    last_flags_for_space: CGEventFlags,

    // ---- 全局事件日志 ----
    /// 上一个事件的时间戳（任意键），用于计算事件间隔
    last_event_timestamp: f64,
}

impl Filter {
    pub fn new(
        key_delays: [u32; 146],
        enabled: bool,
        ignore_external: bool,
        ignore_internal: bool,
        workaround_cmd_space: bool,
        aggressive_mode: bool,
    ) -> Self {
        Filter {
            key_delays,
            enabled,
            ignore_external,
            ignore_internal,
            workaround_cmd_space,
            aggressive_mode,
            last_timestamps: [0.0; 146],
            last_event_types: [0; 146],
            dismiss_next: [false; 146],
            cmd_space_allowance: true,
            last_flags_for_space: CGEventFlags::empty(),
            last_event_timestamp: 0.0,
        }
    }

    pub fn update_config(
        &mut self,
        key_delays: [u32; 146],
        enabled: bool,
        ignore_external: bool,
        ignore_internal: bool,
        workaround_cmd_space: bool,
        aggressive_mode: bool,
    ) {
        self.key_delays = key_delays;
        self.enabled = enabled;
        self.ignore_external = ignore_external;
        self.ignore_internal = ignore_internal;
        self.workaround_cmd_space = workaround_cmd_space;
        self.aggressive_mode = aggressive_mode;
    }

    /// 判断一个键盘事件是否应该被丢弃。
    ///
    /// 返回 `true` 表示该事件是抖动，应该丢弃（应用不会收到该事件）。
    /// 返回 `false` 表示正常事件，放行。
    ///
    /// 判断流程（翻译自 Unshaky 的 ShakyPressPreventer.m）：
    ///
    /// 0. 未启用过滤 → 放行（只监听不拦截）
    /// 1. 键码越界或延迟为 0 → 放行
    /// 2. 键盘类型过滤（忽略外接/内置键盘）→ 放行
    /// 3. 跳过虚拟键盘事件 → 放行
    /// 4. 如果该键被标记为"丢弃下一个事件" → 丢弃（这是上一次被判定为抖动的 KeyDown 对应的 KeyUp）
    /// 5. 抖动检测核心：KeyDown 紧跟在 KeyUp 之后，且间隔 < 配置的延迟 → 丢弃
    /// 6. Cmd+Space 特殊处理：首次按下时设置允许标记
    /// 7. 更新该键的状态（时间戳、事件类型）
    ///
    /// 关于 Cmd+Space 的特殊处理：
    /// 用户快速按 Cmd+Space 切换输入法时，Space 键可能产生类似抖动的 KeyUp→KeyDown 序列。
    /// 如果直接丢弃，会导致输入法切换失败。workaround_cmd_space 选项允许
    /// 第一次 Cmd+Space 组合键通过，避免误杀。
    pub fn should_drop(&mut self, event: &CGEvent) -> bool {
        // CGEvent 是 macOS 封装键盘/鼠标事件的底层结构体。
        // 通过 get_integer_value_field 可以读取事件的各个属性。
        let event_type = event.get_type() as i64;
        let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as usize;
        // flags 表示当前按下的修饰键（Cmd/Shift/Option/Ctrl 等）
        let flags = event.get_flags();
        let keyboard_type = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYBOARD_TYPE);
        let timestamp = event_timestamp();

        // 计算与上一个事件的时间间隔（毫秒）
        let interval_ms = if self.last_event_timestamp > 0.0 {
            (timestamp - self.last_event_timestamp) * 1000.0
        } else {
            0.0
        };
        self.last_event_timestamp = timestamp;

        // 每个按键事件都输出日志，包含事件类型、按键名称、与前一个事件的间隔
        let type_str = match event_type {
            KEY_DOWN => "DOWN",
            KEY_UP => "UP  ",
            _ => "FLAG",
        };
        let name = if keycode < KEYCODE_NAMES.len() {
            KEYCODE_NAMES[keycode]
        } else {
            "?"
        };
        info!(
            "{} {:<8} interval={:>8.1}ms",
            type_str, name, interval_ms
        );

        // 0. 未启用过滤 → 放行所有事件，只监听不拦截
        if !self.enabled {
            trace!("keycode={} pass: filter disabled", keycode);
            return false;
        }

        // 1. 键码越界（macOS 键码范围 0-145）或该键延迟为 0（不拦截）→ 放行
        if keycode >= 146 || self.key_delays[keycode] == 0 {
            trace!("keycode={} pass: out of range or delay=0", keycode);
            return false;
        }

        // 2. 键盘类型过滤
        //    如果配置了 ignore_external_keyboard=true，则只处理内置键盘的事件
        //    如果配置了 ignore_internal_keyboard=true，则只处理外接键盘的事件
        let is_internal = keyboard_type == INTERNAL_KB_LOW || keyboard_type == INTERNAL_KB_HIGH;
        if self.ignore_external && !is_internal {
            trace!("keycode={} pass: external keyboard ignored", keycode);
            return false;
        }
        if self.ignore_internal && is_internal {
            trace!("keycode={} pass: internal keyboard ignored", keycode);
            return false;
        }

        // 3. 跳过虚拟键盘事件
        //    像 Karabiner 这类工具会生成 keyboard_type=93 的合成事件，
        //    这些不是真实的物理按键，不应该被防抖拦截。
        if keyboard_type == SYNTHETIC_KB_ID {
            trace!("keycode={} pass: synthetic keyboard", keycode);
            return false;
        }

        // 4. 丢弃被标记的下一个事件
        //    当上一次 KeyDown 被判定为抖动并丢弃后，紧随的 KeyUp 也必须丢弃。
        //    否则应用会收到一个"凭空"的 KeyUp（没有对应的 KeyDown），
        //    可能导致按键状态卡住（比如一直认为某个键被按住）。
        if self.dismiss_next[keycode] {
            self.dismiss_next[keycode] = false;
            if self.aggressive_mode {
                // 激进模式：更新时间戳，让后续的抖动检测基于这个被丢弃的事件时间
                self.last_timestamps[keycode] = timestamp;
            }
            trace!("keycode={} drop: paired key-up of dismissed key-down", keycode);
            return true;
        }

        // 5. 抖动检测核心逻辑
        //    条件：当前是 KeyDown，上一次是 KeyUp，且有时间记录
        if event_type == KEY_DOWN
            && self.last_event_types[keycode] == KEY_UP
            && self.last_timestamps[keycode] != 0.0
        {
            // 计算距离上一次 KeyUp 过去了多少毫秒
            let ms_elapsed = (timestamp - self.last_timestamps[keycode]) * 1000.0;

            // 如果间隔小于配置的延迟阈值 → 判定为抖动
            if ms_elapsed > 0.0 && ms_elapsed < self.key_delays[keycode] as f64 {
                // Cmd+Space 快捷键防误杀
                // keycode=49 是空格键。如果用户按着 Cmd（flags 非空）且启用了 workaround，
                // 并且这是第一次 Cmd+Space 组合，则放行一次。
                if keycode == 49
                    && !self.last_flags_for_space.is_empty()
                    && !flags.is_empty()
                    && self.workaround_cmd_space
                    && self.cmd_space_allowance
                {
                    self.cmd_space_allowance = false;
                    // 放行该事件，但更新状态
                    self.last_timestamps[keycode] = timestamp;
                    self.last_event_types[keycode] = event_type;
                    if keycode == 49 {
                        self.last_flags_for_space = flags;
                    }
                    return false;
                }

                // 确认是抖动：标记下一个事件（KeyUp）需要丢弃，然后丢弃当前 KeyDown
                self.dismiss_next[keycode] = true;
                trace!(
                    "keycode={} drop: bounce detected (elapsed={:.1}ms < delay={}ms)",
                    keycode,
                    ms_elapsed,
                    self.key_delays[keycode]
                );
                return true;
            }

            // 如果间隔已经超过延迟阈值，说明是正常按键。
            // 重置 Cmd+Space 的允许标记，下次 Cmd+Space 又可以放行一次。
            if keycode == 49
                && !self.last_flags_for_space.is_empty()
                && !flags.is_empty()
                && ms_elapsed >= self.key_delays[keycode] as f64
            {
                self.cmd_space_allowance = true;
            }
        }

        // 6. 首次按下 Cmd+Space → 设置允许标记
        //    这是程序启动后第一次遇到 Cmd+Space，初始化允许状态。
        if keycode == 49
            && !flags.is_empty()
            && self.last_timestamps[keycode] == 0.0
        {
            self.cmd_space_allowance = true;
        }

        // 7. 更新该键的状态，供下一次事件判断使用
        self.last_timestamps[keycode] = timestamp;
        self.last_event_types[keycode] = event_type;
        if keycode == 49 {
            self.last_flags_for_space = flags;
        }

        false
    }
}

fn event_timestamp() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
