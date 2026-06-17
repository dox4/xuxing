use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// macOS 虚拟键码的总数（0-145，共 146 个）。
/// 每个物理按键在 macOS 中都有一个固定的虚拟键码（keycode），
/// 例如 A=0, S=1, D=2, Space=49, Return=36。
pub const N_VIRTUAL_KEY: usize = 146;

/// 配置文件结构，对应 `~/.xuxing/config.toml`。
///
/// 所有字段都有 `#[serde(default)]`，意味着 TOML 中缺少某个字段时
/// 会使用该类型的默认值。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// 每个键的防抖延迟（毫秒）。
    /// key 使用按键名称，如 `"A"`、`"Space"`、`"Return"`。
    /// 特殊键名 `"ALL"` 设置所有键的默认延迟，可被具体键覆盖。
    /// 未配置的键默认为 0（不拦截）。
    ///
    /// TOML 示例：
    /// ```toml
    /// [delays]
    /// ALL = 100
    /// A = 80
    /// Space = 120
    /// ```
    /// → 所有键默认 100ms，A 键 80ms，空格键 120ms
    #[serde(default)]
    pub delays: HashMap<String, u32>,
    /// 行为选项
    #[serde(default)]
    pub options: Options,
}

/// 行为选项，对应 TOML 的 `[options]` section。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Options {
    /// 是否启用防抖过滤。
    /// 默认为 false，此时程序只监听事件但不拦截任何按键。
    /// 设为 true 后才真正丢弃抖动事件。
    #[serde(default)]
    pub enabled: bool,
    /// 丢弃抖动事件的配对 KeyUp 时也更新时间戳，
    /// 使后续事件更容易被继续判定为抖动，形成链式拦截。
    #[serde(default)]
    pub use_dropped_timestamp: bool,
    /// 跳过指定 keyboard_type 的事件，不进行防抖过滤。
    ///
    /// macOS 为每个键盘设备分配一个 keyboard_type 值，但这个值
    /// **不能精确区分不同键盘**（同一型号可能在不同机器上返回不同值，
    /// 同一键盘重新插拔后也可能变化）。此选项仅用于粗略过滤。
    ///
    /// TOML 示例：
    /// ```toml
    /// skip_keyboard_types = [40, 91]
    /// ```
    #[serde(default)]
    pub skip_keyboard_types: Vec<i64>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            enabled: false,
            use_dropped_timestamp: false,
            skip_keyboard_types: Vec::new(),
        }
    }
}

impl Config {
    /// 加载配置文件。如果文件不存在，自动创建目录并写入默认配置。
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        if path.exists() {
            let data = fs::read_to_string(path)?;
            let config: Config = toml::from_str(&data)?;
            Ok(config)
        } else {
            let config = Config::default();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let toml_str = toml::to_string_pretty(&config)?;
            fs::write(path, toml_str)?;
            Ok(config)
        }
    }

    /// 将配置中的按键名称转换为固定长度的键码数组，
    /// 方便 Filter 以 O(1) 时间复杂度查询每个键的延迟。
    /// `"ALL"` 设置所有键的默认值，具体键可覆盖。
    /// 未在配置中出现的键延迟为 0（不拦截）。
    pub fn to_key_delays(&self) -> [u32; N_VIRTUAL_KEY] {
        let mut delays = [0u32; N_VIRTUAL_KEY];

        // 先处理 "ALL"，设置所有键的默认延迟
        if let Some(&all_delay) = self.delays.get("ALL") {
            for d in delays.iter_mut() {
                *d = all_delay;
            }
        }

        // 再处理具体键，覆盖 "ALL" 的默认值
        for (key_str, &delay) in &self.delays {
            if key_str == "ALL" {
                continue;
            }
            if let Some(keycode) = key_name_to_keycode(key_str) {
                delays[keycode] = delay;
            }
        }
        delays
    }
}

/// 将按键名称（如 "A"、"Space"、"Return"）转换为 macOS 虚拟键码。
/// 返回 None 表示无法识别的名称。
fn key_name_to_keycode(name: &str) -> Option<usize> {
    let code = match name {
        // 字母键
        "A" => 0,
        "S" => 1,
        "D" => 2,
        "F" => 3,
        "H" => 4,
        "G" => 5,
        "Z" => 6,
        "X" => 7,
        "C" => 8,
        "V" => 9,
        "B" => 11,
        "Q" => 12,
        "W" => 13,
        "E" => 14,
        "R" => 15,
        "Y" => 16,
        "T" => 17,
        "O" => 31,
        "U" => 32,
        "I" => 34,
        "P" => 35,
        "L" => 37,
        "J" => 38,
        "K" => 40,
        "N" => 45,
        "M" => 46,

        // 数字键（主键盘区）
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "5" => 23,
        "6" => 22,
        "7" => 26,
        "8" => 28,
        "9" => 25,
        "0" => 29,

        // 符号键
        "§" => 10,
        "-" | "Minus" => 27,
        "=" | "Equal" => 24,
        "[" | "LeftBracket" => 33,
        "]" | "RightBracket" => 30,
        "\\" | "Backslash" => 42,
        ";" | "Semicolon" => 41,
        "'" | "Quote" => 39,
        "," | "Comma" => 43,
        "." | "Period" => 47,
        "/" | "Slash" => 44,
        "`" | "Backtick" => 50,

        // 功能键
        "Escape" | "Esc" => 53,
        "Tab" => 48,
        "Space" => 49,
        "Return" | "Enter" => 36,
        "Delete" | "Backspace" => 51,
        "ForwardDelete" | "DeleteForward" => 117,
        "Home" => 115,
        "End" => 119,
        "PageUp" => 116,
        "PageDown" => 121,
        "LeftArrow" | "Left" => 123,
        "RightArrow" | "Right" => 124,
        "DownArrow" | "Down" => 125,
        "UpArrow" | "Up" => 126,

        // 修饰键
        "CapsLock" => 57,
        "Shift" | "LeftShift" => 56,
        "RightShift" => 60,
        "Control" | "Ctrl" | "LeftControl" => 59,
        "RightControl" => 62,
        "Option" | "Alt" | "LeftOption" | "LeftAlt" => 58,
        "RightOption" | "RightAlt" => 61,
        "Command" | "Cmd" | "LeftCommand" => 55,
        "RightCommand" => 54,
        "Fn" | "Function" => 63,

        // 小键盘
        "Keypad0" => 82,
        "Keypad1" => 83,
        "Keypad2" => 84,
        "Keypad3" => 85,
        "Keypad4" => 86,
        "Keypad5" => 87,
        "Keypad6" => 88,
        "Keypad7" => 89,
        "Keypad8" => 91,
        "Keypad9" => 92,
        "KeypadClear" => 71,
        "KeypadEquals" => 81,
        "KeypadDivide" => 75,
        "KeypadMultiply" => 67,
        "KeypadMinus" => 78,
        "KeypadPlus" => 69,
        "KeypadEnter" => 76,
        "KeypadPeriod" | "KeypadDot" => 65,

        // F1-F12
        "F1" => 122,
        "F2" => 120,
        "F3" => 99,
        "F4" => 118,
        "F5" => 96,
        "F6" => 97,
        "F7" => 98,
        "F8" => 100,
        "F9" => 101,
        "F10" => 109,
        "F11" => 103,
        "F12" => 111,

        _ => return None,
    };
    Some(code)
}

impl Default for Config {
    fn default() -> Self {
        let mut delays = HashMap::new();
        delays.insert("ALL".to_string(), 20);
        Config {
            delays,
            options: Options::default(),
        }
    }
}

/// 键码 → 按键名称的静态映射表，O(1) 查找。
/// 每行注释标注该行起始键码，未列出的键码显示为 `?`。
#[rustfmt::skip]
pub static KEYCODE_NAMES: [&str; N_VIRTUAL_KEY] = [
    //             0              1            2      3           4       5          6           7         8        9
                 "A",           "S",         "D",   "F",        "H",    "G",       "Z",        "X",      "C",     "V",
    //            10             11           12     13          14      15         16          17        18       19
                 "§",           "B",         "Q",   "W",        "E",    "R",       "Y",        "T",      "1",     "2",
    //            20             21           22     23          24      25         26          27        28       29
                 "3",           "4",         "6",   "5",        "=",    "9",       "7",        "-",      "8",     "0",
    //            30             31           32     33          34      35         36          37        38       39
                 "]",           "O",         "U",   "[",        "I",    "P",  "Return",        "L",      "J",     "'",
    //            40             41           42     43          44      45         46          47        48       49
                 "K",           ";",        "\\",   ",",        "/",    "N",       "M",        ".",    "Tab", "Space",
    //            50             51           52     53          54      55         56          57        58       59
                 "`",      "Delete",         "?", "Esc", "RightCmd",  "Cmd",   "Shift", "CapsLock", "Option",  "Ctrl",
    //            60             61           62     63          64      65         66          67        68       69
        "RightShift", "RightOption", "RightCtrl",  "Fn",        "?",  "Kp.",       "?",      "Kp*",      "?",   "Kp+",
    //            70             71           72     73          74      75         76          77        78       79
                 "?",     "KpClear",         "?",   "?",        "?",  "Kp/", "KpEnter",        "?",    "Kp-",     "?",
    //            80             81           82     83          84      85         86          87        88       89
                 "?",         "Kp=",       "Kp0", "Kp1",      "Kp2",  "Kp3",     "Kp4",      "Kp5",    "Kp6",   "Kp7",
    //            90             91           92     93          94      95         96          97        98       99
                 "?",         "Kp8",       "Kp9",   "?",        "?",    "?",      "F5",       "F6",     "F7",    "F3",
    //           100            101          102    103         104     105        106         107       108      109
                "F8",          "F9",         "?", "F11",        "?",    "?",       "?",        "?",      "?",   "F10",
    //           110            111          112    113         114     115        116         117       118      119
                 "?",         "F12",         "?",   "?",        "?", "Home",  "PageUp",   "FwdDel",     "F4",   "End",
    //           120            121          122    123         124     125        126         127       128      129
                "F2",    "PageDown",        "F1",   "←",        "→",    "↓",       "↑",        "?",      "?",     "?",
    //           130            131          132    133         134     135        136         137       138      139
                 "?",           "?",         "?",   "?",        "?",    "?",       "?",        "?",      "?",     "?",
    //           140            141          142    143         144     145
                 "?",           "?",         "?",   "?",        "?",    "?",
];
