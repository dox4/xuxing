.PHONY: all plist install uninstall check lint fmt clean

# 安装路径 — 默认为当前仓库的 release 构建产物
INSTALL_PATH ?= $(shell pwd)/target/release/xuxing
PLIST_SRC  := com.github.dox4.xuxing.plist.template
PLIST_OUT  := com.github.dox4.xuxing.plist
PLIST_DST  := $(HOME)/Library/LaunchAgents/com.github.dox4.xuxing.plist

# ============================================================
# 默认目标：release 构建 + 生成 plist
# ============================================================

all: release plist

release:
	cargo build --release

# ============================================================
# plist 生成与安装
# ============================================================

plist:
	@echo "Generating $(PLIST_OUT) with INSTALL_PATH=$(INSTALL_PATH)"
	sed 's|__INSTALL_PATH__|$(INSTALL_PATH)|g' $(PLIST_SRC) > $(PLIST_OUT)
	@echo "Done. Review $(PLIST_OUT) before installing."

install: all
	codesign -s - $(INSTALL_PATH)
	@mkdir -p $(HOME)/Library/LaunchAgents
	cp $(PLIST_OUT) $(PLIST_DST)
	@echo "Installed to $(PLIST_DST)"
	@echo ""
	@echo "To start the service:"
	@echo "  launchctl load $(PLIST_DST)"
	@echo ""
	@echo "To stop the service:"
	@echo "  launchctl unload $(PLIST_DST)"

uninstall:
	-launchctl unload $(PLIST_DST) 2>/dev/null || true
	rm -f $(PLIST_DST)
	@echo "Uninstalled $(PLIST_DST)"

# ============================================================
# 开发辅助
# ============================================================

check:
	cargo check

lint:
	cargo clippy

fmt:
	cargo fmt

clean:
	cargo clean
	rm -f $(PLIST_OUT)
