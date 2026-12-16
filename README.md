# piqado

Native Rust TUI + MCP 2.0 (`2026-07-28`) server and local daemon for non-blocking Q&A across split-screen and remote sessions.

## Install

```bash
# macOS (Homebrew)
brew install outputty/tap/piqado

# Linux / macOS
curl -fsSL https://github.com/outputty/piqado/releases/latest/download/piqado-installer.sh | sh

# Windows (PowerShell)
irm https://github.com/outputty/piqado/releases/latest/download/piqado-installer.ps1 | iex
```

## Usage

```bash
# Start the split-screen TUI (auto-starts the local daemon)
piqado

# Check daemon status
piqado status

# Connect via Streamable HTTP (MCP 2.0)
pi mcp add piqado --url http://127.0.0.1:4190/mcp --protocol 2026-07-28

# Or run the MCP stdio shim
piqado mcp --workspace /path/to/repo
```
