# Dotfiles

Configuration files for macOS, managed with [Jujutsu](https://martinvonz.github.io/jj/). The bash setup is portable and shared with a Linux dev container.

## Software

### Terminal & Shell

- Rex — terminal emulator, which pi sessions and dnd goblins run in (`config/rex/init.lua`; the app's own settings and themes in `config/rex/settings.json`, synced with `scripts/rex-settings save|apply`)
- Bash — shell (readline settings in `inputrc`)
- [Berkeley Mono](https://berkeleygraphics.com/typefaces/berkeley-mono/) — font for Neovide

### Window Management

- [AeroSpace](https://nikitabobko.github.io/AeroSpace/) — tiling window manager
- [JankyBorders](https://github.com/FelixKratz/JankyBorders) — highlights the focused window (started from AeroSpace's `after-startup-command`)
- [Karabiner-Elements](https://karabiner-elements.pqrs.org/) — keyboard customization

### Version Control

- [Jujutsu (jj)](https://martinvonz.github.io/jj/) — primary VCS
- [jjui](https://github.com/idursun/jjui) — TUI for jj
- Git — secondary VCS, SSH commit signing via `gpg.format = ssh`
- [Difftastic](https://difftastic.wilfred.me/) — structural diff tool

### Editor

- [Neovim](https://neovim.io/) — primary editor (single `init.lua`, uses built-in `vim.pack`)
- [Neovide](https://neovide.dev/) — Neovim GUI

### CLI Tools

- [Homebrew](https://brew.sh/) — package manager
- [container](https://github.com/apple/container) — Apple's Linux container CLI
- [ripgrep](https://github.com/BurntSushi/ripgrep) — fast search
- [bat](https://github.com/sharkdp/bat) — cat replacement
- [eza](https://eza.rocks/) — ls replacement
- [autojump](https://github.com/wting/autojump) — directory navigation

### Languages & Runtimes

- [Rust](https://www.rust-lang.org/) (via cargo)
- [Node.js](https://nodejs.org/) (via [nvm](https://github.com/nvm-sh/nvm))
- [Bun](https://bun.sh/)
- [Ruby](https://www.ruby-lang.org/) (via Homebrew)

### Apps

- [Raycast](https://www.raycast.com/) — launcher
- [pi](https://github.com/earendil-works/pi) — AI coding agent (`config/pi/agent`)

## Plugins

Local Neovim plugins, pi extensions and the dnd daemon live in `plugins/`. `plugins/CLAUDE.md`
covers their shared rules and how to test them.

- `jumanji.nvim` — jj UI for Neovim: log views, file contents and diffs at a revision,
  annotate, a picker and the `:J` command
- `dnd` — daemon that runs pi sessions as Orcs and goblins in Rex, routes messages between
  them and gives each goblin its own jj workspace (a launchd agent,
  `config/launchd/xyz.whereistejas.dnd.plist`)
- `pi-dnd` — pi extension that makes a session a dnd actor and adds the `dnd` tool and `/dnd`
- `pi-kill-clipboard` — copies text deleted in pi's editor (ctrl+w, ctrl+k, ctrl+u, alt+d)
  to the system clipboard
- `pi-mention` — `@` completion for jj bookmarks and commits, Neovim LSP symbols and dnd actors
- `pi-minimal-footer` — one-line pi footer: repo, jj change, session, statuses and tokens
- `pi-window-title` — sets the terminal title to a short summary of the pi session

## Neovim Dependencies

The Neovim config expects these external tools to be installed:

### LSP Servers

| Language | Server | Install |
|---|---|---|
| Lua | `lua-language-server` | `brew install lua-language-server` |
| TypeScript/JavaScript | `typescript-language-server` | `npm install -g typescript-language-server typescript` |
| ESLint | `vscode-eslint-language-server` | `npm install -g vscode-langservers-extracted` |
| Python (lint/format) | `ruff` | `brew install ruff` |
| Python (types) | `ty` | `pip install ty` |
| Ruby | `ruby-lsp` | `gem install ruby-lsp` |
| OCaml | `ocamllsp` | `opam install ocaml-lsp-server` |
| Bash | `bash-language-server` | `bun install -g bash-language-server` |
| Markdown | `marksman` | `brew install marksman` |
| Rust | `rust-analyzer` | `rustup component add rust-analyzer` |
| Zig | `zls` | `brew install zls` |
| Avro | `avro-lsp` | on `PATH` (`config/nvim/lsp/avro_ls.lua`) |

### External Tools

- `rg` — backs the live grep pickers (`?`, `<space>w`)
- `mmdc` (optional) — renders mermaid fences (`npm install -g @mermaid-js/mermaid-cli`)

### Neovim Plugins

Managed via `vim.pack` (Neovim's built-in package manager):

- snacks.nvim (pickers, explorer, images)
- nvim-treesitter, nvim-treesitter-textobjects
- nvim-lspconfig (completion via Neovim's built-in LSP client)
- mini.diff, gitsigns.nvim (inline line blame only)
- render-markdown.nvim
- trouble.nvim, edgy.nvim (symbols and files sidebar)
- vim-surround, vim-fetch, goyo.vim, which-key.nvim
- catppuccin

jumanji.nvim, the jj UI, loads from `plugins/` instead.
