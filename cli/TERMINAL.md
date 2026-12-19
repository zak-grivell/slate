# Slate in the terminal

Run these commands inside a vault or pass a path. The Nix package provides
`slate` and `slate-cli`. For a Cargo build use `cargo run -p slate-cli --`
in place of `slate`.

```sh
slate preview --tui
slate preview --tui ./note.typ --theme dark
slate cards --group esd --limit 20 --speed 2
slate cards ./note.typ --mode all --group '*' --source=false
```

The original `slate preview` without `--tui` still serves the web UI.
A directory opens its `vault.typ` or the first Typst file. Set `SLATE_VAULT`
for a default directory when the current directory has no vault. Use an
absolute path to open another directory. The file picker and card scanner
include linked subject folders at the vault root if they contain `vault.typ`.

## Reading

| Key | Action |
| --- | --- |
| j / k, down / up | Scroll |
| Space / Page Down, Page Up | Page forward or back |
| g / G | First or last page |
| Tab / Shift+Tab, Enter | Select a link and open a local note |
| b / Backspace | Previous note |
| f or / | Find a note by filename, then use arrows and Enter |
| R | Recompile, including changes in imported files |
| r | Review this vault, then return to the note |
| q | Quit the current view |

Saving the active note or root vault refreshes the preview automatically.

## Cards

Space or Enter flips a card. After revealing the answer, grade with
**←** for Got it, **↑** for Medium, or **→** for Again. The number keys
1, 2 and 3 follow that same order. Use j and k for long answers. Press q
to leave without grading the current card.

The review uses saved preferences unless overridden. Flags last one session.
The speed multiplier affects the next interval written for a grade.
Changing speed here leaves the rest of the schedule alone.

| Flag | Values |
| --- | --- |
| `--mode` | `spaced`, `all`, `missed` |
| `--group` | A tag, or `'*'` for all groups |
| `--speed` | `0.25`, `0.5`, `1`, `2`, `4` |
| `--limit` | Maximum number of cards after shuffling |
| `--source` / `--source=false` | Show or hide the source path |

Set `SLATE_REVIEW_DIR` to the directory containing the web service's
`reviews.sqlite3` to share grades. Otherwise the default is
`$XDG_DATA_HOME/slate` or `~/.local/share/slate`.

## Display

Use Kitty for scaled headings and graphical equations. Both views read the
vault's Base16 colours. Override with `--theme dark` or `--theme light`.
Use `--graphics kitty` to force image output in a compatible terminal,
`--plain-headings` to disable text scaling, or `--graphics none` for
text with image placeholders. Slate lays out semantic Typst HTML as
Markdown-style text. Page geometry and print-only content may differ.
