# tuifile

tuifile is a terminal file manager for Linux. It has two panels, like
Midnight Commander and Double Commander. The default keymap is the
keymap of Double Commander.

A second program, `tuifile-view`, shows files in a Wayland window. It
shows text, images, PDF files, archives and other file types.

The program is in development. `docs/STATUS.md` gives the current state.

## Build

Install a stable Rust toolchain. Then run this command:

    cargo build --release

The programs are in `target/release/`.

## Documents

| Document | Content |
|---|---|
| `docs/PLAN.md` | The architecture and the milestones. |
| `docs/STATUS.md` | The current milestone and the latest handoff. |
| `docs/glossary.md` | The terms of the project. |
| `AGENTS.md` | The rules for the agents that write the code. |

## License

MIT or Apache-2.0.
