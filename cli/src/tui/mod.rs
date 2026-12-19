mod render;
mod screen;

use clap::{Args, ValueEnum};
use crossterm::event::KeyCode as Key;
use render::{Layout, Palette, clean};
use screen::Screen;
use slate_bridge::TypstBridge;
use slate_server::reviews;
use slate_shared::{Flashcard, Grade, ReviewMode};
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Args, Clone, Default)]
pub struct Display {
    /// Terminal palette. Auto reads the vault's Base16 theme.
    #[arg(long, value_enum, default_value = "auto")]
    theme: Theme,
    /// Image protocol. Force kitty for compatible terminals not detected automatically.
    #[arg(long, value_enum, default_value = "auto")]
    graphics: Graphics,
    /// Use regular sized Markdown headings even in Kitty.
    #[arg(long)]
    plain_headings: bool,
}

#[derive(Clone, Copy, Default, ValueEnum)]
enum Theme {
    #[default]
    Auto,
    Dark,
    Light,
}
#[derive(Clone, Copy, Default, ValueEnum)]
enum Graphics {
    #[default]
    Auto,
    Kitty,
    None,
}
#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Spaced,
    All,
    Missed,
}

#[derive(Args, Default)]
pub struct Cards {
    /// A single note, or a vault directory to scan recursively.
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Filter by tag. Use --group '*' to include every group.
    #[arg(long, short)]
    group: Option<String>,
    /// Override the saved review mode for this session.
    #[arg(long, short, value_enum)]
    mode: Option<Mode>,
    /// Frequency for new grades only. Does not reschedule existing cards.
    #[arg(long, value_parser=parse_speed, value_name="0.25|0.5|1|2|4")]
    speed: Option<u8>,
    /// Maximum cards in the shuffled session.
    #[arg(short, long)]
    limit: Option<usize>,
    /// Override the saved source-note preference.
    #[arg(long, num_args=0..=1, default_missing_value="true", require_equals=true)]
    source: Option<bool>,
    #[command(flatten)]
    display: Display,
}

fn parse_speed(s: &str) -> std::result::Result<u8, String> {
    ["0.25", "0.5", "1", "2", "4"]
        .iter()
        .position(|v| *v == s)
        .map(|i| i as u8)
        .ok_or_else(|| "choose 0.25, 0.5, 1, 2 or 4".into())
}

impl Display {
    fn layout(&self, palette: Palette) -> Layout {
        let kitty = env::var_os("KITTY_WINDOW_ID").is_some()
            || env::var("TERM").is_ok_and(|t| t == "xterm-kitty");
        let graphics = match self.graphics {
            Graphics::None => false,
            Graphics::Kitty => true,
            Graphics::Auto => {
                kitty
                    || env::var("TERM_PROGRAM")
                        .is_ok_and(|p| matches!(p.as_str(), "WezTerm" | "ghostty"))
            }
        };
        Layout {
            width: 80,
            height: 20,
            aspect: 2.,
            graphics,
            sizing: !self.plain_headings && (kitty || matches!(self.graphics, Graphics::Kitty)),
            palette,
        }
    }

    fn palette(&self, bridge: &mut TypstBridge, file: &Path) -> Palette {
        const DARK: Palette = Palette([
            0x303446, 0x292c3c, 0x414559, 0x51576d, 0x626880, 0xc6d0f5, 0xf2d5cf, 0xbabbf1,
            0xe78284, 0xef9f76, 0xe5c890, 0xa6d189, 0x81c8be, 0x8caaee, 0xca9ee6, 0xeebebe,
        ]);
        const LIGHT: Palette = Palette([
            0xeff1f5, 0xe6e9ef, 0xccd0da, 0xbcc0cc, 0x6c6f85, 0x4c4f69, 0x303446, 0x292c3c,
            0xd20f39, 0xfe640b, 0xdf8e1d, 0x40812a, 0x138780, 0x1e66f5, 0x8839ef, 0xdd7878,
        ]);
        match self.theme {
            Theme::Dark => DARK,
            Theme::Light => LIGHT,
            Theme::Auto => {
                for path in [file, Path::new("vault.typ")] {
                    if let Ok(doc) = bridge.compile(&path.to_owned())
                        && let Ok(values) = doc.metadata_query("theme")
                        && let Some(rgb) = values
                            .iter()
                            .take(16)
                            .map(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
                            .collect::<Option<Vec<_>>>()
                        && let Ok(colors) = rgb.try_into()
                    {
                        return Palette(colors);
                    }
                }
                DARK
            }
        }
    }
}

pub fn finish(result: Result<()>) {
    if let Err(err) = result {
        eprintln!("slate: {}", clean(&err.to_string()));
        std::process::exit(1);
    }
}

// The Typst resolver treats the working directory as the vault root.
fn enter(path: &Path) -> Result<Option<PathBuf>> {
    let path = if path == Path::new(".") && !Path::new("vault.typ").exists() {
        env::var_os("SLATE_VAULT")
            .map(PathBuf::from)
            .unwrap_or_else(|| path.into())
    } else {
        path.into()
    }
    .canonicalize()?;
    if path.is_dir() {
        env::set_current_dir(path)?;
        return Ok(None);
    }
    if path.extension().is_none_or(|ext| ext != "typ") {
        return Err("expected a .typ file or directory".into());
    }
    let root = path
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("vault.typ").is_file())
        .unwrap_or(path.parent().unwrap());
    env::set_current_dir(root)?;
    Ok(Some(path.strip_prefix(root)?.into()))
}

fn files(root: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        let path = entry.path();
        // A vault can collect subject directories as top-level links.
        // Only descend through a link once, never recursively.
        let subject =
            root == Path::new(".") && kind.is_symlink() && path.join("vault.typ").is_file();
        if (kind.is_dir() || subject) && entry.file_name() != "target" {
            files(&path, out)?;
        }
        if kind.is_file() && path.extension().is_some_and(|ext| ext == "typ") {
            out.push(path);
        }
    }
    Ok(())
}

fn notes() -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    files(Path::new("."), &mut paths)?;
    paths.sort();
    Ok(paths)
}

fn modified(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).ok()?.modified().ok()
}

fn local_link(file: &Path, href: &str) -> Option<PathBuf> {
    let href = href.split('#').next()?;
    if !href.ends_with(".typ") {
        return None;
    }
    let target = file.parent()?.join(href).canonicalize().ok()?;
    notes()
        .ok()?
        .into_iter()
        .find(|p| p.canonicalize().ok().as_ref() == Some(&target))
}

pub fn preview(path: PathBuf, display: Display) -> Result<()> {
    let initial = enter(&path)?;
    let mut file = match initial {
        Some(file) => file,
        None if Path::new("vault.typ").exists() => PathBuf::from("vault.typ"),
        None => notes()?.into_iter().next().ok_or("no Typst notes found")?,
    };
    let mut screen = Screen::open(&display)?;
    let mut back = Vec::new();
    let mut offset = 0;
    loop {
        screen.status(&format!("Opening {}", file.display()))?;
        let mut bridge = TypstBridge::default();
        let stamp = modified(&file);
        let vault_stamp = modified(Path::new("vault.typ"));
        screen.layout.palette = display.palette(&mut bridge, &file);
        let html = bridge.terminal_html(&file).map_err(|e| e.to_string());
        let html = match html {
            Ok(html) => html,
            Err(err) => format!("<h2>Could not render note</h2><pre>{}</pre>", escape(&err)),
        };
        let mut page = screen.layout.render(&html);
        let mut link = None;
        let mut hint = String::new();
        loop {
            let footer = if !hint.is_empty() {
                &hint
            } else {
                if screen.layout.width < 70 {
                    "f find  r cards  Tab link  b back  q quit"
                } else {
                    "j/k scroll   Tab link   Enter open   f find   b back   r cards   q quit"
                }
            };
            screen.draw(
                &page,
                &file.display().to_string(),
                footer,
                &mut offset,
                link,
                None,
            )?;
            let key = loop {
                if let Some(key) = screen.key()? {
                    break key;
                }
                if stamp != modified(&file) || vault_stamp != modified(Path::new("vault.typ")) {
                    break Key::Char('R');
                }
            };
            hint.clear();
            if screen.scroll(key, &mut offset) {
                link = None;
                continue;
            }
            match key {
                Key::Char('q') => return Ok(()),
                Key::Char('R') => break,
                Key::Esc | Key::Backspace | Key::Char('b') => {
                    if let Some((prev, top)) = back.pop() {
                        file = prev;
                        offset = top;
                        break;
                    }
                    if key == Key::Esc {
                        return Ok(());
                    }
                }
                Key::Char('f' | '/') => {
                    if let Some(path) = screen.find(notes()?)? {
                        back.push((file, offset));
                        file = path;
                        offset = 0;
                    }
                    break;
                }
                Key::Tab | Key::BackTab if !page.links.is_empty() => {
                    let n = page.links.len();
                    let i = if key == Key::BackTab {
                        (link.unwrap_or(0) + n - 1) % n
                    } else {
                        link.map_or(0, |i| (i + 1) % n)
                    };
                    link = Some(i);
                    let (y, href) = &page.links[i];
                    offset = y.saturating_sub(2);
                    hint = format!("Enter  {}    Tab next", href);
                }
                Key::Enter if !page.links.is_empty() => {
                    let href = &page.links[link.unwrap_or(0)].1;
                    if let Some(path) = local_link(&file, href) {
                        back.push((file, offset));
                        file = path;
                        offset = 0;
                        break;
                    }
                    hint = href.clone();
                }
                Key::Char('r') => {
                    run_cards(
                        &mut screen,
                        None,
                        Cards {
                            display: display.clone(),
                            ..Cards::default()
                        },
                    )?;
                    break;
                }
                Key::Null => {
                    page = screen.layout.render(&html);
                    link = None;
                }
                _ => {}
            }
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn cards(args: Cards) -> Result<()> {
    let file = enter(&args.path)?;
    let mut screen = Screen::open(&args.display)?;
    run_cards(&mut screen, file, args)
}

fn run_cards(screen: &mut Screen, file: Option<PathBuf>, args: Cards) -> Result<()> {
    screen.status("Loading review history…")?;
    let mut prefs = tokio::runtime::Handle::current().block_on(reviews::settings())?;
    if let Some(group) = args.group {
        prefs.group = if group == "*" { String::new() } else { group };
    }
    if let Some(mode) = args.mode {
        prefs.mode = match mode {
            Mode::Spaced => ReviewMode::Spaced,
            Mode::All => ReviewMode::All,
            Mode::Missed => ReviewMode::Missed,
        };
    }
    let history = tokio::runtime::Handle::current().block_on(reviews::history())?;
    let now = UNIX_EPOCH.elapsed()?.as_secs();
    let paths = match file {
        Some(path) => vec![path],
        None => notes()?,
    };
    let mut bridge = TypstBridge::default();
    screen.layout.palette = args
        .display
        .palette(&mut bridge, paths.first().ok_or("no Typst notes found")?);
    let mut deck = Vec::<Flashcard>::new();
    let mut seen = HashSet::new();
    let mut skipped = 0;
    for (n, path) in paths.iter().enumerate() {
        screen.status(&format!(
            "Reading {} / {}   {}",
            n + 1,
            paths.len(),
            path.display()
        ))?;
        if matches!(screen.try_key()?, Some(Key::Esc | Key::Char('q'))) {
            return Ok(());
        }
        let cards = match bridge.terminal_flashcards(path) {
            Ok(cards) => cards,
            Err(e) if paths.len() == 1 => return Err(e.into()),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for card in cards {
            if !prefs.group.is_empty() && !card.tags.contains(&prefs.group) {
                continue;
            }
            let row = history.get(&card.id);
            let due = match prefs.mode {
                ReviewMode::All => true,
                ReviewMode::Missed => row.is_some_and(|h| h.missed),
                ReviewMode::Spaced => row.is_none_or(|h| h.due <= now),
            };
            if due && seen.insert(card.id.clone()) {
                deck.push(card);
            }
        }
    }
    fastrand::shuffle(&mut deck);
    deck.truncate(args.limit.unwrap_or(usize::MAX));
    let mut totals = [0; 3];
    let total = deck.len();
    for (i, card) in deck.iter().enumerate() {
        let mut answer = false;
        let mut offset = 0;
        let mut error = false;
        loop {
            let html = if answer {
                &card.answer_html
            } else {
                &card.question_html
            };
            let page = screen.layout.card(html, !answer);
            let face = if answer { "Answer" } else { "Question" };
            let source = if args.source.unwrap_or(prefs.show_source) {
                card.source.display()
            } else {
                String::new()
            };
            let title = format!("{face}   {} / {total}   {source}", i + 1);
            let footer = if error {
                "Could not save grade. Retry or q to exit."
            } else if answer {
                "← Got it   ↑ Medium   → Again   Space flip   q quit"
            } else {
                "Space reveal   j/k scroll   q quit"
            };
            screen.draw(&page, &title, footer, &mut offset, None, Some((i, total)))?;
            let key = screen.wait()?;
            let grade = match key {
                Key::Char('q') | Key::Esc => return Ok(()),
                Key::Enter | Key::Char(' ') => {
                    answer = !answer;
                    offset = 0;
                    continue;
                }
                Key::Left | Key::Char('h' | '1') if answer => Grade::Known,
                Key::Up | Key::Char('2') if answer => Grade::Medium,
                Key::Right | Key::Char('l' | '3') if answer => Grade::Again,
                _ => {
                    screen.scroll(key, &mut offset);
                    continue;
                }
            };
            if tokio::runtime::Handle::current()
                .block_on(reviews::grade_at_speed(card.id.clone(), grade, args.speed))
                .is_err()
            {
                error = true;
                continue;
            }
            totals[match grade {
                Grade::Known => 0,
                Grade::Medium => 1,
                Grade::Again => 2,
            }] += 1;
            break;
        }
    }
    let title = if total == 0 {
        "No cards match this review"
    } else {
        "Review complete"
    };
    let summary = format!(
        "<h2>{title}</h2><p>{} got it · {} medium · {} again</p><p>{skipped} notes skipped</p>",
        totals[0], totals[1], totals[2]
    );
    loop {
        screen.draw(
            &screen.layout.render(&summary),
            "Cards",
            "Enter to close",
            &mut 0,
            None,
            Some((total, total)),
        )?;
        if matches!(screen.wait()?, Key::Enter | Key::Esc | Key::Char('q')) {
            return Ok(());
        }
    }
}
