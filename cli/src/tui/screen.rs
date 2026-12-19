use super::{
    Display, Key, Layout, Result,
    render::{Page, Palette, clean, clip},
};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Print, ResetColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    time::Duration,
};
use unicode_width::UnicodeWidthStr;

pub struct Screen {
    pub layout: Layout,
    columns: usize,
    rows: usize,
}

impl Drop for Screen {
    fn drop(&mut self) {
        let mut out = io::stdout().lock();
        if self.layout.graphics {
            let _ = write!(out, "\x1b_Ga=d,d=A,q=2;\x1b\\");
        }
        let _ = execute!(
            out,
            Print("\x1b[0m"),
            ResetColor,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

impl Screen {
    pub fn open(display: &Display) -> Result<Self> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err("run this command in an interactive terminal".into());
        }
        terminal::enable_raw_mode()?;
        let mut screen = Self {
            layout: display.layout(Palette([
                0x202431, 0x202431, 0x424758, 0, 0, 0xdde5ff, 0, 0, 0, 0, 0, 0, 0, 0x91baff, 0, 0,
            ])),
            columns: 0,
            rows: 0,
        };
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        screen.resize()?;
        Ok(screen)
    }

    fn resize(&mut self) -> Result<()> {
        let (w, h) = terminal::size()?;
        if w < 20 || h < 8 {
            return Err("Slate needs at least 20 columns and 8 rows".into());
        }
        self.columns = w as usize;
        self.rows = h as usize;
        self.layout.width = (self.columns - 6).min(84);
        self.layout.height = self.rows - 6;
        if let Ok(s) = terminal::window_size()
            && s.width > 0
            && s.height > 0
        {
            self.layout.aspect =
                ((s.height as f32 * w as f32) / (s.width as f32 * h as f32)).clamp(1., 3.);
        }
        Ok(())
    }

    fn poll(&mut self, interval: Duration) -> Result<Option<Key>> {
        if !event::poll(interval)? {
            return Ok(None);
        }
        match event::read()? {
            Event::Resize(..) => {
                self.resize()?;
                Ok(Some(Key::Null))
            }
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == Key::Char('c') {
                    return Err("interrupted".into());
                }
                Ok(Some(k.code))
            }
            _ => Ok(None),
        }
    }
    pub fn key(&mut self) -> Result<Option<Key>> {
        self.poll(Duration::from_millis(350))
    }
    pub fn try_key(&mut self) -> Result<Option<Key>> {
        self.poll(Duration::ZERO)
    }
    pub fn wait(&mut self) -> Result<Key> {
        loop {
            if let Some(key) = self.key()? {
                return Ok(key);
            }
        }
    }
    pub fn scroll(&self, key: Key, offset: &mut usize) -> bool {
        match key {
            Key::Down | Key::Char('j') => *offset = offset.saturating_add(1),
            Key::Up | Key::Char('k') => *offset = offset.saturating_sub(1),
            Key::PageDown | Key::Char(' ' | 'd') => {
                *offset = offset.saturating_add(self.layout.height - 1)
            }
            Key::PageUp | Key::Char('u') => *offset = offset.saturating_sub(self.layout.height - 1),
            Key::Home | Key::Char('g') => *offset = 0,
            Key::End | Key::Char('G') => *offset = usize::MAX,
            _ => return false,
        }
        true
    }

    pub fn status(&self, msg: &str) -> Result<()> {
        let p = self.layout.palette;
        if self.layout.graphics {
            write!(io::stdout(), "\x1b_Ga=d,d=A,q=2;\x1b\\")?;
        }
        execute!(
            io::stdout(),
            Print(p.paper(1)),
            Clear(ClearType::All),
            MoveTo(2, 2),
            Print(p.ink(13)),
            Print("SLATE"),
            MoveTo(2, 4),
            Print(p.ink(5)),
            Print(clip(msg, self.columns - 4))
        )?;
        Ok(())
    }

    pub fn draw(
        &self,
        page: &Page,
        title: &str,
        footer: &str,
        offset: &mut usize,
        selected: Option<usize>,
        progress: Option<(usize, usize)>,
    ) -> Result<()> {
        let mut out = io::stdout().lock();
        let p = self.layout.palette;
        let w = self.layout.width;
        let h = self.layout.height;
        let left = ((self.columns - w) / 2) as u16;
        let card = progress.is_some();
        let max = page.lines.len().saturating_sub(h);
        *offset = (*offset).min(max);
        let y = 3 + if card {
            h.saturating_sub(page.lines.len()) / 2
        } else {
            0
        };
        let bg = p.paper(if card { 0 } else { 1 });
        if self.layout.graphics {
            write!(out, "\x1b_Ga=d,d=A,q=2;\x1b\\")?;
        }
        queue!(
            out,
            Print(p.paper(1)),
            Clear(ClearType::All),
            MoveTo(left, 0),
            Print(p.ink(13)),
            Print("\x1b[1mSLATE\x1b[22m  "),
            Print(p.ink(5)),
            Print(clip(title, w - 7))
        )?;
        let (position, length) = progress.unwrap_or((*offset, max));
        let filled = (w * position).checked_div(length).unwrap_or(0);
        queue!(
            out,
            MoveTo(left, 1),
            Print(p.ink(13)),
            Print("━".repeat(filled)),
            Print(p.ink(2)),
            Print("─".repeat(w - filled)),
            Print(&bg)
        )?;
        if card {
            let strip = " ".repeat(w + 4);
            for row in 2..self.rows - 2 {
                queue!(out, MoveTo(left - 2, row as u16), Print(&strip))?;
            }
        }
        for (i, line) in page.lines.iter().skip(*offset).take(h).enumerate() {
            if i + line.height > h {
                break;
            }
            for part in &line.parts {
                let highlight = selected.is_some() && selected == part.link;
                queue!(out, MoveTo(left + part.x as u16, (y + i) as u16))?;
                if highlight {
                    queue!(out, Print(p.paper(2)))?;
                }
                queue!(out, Print(&part.content))?;
                if highlight {
                    queue!(out, Print(&bg))?;
                }
            }
        }
        let label = clip(footer, w);
        queue!(
            out,
            MoveTo(
                left + ((w - label.width()) / 2) as u16,
                (self.rows - 1) as u16
            ),
            Print(p.paper(1)),
            Print(p.ink(5)),
            Print(label)
        )?;
        out.flush()?;
        Ok(())
    }

    pub fn find(&mut self, paths: Vec<PathBuf>) -> Result<Option<PathBuf>> {
        let mut query = String::new();
        let mut index = 0usize;
        loop {
            let hits: Vec<_> = paths
                .iter()
                .filter(|path| {
                    path.to_string_lossy()
                        .to_lowercase()
                        .contains(&query.to_lowercase())
                })
                .collect();
            let p = self.layout.palette;
            self.status(&format!("Find note   {}▏", clean(&query)))?;
            let count = self.rows - 7;
            let mut out = io::stdout().lock();
            for (n, path) in hits
                .iter()
                .enumerate()
                .skip(index.saturating_sub(count - 1))
                .take(count)
            {
                let row = 6 + n - index.saturating_sub(count - 1);
                queue!(
                    out,
                    MoveTo(2, row as u16),
                    Print(p.ink(if n == index { 13 } else { 5 })),
                    Print(if n == index { "› " } else { "  " }),
                    Print(clip(&path.to_string_lossy(), self.columns - 5))
                )?;
            }
            out.flush()?;
            drop(out);
            match self.wait()? {
                Key::Esc => return Ok(None),
                Key::Enter if !hits.is_empty() => return Ok(Some(hits[index].clone())),
                Key::Down | Key::Tab => index = (index + 1).min(hits.len().saturating_sub(1)),
                Key::Up => index = index.saturating_sub(1),
                Key::Backspace => {
                    query.pop();
                    index = 0;
                }
                Key::Char(c) => {
                    query.push(c);
                    index = 0;
                }
                _ => {}
            }
        }
    }
}
