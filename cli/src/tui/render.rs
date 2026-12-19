//! A cell-based layout of Typst's semantic HTML. Only this module emits rich content.
use base64::{Engine, engine::general_purpose::STANDARD};
use resvg::{tiny_skia, usvg};
use scraper::{ElementRef, Html};
use std::{fmt::Write, io::Cursor};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy)]
pub struct Palette(pub [u32; 16]);

impl Palette {
    pub fn ink(self, index: usize) -> String {
        let rgb = self.0[index];
        format!("\x1b[38;2;{};{};{}m", rgb >> 16, rgb >> 8 & 255, rgb & 255)
    }
    pub fn paper(self, index: usize) -> String {
        self.ink(index).replace("[38;", "[48;")
    }
}

pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

pub fn clip(s: &str, width: usize) -> String {
    let mut left = width;
    clean(s)
        .chars()
        .take_while(|c| {
            let n = c.width().unwrap_or(0);
            if n > left {
                return false;
            }
            left -= n;
            true
        })
        .collect()
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub width: usize,
    pub height: usize,
    pub aspect: f32,
    pub graphics: bool,
    pub sizing: bool,
    pub palette: Palette,
}

#[derive(Default)]
pub struct Page {
    pub lines: Vec<Line>,
    pub links: Vec<(usize, String)>,
}

#[derive(Default)]
pub struct Line {
    pub parts: Vec<Part>,
    pub height: usize,
    width: usize,
}

pub struct Part {
    pub x: usize,
    pub content: String,
    pub link: Option<usize>,
}

#[derive(Clone, Copy)]
struct Style {
    color: usize,
    attr: &'static str,
    scale: usize,
    link: Option<usize>,
    pre: bool,
}

struct Flow {
    layout: Layout,
    page: Page,
    line: Line,
    space: bool,
    indent: usize,
}

impl Layout {
    pub fn render(self, html: &str) -> Page {
        self.document(html, 1)
    }

    pub fn card(self, html: &str, question: bool) -> Page {
        let scale = if question && self.sizing && self.width >= 32 {
            2
        } else {
            1
        };
        let mut page = self.document(html, scale);
        if scale > 1 && page.lines.len() > self.height {
            page = self.document(html, 1);
        }
        let inset = (self.width - page.lines.iter().map(|line| line.width).max().unwrap_or(0)) / 2;
        for part in page.lines.iter_mut().flat_map(|line| &mut line.parts) {
            part.x += inset;
        }
        page
    }

    fn document(self, html: &str, scale: usize) -> Page {
        let doc = Html::parse_fragment(html);
        let mut flow = Flow {
            layout: self,
            page: Page::default(),
            line: Line::default(),
            space: false,
            indent: 0,
        };
        flow.element(
            doc.root_element(),
            Style {
                color: 5,
                attr: "",
                scale,
                link: None,
                pre: false,
            },
        );
        flow.flush();
        while flow.page.lines.last().is_some_and(|l| l.parts.is_empty()) {
            flow.page.lines.pop();
        }
        flow.page
    }
}

impl Flow {
    fn flush(&mut self) {
        self.space = false;
        if self.line.parts.is_empty() {
            return;
        }
        let line = std::mem::take(&mut self.line);
        let height = line.height;
        self.page.lines.push(line);
        for _ in 1..height {
            self.page.lines.push(Line::default());
        }
    }

    fn gap(&mut self) {
        self.flush();
        if self
            .page
            .lines
            .last()
            .is_some_and(|l| l.height != 1 || !l.parts.is_empty())
        {
            self.page.lines.push(Line {
                height: 1,
                ..Line::default()
            });
        }
    }

    fn place(&mut self, content: String, width: usize, height: usize, link: Option<usize>) {
        let mut x = self.line.width + usize::from(self.space);
        if x + width > self.layout.width {
            self.flush();
        }
        if self.line.parts.is_empty() {
            x = self.indent;
        }
        if let Some(n) = link {
            self.page.links[n].0 = self.page.links[n].0.min(self.page.lines.len());
        }
        self.line.parts.push(Part { x, content, link });
        self.line.width = x + width;
        self.line.height = self.line.height.max(height);
        self.space = false;
    }

    fn word(&mut self, mut text: &str, style: Style) {
        let max = (self.layout.width - self.indent) / style.scale;
        while !text.is_empty() {
            let piece = clip(text, max);
            if piece.is_empty() {
                return;
            }
            text = &text[piece.len()..];
            let width = piece.width() * style.scale;
            let mut out = self.layout.palette.ink(style.color);
            out.push_str(style.attr);
            if style.scale > 1 {
                write!(out, "\x1b]66;s={};{}\x1b\\", style.scale, piece).unwrap();
            } else {
                out.push_str(&piece);
            }
            out.push_str("\x1b[22;23;24m");
            self.place(out, width, style.scale, style.link);
        }
    }

    fn text(&mut self, text: &str, style: Style) {
        if style.pre {
            for (n, line) in text.split('\n').enumerate() {
                if n > 0 {
                    self.flush();
                }
                self.word(&clean(&line.replace('\t', "    ")), style);
            }
        } else {
            for segment in text.split_inclusive(char::is_whitespace) {
                self.word(&clean(segment.trim_end()), style);
                self.space |= segment.ends_with(char::is_whitespace);
            }
        }
    }

    fn element(&mut self, el: ElementRef<'_>, mut style: Style) {
        let tag = el.value().name();
        let block = matches!(
            tag,
            "p" | "blockquote"
                | "pre"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "table"
                | "figure"
                | "ul"
                | "ol"
        );
        if block {
            self.gap();
        }
        let old_indent = self.indent;
        match tag {
            "script" | "style" | "head" | "title" | "meta" => return,
            "br" => {
                self.flush();
                return;
            }
            "div" | "tr" => self.flush(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                style.attr = "\x1b[1m";
                style.color = match tag {
                    "h1" | "h2" => 13,
                    "h3" => 14,
                    _ => 12,
                };
                if self.layout.sizing && matches!(tag, "h1" | "h2") {
                    style.scale = if tag == "h1" && self.layout.width >= 60 {
                        3
                    } else {
                        2
                    };
                } else {
                    self.word(&"#".repeat(tag[1..].parse().unwrap_or(1)), style);
                    self.space = true;
                }
            }
            "b" | "strong" | "th" => {
                style.attr = "\x1b[1m";
                style.color = 9;
            }
            "i" | "em" => {
                style.attr = "\x1b[3m";
                style.color = 14;
            }
            "pre" | "code" => {
                style.pre |= tag == "pre";
                style.color = 11;
            }
            "q" | "blockquote" => {
                style.color = 12;
                self.word("│", style);
                self.space = true;
            }
            "li" => {
                self.flush();
                let ordered = el
                    .parent()
                    .and_then(ElementRef::wrap)
                    .is_some_and(|p| p.value().name() == "ol");
                let bullet = if ordered {
                    format!(
                        "{}.",
                        el.prev_siblings().filter_map(ElementRef::wrap).count() + 1
                    )
                } else {
                    "•".into()
                };
                self.word(&bullet, Style { color: 13, ..style });
                self.indent = (self.indent + bullet.len().min(2) + 1).min(self.layout.width / 3);
                self.space = true;
            }
            "a" => {
                style.color = 13;
                style.attr = "\x1b[4m";
                if let Some(href) = el.attr("href") {
                    style.link = Some(self.page.links.len());
                    self.page.links.push((usize::MAX, href.into()));
                }
            }
            "svg" | "img" => {
                if self.layout.graphics
                    && let Some((data, w, h)) = graphic(el, self.layout, self.indent)
                {
                    if h > 2 {
                        self.flush();
                    }
                    self.place(data, w, h, style.link);
                    if h > 2 {
                        self.flush();
                    }
                } else {
                    self.text(
                        el.attr("alt").unwrap_or(if tag == "svg" {
                            "[Typst figure]"
                        } else {
                            "[image]"
                        }),
                        Style { color: 10, ..style },
                    );
                }
                return;
            }
            "hr" => {
                self.gap();
                self.word(&"─".repeat(self.layout.width), style);
                self.gap();
            }
            _ => {}
        }
        for node in el.children() {
            if let Some(child) = ElementRef::wrap(node) {
                self.element(child, style);
            } else if let Some(text) = node.value().as_text() {
                self.text(text, style);
            }
        }
        if matches!(tag, "td" | "th") {
            self.space = true;
            self.word("│", style);
            self.space = true;
        }
        if matches!(tag, "li" | "tr" | "div") {
            self.flush();
        }
        self.indent = old_indent;
        if block {
            self.gap();
        }
    }
}

fn graphic(el: ElementRef<'_>, layout: Layout, indent: usize) -> Option<(String, usize, usize)> {
    let width = layout.width - indent;
    let height = layout.height.max(1);
    let (png, w, h) = if el.value().name() == "svg" {
        let mut opts = usvg::Options::default();
        opts.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let xml = el
            .html()
            .replace("#000000", &format!("#{:06x}", layout.palette.0[5]));
        let tree = usvg::Tree::from_str(&xml, &opts).ok()?;
        // Typst's inline SVG uses overflow:visible for subscripts and radicals.
        // Include the painted bounds, then pad to whole cells without stretching.
        let bounds = tree.root().abs_layer_bounding_box();
        let w = bounds.width();
        let h = bounds.height();
        let cell_h = 24. * layout.aspect;
        let scale = ((width as f32 * 24. - 4.) / w)
            .min((height as f32 * cell_h - 4.) / h)
            .min(if h < 20. { (cell_h - 6.) / h } else { 3. })
            .min(3.);
        let cols = ((w * scale + 4.) / 24.).ceil() as usize;
        let rows = ((h * scale + 4.) / cell_h).ceil() as usize;
        let mut map =
            tiny_skia::Pixmap::new((cols * 24) as u32, (rows as f32 * cell_h).ceil() as u32)?;
        let x = (map.width() as f32 - w * scale) / 2. - bounds.x() * scale;
        let y = (map.height() as f32 - h * scale) / 2. - bounds.y() * scale;
        let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(x, y);
        resvg::render(&tree, transform, &mut map.as_mut());
        return Some((kitty(&map.encode_png().ok()?, cols, rows), cols, rows));
    } else {
        let (kind, payload) = el.attr("src")?.split_once(',')?;
        if !kind.starts_with("data:image/") || !kind.ends_with(";base64") {
            return None;
        }
        let bytes = STANDARD.decode(payload).ok()?;
        let img = image::load_from_memory(&bytes)
            .ok()?
            .thumbnail(width as u32 * 24, height as u32 * 48);
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).ok()?;
        (png.into_inner(), img.width(), img.height())
    };
    let cols = (w as f32 / 24.).ceil().clamp(1., width as f32) as usize;
    let rows = (h as f32 / (24. * layout.aspect))
        .ceil()
        .clamp(1., height as f32) as usize;
    Some((kitty(&png, cols, rows), cols, rows))
}

fn kitty(png: &[u8], cols: usize, rows: usize) -> String {
    let data = STANDARD.encode(png);
    let mut out = format!("\x1b_Ga=T,f=100,q=2,C=1,c={cols},r={rows},");
    let mut chunks = data.as_bytes().chunks(4096).peekable();
    while let Some(chunk) = chunks.next() {
        let more = chunks.peek().is_some();
        write!(
            out,
            "m={};{}\x1b\\",
            u8::from(more),
            std::str::from_utf8(chunk).unwrap()
        )
        .unwrap();
        if more {
            out.push_str("\x1b_G");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout {
            width: 40,
            height: 14,
            aspect: 2.,
            graphics: true,
            sizing: true,
            palette: Palette([0xaabbcc; 16]),
        }
    }

    #[test]
    fn layout_accounts_for_scaled_headings_and_unicode() {
        let page = layout().render("<h2>Heading</h2><p>Text <a href='note.typ'>界面</a></p>");
        assert_eq!(page.lines[0].height, 2);
        assert_eq!(page.lines[0].width, 14);
        assert_eq!(page.links, [(3, "note.typ".into())]);
        assert_eq!(page.lines[3].width, 9);
        assert_eq!(clip("界面", 3), "界");
        assert_eq!(clean("\x1b[0m\x07"), "[0m");
    }

    #[test]
    fn graphics_use_bounded_chunks_and_have_a_plain_fallback() {
        let data = kitty(&[0; 6500], 5, 3);
        assert_eq!(data.matches("m=1;").count(), 2);
        assert_eq!(data.matches("m=0;").count(), 1);
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="8"><rect width="10" height="10" /></svg>"#;
        let mut layout = layout();
        let page = layout.render(svg);
        assert!(page.lines[0].parts[0].content.contains("f=100"));
        layout.graphics = false;
        assert!(
            layout.render(svg).lines[0].parts[0]
                .content
                .contains("[Typst")
        );
    }

    #[test]
    fn long_questions_fit_narrow_cards() {
        let mut layout = layout();
        layout.width = 18;
        let page = layout.card(&format!("<ul><li>{}</li></ul>", "abc界".repeat(45)), true);
        assert!(page.lines.iter().all(|line| line.width <= layout.width));
    }
}
