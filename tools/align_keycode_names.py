#!/usr/bin/env python3
"""对齐 src/config.rs 中 KEYCODE_NAMES 数组的网格格式。

每列按最宽元素对齐，注释行中的索引号右对齐到对应列上方。
"""

import re
import sys
from pathlib import Path


def main():
    repo = Path(__file__).resolve().parent.parent
    config_path = repo / "src" / "config.rs"
    content = config_path.read_text()

    match = re.search(r"pub static KEYCODE_NAMES.*?= \[(.*?)\];", content, re.DOTALL)
    if not match:
        print("ERROR: 找不到 KEYCODE_NAMES", file=sys.stderr)
        sys.exit(1)

    array_content = match.group(1)

    # 解析每行数据，提取字符串字面量
    rows = []
    current_row = []
    for line in array_content.split("\n"):
        stripped = line.strip()
        if stripped.startswith("//") or not stripped:
            continue
        literals = re.findall(r'"[^"]*"', stripped)
        if literals:
            current_row.extend(literals)
            # 每行 10 个元素，最后一行 6 个
            if len(current_row) >= 10 or (len(rows) == 14 and len(current_row) >= 6):
                rows.append(current_row)
                current_row = []

    # 计算每列最大宽度
    num_cols = max(len(r) for r in rows)
    col_widths = [0] * num_cols
    for row in rows:
        for i, val in enumerate(row):
            col_widths[i] = max(col_widths[i], len(val))

    # 每行起始键码
    start_indices = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140]

    # 生成对齐后的内容
    lines = []
    for row_idx, row in enumerate(rows):
        start = start_indices[row_idx]

        # 注释行：索引号右对齐到列宽
        comment_parts = []
        for col in range(len(row)):
            idx = start + col
            comment_parts.append(f"{idx:>{col_widths[col]}}")
        lines.append("    //  " + "  ".join(comment_parts))

        # 数据行：值左对齐到列宽
        data_parts = []
        for col, val in enumerate(row):
            data_parts.append(f"{val:>{col_widths[col]}}")
        lines.append("        " + ", ".join(data_parts) + ",")

    new_array = "\n".join(lines)
    new_content = (
        content[: match.start(1)] + "\n" + new_array + "\n" + content[match.end(1) :]
    )
    config_path.write_text(new_content)
    print(f"已对齐 {config_path}")


if __name__ == "__main__":
    main()
