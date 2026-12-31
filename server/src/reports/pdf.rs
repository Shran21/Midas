//! The report as a document with headings and tables that a screen reader can follow (PDF/UA).
//! Everything is laid out first, and then drawn page by page.

use std::num::NonZeroU16;

use krilla::{
    Document, SerializeSettings,
    color::rgb,
    configure::{Accessibility, ConfigurationBuilder},
    destination::XyzDestination,
    geom::{PathBuilder, Point, Rect},
    metadata::{DateTime, Metadata},
    num::NormalizedF32,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::Fill,
    surface::Surface,
    tagging::{
        Artifact, ArtifactType, ContentTag, Identifier, SpanTag, TableHeaderScope, Tag, TagGroup,
        TagTree,
    },
    text::{Font, GlyphId, KrillaGlyph},
};
use skrifa::{FontRef, MetadataProvider, instance::LocationRef, prelude::Size};

use super::Work;
use crate::install::report::{Language, Record};

const REGULAR: &[u8] = include_bytes!("../../assets/fonts/NotoSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../assets/fonts/NotoSans-Bold.ttf");
/// A4 in points.
const PAGE: (f32, f32) = (595.0, 842.0);
const MARGIN: f32 = 42.0;
const BOTTOM: f32 = PAGE.1 - 54.0;
const WIDE: f32 = PAGE.0 - 2.0 * MARGIN;
const PADDING: f32 = 4.0;
/// Size and line height of the text in tables.
const CELL: f32 = 8.5;
const STEP: f32 = 11.5;
const INK: (u8, u8, u8) = (22, 32, 50);
const SOFT: (u8, u8, u8) = (82, 96, 118);
const ACCENT: (u8, u8, u8) = (45, 98, 220);
const SHADE: (u8, u8, u8) = (237, 241, 248);
/// Longer lists would hide what matters; the table for spreadsheets has everything.
const LISTED: usize = 200;
const OUTAGES: usize = 40;
const CELL_LINES: usize = 4;

struct Fonts<'a> {
    regular: (Font, FontRef<'a>),
    bold: (Font, FontRef<'a>),
}

impl Fonts<'_> {
    fn load() -> Result<Self, String> {
        let one = |bytes: &'static [u8]| {
            let font = Font::new(bytes.into(), 0).ok_or("the font cannot be used")?;
            let face = FontRef::new(bytes).map_err(|error| error.to_string())?;
            Ok::<_, String>((font, face))
        };
        Ok(Self {
            regular: one(REGULAR)?,
            bold: one(BOLD)?,
        })
    }

    /// One after the other, which is all that the languages of the report need. The widths are for
    /// a size of one.
    fn glyphs(&self, text: &str, bold: bool) -> Vec<KrillaGlyph> {
        let font = if bold { &self.bold.1 } else { &self.regular.1 };
        let (map, widths) = (
            font.charmap(),
            font.glyph_metrics(Size::new(1.0), LocationRef::default()),
        );
        text.char_indices()
            .filter_map(|(at, c)| {
                let glyph = map.map(c)?;
                let wide = widths.advance_width(glyph).unwrap_or_default();
                let range = at..at + c.len_utf8();
                let glyph = GlyphId::new(glyph.to_u32());
                Some(KrillaGlyph::new(glyph, wide, 0.0, 0.0, 0.0, range, None))
            })
            .collect()
    }

    /// Only what the font can show; anything else becomes a sign that something is there.
    fn plain(&self, text: &str) -> String {
        text.chars()
            .map(|c| match c {
                c if c.is_whitespace() || c.is_control() => ' ',
                c if self.regular.1.charmap().map(c).is_some()
                    && self.bold.1.charmap().map(c).is_some() =>
                {
                    c
                }
                _ => '?',
            })
            .collect()
    }

    fn width(&self, text: &str, size: f32, bold: bool) -> f32 {
        let glyphs = self.glyphs(text, bold);
        glyphs.iter().map(|glyph| glyph.x_advance).sum::<f32>() * size
    }

    fn wrap(&self, text: &str, size: f32, bold: bool, width: f32, most: usize) -> Vec<String> {
        let text = self.plain(text);
        let fits = |line: &str| self.width(line, size, bold) <= width;
        let mut lines = vec![String::new()];
        for word in text.split_whitespace() {
            let last = lines.last_mut().expect("there is always a line");
            let joined = if last.is_empty() {
                word.to_owned()
            } else {
                format!("{last} {word}")
            };
            if fits(&joined) {
                *last = joined;
                continue;
            }
            if !last.is_empty() {
                lines.push(String::new());
            }
            // A word that is too long by itself, such as the name of a device, is cut anywhere.
            for letter in word.chars() {
                let last = lines.last_mut().expect("there is always a line");
                last.push(letter);
                if !fits(last) && last.chars().count() > 1 {
                    last.pop();
                    lines.push(letter.to_string());
                }
            }
        }
        if lines.len() > most {
            lines.truncate(most);
            let last = lines.last_mut().expect("at least one line is kept");
            while !last.is_empty() && !fits(&format!("{last}…")) {
                last.pop();
            }
            last.push('…');
        }
        lines
    }
}

/// A line of text at its place.
struct Piece {
    page: usize,
    at: (f32, f32),
    size: f32,
    bold: bool,
    color: (u8, u8, u8),
    text: String,
    /// Repeated or decorative; a reader skips it.
    aside: bool,
}

struct Shade {
    page: usize,
    at: (f32, f32),
    size: (f32, f32),
    color: (u8, u8, u8),
}

/// The order and meaning of the pieces.
enum Block {
    Heading(u16, String, Vec<usize>),
    Paragraph(Vec<usize>),
    /// Rows of cells; the first row holds the names of the columns.
    Table(Vec<Vec<Vec<usize>>>),
}

struct Layout<'a> {
    fonts: &'a Fonts<'a>,
    pieces: Vec<Piece>,
    shades: Vec<Shade>,
    blocks: Vec<Block>,
    page: usize,
    y: f32,
}

impl Layout<'_> {
    fn turn(&mut self) {
        self.page += 1;
        self.y = MARGIN;
    }

    fn need(&mut self, height: f32) {
        if self.y + height > BOTTOM {
            self.turn();
        }
    }

    fn put(&mut self, x: f32, y: f32, style: (f32, bool, (u8, u8, u8)), text: String) -> usize {
        self.pieces.push(Piece {
            page: self.page,
            at: (x, y),
            size: style.0,
            bold: style.1,
            color: style.2,
            text,
            aside: false,
        });
        self.pieces.len() - 1
    }

    fn heading(&mut self, level: u16, text: &str) {
        let size = if level == 1 { 20.0 } else { 13.0 };
        let lines = self.fonts.wrap(text, size, true, WIDE, 3);
        self.y += if level == 1 { 0.0 } else { 14.0 };
        // Never alone at the end of a page.
        self.need(lines.len() as f32 * size * 1.35 + 40.0);
        let color = if level == 1 { ACCENT } else { INK };
        let mut pieces = Vec::new();
        for line in lines {
            self.y += size;
            pieces.push(self.put(MARGIN, self.y, (size, true, color), line));
            self.y += size * 0.35;
        }
        self.y += 4.0;
        self.blocks
            .push(Block::Heading(level, self.fonts.plain(text), pieces));
    }

    fn paragraph(&mut self, text: &str) {
        let mut pieces = Vec::new();
        for line in self.fonts.wrap(text, 9.5, false, WIDE, 20) {
            self.need(14.0);
            self.y += 9.5;
            pieces.push(self.put(MARGIN, self.y, (9.5, false, SOFT), line));
            self.y += 4.0;
        }
        self.y += 4.0;
        self.blocks.push(Block::Paragraph(pieces));
    }

    /// The lines of each cell, and how high the row gets.
    fn cells(&self, cells: &[String], widths: &[f32], head: bool) -> (Vec<Vec<String>>, f32) {
        let lines: Vec<Vec<String>> = cells
            .iter()
            .zip(widths)
            .map(|(cell, width)| {
                self.fonts
                    .wrap(cell, CELL, head, width - 2.0 * PADDING, CELL_LINES)
            })
            .collect();
        let most = lines.iter().map(Vec::len).max().unwrap_or(1);
        (lines, most as f32 * STEP + 2.0 * PADDING)
    }

    fn row(&mut self, cells: &[String], widths: &[f32], head: bool) -> Vec<Vec<usize>> {
        let (size, step) = (CELL, STEP);
        let (lines, height) = self.cells(cells, widths, head);
        self.shades.push(Shade {
            page: self.page,
            at: (MARGIN, if head { self.y } else { self.y + height - 0.6 }),
            size: (WIDE, if head { height } else { 0.6 }),
            color: SHADE,
        });
        let mut x = MARGIN;
        let mut row = Vec::new();
        for (cell, width) in lines.into_iter().zip(widths) {
            let mut y = self.y + PADDING;
            let mut pieces = Vec::new();
            for line in cell {
                // A cell without a text still is a cell.
                let line = if line.is_empty() {
                    "–".to_owned()
                } else {
                    line
                };
                pieces.push(self.put(x + PADDING, y + size, (size, head, INK), line));
                y += step;
            }
            row.push(pieces);
            x += width;
        }
        self.y += height;
        row
    }

    fn table(&mut self, heads: &[&str], widths: &[f32], rows: &[Vec<String>]) {
        let heads: Vec<String> = heads.iter().map(|&head| head.to_owned()).collect();
        self.need(60.0);
        let total: f32 = widths.iter().sum();
        let widths: Vec<f32> = widths.iter().map(|part| part / total * WIDE).collect();
        let mut table = vec![self.row(&heads, &widths, true)];
        for cells in rows {
            if self.y + self.cells(cells, &widths, false).1 > BOTTOM {
                self.turn();
                // Again for the eye; a screen reader knows the columns already.
                for piece in self.row(&heads, &widths, true).concat() {
                    self.pieces[piece].aside = true;
                }
            }
            table.push(self.row(cells, &widths, false));
        }
        self.y += 6.0;
        self.blocks.push(Block::Table(table));
    }
}

fn paint(color: (u8, u8, u8)) -> Option<Fill> {
    Some(Fill {
        paint: rgb::Color::new(color.0, color.1, color.2).into(),
        opacity: NormalizedF32::ONE,
        rule: Default::default(),
    })
}

fn draw(surface: &mut Surface<'_>, fonts: &Fonts<'_>, piece: &Piece) -> Option<Identifier> {
    let font = if piece.bold {
        &fonts.bold.0
    } else {
        &fonts.regular.0
    };
    let tag = if piece.aside {
        ContentTag::Artifact(Artifact::with_kind(ArtifactType::PaginationOther))
    } else {
        ContentTag::Span(SpanTag::empty())
    };
    let id = surface.start_tagged(tag);
    surface.set_fill(paint(piece.color));
    surface.draw_glyphs(
        Point::from_xy(piece.at.0, piece.at.1),
        &fonts.glyphs(&piece.text, piece.bold),
        font.clone(),
        &piece.text,
        piece.size,
        false,
    );
    surface.end_tagged();
    (!piece.aside).then_some(id)
}

fn number(value: f64, digits: usize, hungarian: bool) -> String {
    let text = format!("{value:.digits$}");
    if hungarian {
        text.replace('.', ",")
    } else {
        text
    }
}

fn length(minutes: i64) -> String {
    match minutes / 60 {
        0 => format!("{minutes} min"),
        hours => format!("{hours} h {} min", minutes % 60),
    }
}

fn compose<'a>(
    fonts: &'a Fonts<'a>,
    record: &Record,
    work: &Work,
    language: Language,
) -> Layout<'a> {
    let hungarian = language == Language::Hungarian;
    let say = |hu: &'static str, en: &'static str| if hungarian { hu } else { en };
    let none = "–";
    let mut page = Layout {
        fonts,
        pieces: Vec::new(),
        shades: Vec::new(),
        blocks: Vec::new(),
        page: 0,
        y: MARGIN,
    };
    page.heading(
        1,
        &format!("{}: {}", say("Riport", "Report"), record.customer),
    );
    page.paragraph(&format!(
        "{} {} – {}. {} {}.",
        say("Időszak:", "Period:"),
        record.from,
        record.until,
        say("Készült:", "Made at:"),
        record.made_at
    ));
    let known: Vec<f64> = record
        .devices
        .iter()
        .filter_map(|device| device.online_percent)
        .collect();
    let reachable = match known.len() {
        0 => none.to_owned(),
        count => format!(
            "{}%",
            number(known.iter().sum::<f64>() / count as f64, 1, hungarian)
        ),
    };
    let lacking: i64 = work.missing.iter().map(|(_, count)| count).sum();
    page.heading(2, say("Összefoglaló", "Summary"));
    let facts: Vec<Vec<String>> = [
        (
            say("Kezelt gépek", "Managed devices"),
            record.devices.len().to_string(),
        ),
        (
            say("Átlagos elérhetőség", "Average time reachable"),
            reachable,
        ),
        (
            say("Kritikus riasztások", "Critical alerts"),
            work.criticals.to_string(),
        ),
        (
            say("Figyelmeztetések", "Warnings"),
            work.warnings.to_string(),
        ),
        (
            say(
                "Az időszak végén nyitva maradt riasztás",
                "Alerts still open at the end",
            ),
            work.open.to_string(),
        ),
        (
            say("Távsegítések", "Remote support sessions"),
            work.sessions.to_string(),
        ),
        (
            say(
                "Ebből telepítés nélküli gyorssegítség",
                "Of these, quick support without installation",
            ),
            work.quick.to_string(),
        ),
        (
            say("Ebből felvétellel", "Of these, recorded"),
            work.recordings.to_string(),
        ),
        (
            say("Lefutott szkriptek", "Scripts run"),
            work.scripts.to_string(),
        ),
        (
            say("Frissítések telepítése", "Installations of updates"),
            work.updates.to_string(),
        ),
        (
            say("Kért újraindítások", "Requested restarts"),
            work.restarts.to_string(),
        ),
        (
            say(
                "Most hiányzó frissítések összesen",
                "Updates missing now, altogether",
            ),
            lacking.to_string(),
        ),
    ]
    .into_iter()
    .map(|(name, value)| vec![name.to_owned(), value])
    .collect();
    page.table(
        &[say("Adat", "Figure"), say("Érték", "Value")],
        &[3.0, 1.0],
        &facts,
    );

    if !work.causes.is_empty() {
        page.heading(2, say("Riasztások okai", "Causes of alerts"));
        let rows: Vec<Vec<String>> = work
            .causes
            .iter()
            .map(|(kind, count)| {
                let (hu, en) = crate::alerts::label(kind);
                vec![say(hu, en).to_owned(), count.to_string()]
            })
            .collect();
        page.table(
            &[say("Ok", "Cause"), say("Darab", "Count")],
            &[3.0, 1.0],
            &rows,
        );
    }

    page.heading(2, say("Gépek", "Devices"));
    let rows: Vec<Vec<String>> = record
        .devices
        .iter()
        .take(LISTED)
        .map(|device| {
            let missing = work
                .missing
                .iter()
                .find(|(id, _)| *id == device.id)
                .map_or(0, |(_, count)| *count);
            let state = match device.enrollment.as_str() {
                "revoked" => say(" (visszavonva)", " (revoked)"),
                _ => "",
            };
            vec![
                format!("{}{state}", device.name),
                device.os.clone().unwrap_or_else(|| device.platform.clone()),
                device.online_percent.map_or(none.to_owned(), |percent| {
                    // 100% has to mean every minute.
                    let shown = if percent < 100.0 {
                        percent.min(99.9)
                    } else {
                        percent
                    };
                    format!("{}%", number(shown, 1, hungarian))
                }),
                device.alerts.to_string(),
                device.failed_runs.to_string(),
                missing.to_string(),
            ]
        })
        .collect();
    if rows.is_empty() {
        page.paragraph(say("Nincs kezelt gép.", "There are no managed devices."));
    } else {
        page.table(
            &[
                say("Gép", "Device"),
                say("Rendszer", "System"),
                say("Elérhető", "Reachable"),
                say("Riasztás", "Alerts"),
                say("Sikertelen futás", "Failed runs"),
                say("Hiányzó frissítés", "Missing updates"),
            ],
            &[2.6, 2.6, 1.1, 1.0, 1.1, 1.1],
            &rows,
        );
    }
    if record.devices.len() > LISTED {
        page.paragraph(&format!(
            "{} {}.",
            say(
                "A lista az első 200 gépet mutatja; a táblázatos (CSV) riportban mind benne van. Összesen:",
                "The list shows the first 200 devices; the table (CSV) has all of them. Altogether:"
            ),
            record.devices.len()
        ));
    }

    let mut outages: Vec<(&str, &crate::install::report::Outage)> = record
        .devices
        .iter()
        .flat_map(|device| device.outages.iter().map(|one| (device.name.as_str(), one)))
        .collect();
    outages.sort_by_key(|(_, outage)| std::cmp::Reverse(outage.minutes));
    page.heading(2, say("Leghosszabb kiesések", "Longest outages"));
    page.paragraph(say(
        "Öt percnél hosszabb szakaszok, amikor a gép nem volt kapcsolatban a szerverrel. A kikapcsolt vagy alvó gép is ide számít.",
        "Stretches of more than five minutes when the device was not in contact with the server. A device that was off or asleep counts too.",
    ));
    let rows: Vec<Vec<String>> = outages
        .iter()
        .take(OUTAGES)
        .map(|(device, outage)| {
            vec![
                (*device).to_owned(),
                outage.since.clone(),
                match outage.over {
                    true => outage.until.clone(),
                    false => say("még tart", "not over").to_owned(),
                },
                length(outage.minutes),
            ]
        })
        .collect();
    if rows.is_empty() {
        page.paragraph(say("Nem volt ilyen.", "There were none."));
    } else {
        page.table(
            &[
                say("Gép", "Device"),
                say("Kezdete", "Start"),
                say("Vége", "End"),
                say("Hossza", "Length"),
            ],
            &[2.4, 1.6, 1.6, 1.0],
            &rows,
        );
    }
    let pages = page.page + 1;
    for number in 0..pages {
        page.pieces.push(Piece {
            page: number,
            at: (MARGIN, PAGE.1 - 28.0),
            size: 8.0,
            bold: false,
            color: SOFT,
            text: format!("MIDAS · {} / {pages}", number + 1),
            aside: true,
        });
    }
    page
}

fn stamp(made_at: &str) -> Option<DateTime> {
    let part = |from: usize, to: usize| made_at.get(from..to)?.parse::<u8>().ok();
    Some(
        DateTime::new(made_at.get(..4)?.parse().ok()?)
            .month(part(5, 7)?)
            .day(part(8, 10)?)
            .hour(part(11, 13)?)
            .minute(part(14, 16)?),
    )
}

pub fn write(record: &Record, work: &Work, language: Language) -> Result<Vec<u8>, String> {
    let fonts = Fonts::load()?;
    let layout = compose(&fonts, record, work, language);
    let code = match language {
        Language::Hungarian => "hu",
        Language::English => "en",
    };
    let title = layout
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Heading(1, text, _) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let configuration = ConfigurationBuilder::new()
        .with_accessibility_validator(Accessibility::UA1)
        .finish()
        .map_err(|_| "no such kind of document")?;
    let mut document = Document::new_with(SerializeSettings {
        enable_tagging: true,
        configuration,
        ..Default::default()
    });
    let mut ids: Vec<Option<Identifier>> = (0..layout.pieces.len()).map(|_| None).collect();
    let settings = || PageSettings::from_wh(PAGE.0, PAGE.1).ok_or("the page has no size");
    for number in 0..=layout.page {
        let mut page = document.start_page_with(settings()?);
        let mut surface = page.surface();
        for shade in layout.shades.iter().filter(|shade| shade.page == number) {
            let Some(rect) = Rect::from_xywh(shade.at.0, shade.at.1, shade.size.0, shade.size.1)
            else {
                continue;
            };
            let mut path = PathBuilder::new();
            path.push_rect(rect);
            surface.start_tagged(ContentTag::Artifact(Artifact::with_kind(
                ArtifactType::Layout,
            )));
            surface.set_fill(paint(shade.color));
            if let Some(path) = path.finish() {
                surface.draw_path(&path);
            }
            surface.end_tagged();
        }
        for (index, piece) in layout.pieces.iter().enumerate() {
            if piece.page == number {
                ids[index] = draw(&mut surface, &fonts, piece);
            }
        }
        surface.finish();
        page.finish();
    }
    let mut tree = TagTree::new().with_lang(Some(code.to_owned()));
    let mut outline = Outline::new();
    let mut take = |group: &mut TagGroup, pieces: &[usize]| {
        for piece in pieces {
            if let Some(id) = ids[*piece].take() {
                group.push(id);
            }
        }
    };
    for block in &layout.blocks {
        match block {
            Block::Heading(level, text, pieces) => {
                let level = NonZeroU16::new(*level).ok_or("a heading without a level")?;
                let mut group = TagGroup::new(Tag::Hn(level, Some(text.clone())));
                take(&mut group, pieces);
                tree.push(group);
                if let Some(first) = pieces.first().map(|piece| &layout.pieces[*piece]) {
                    let place = Point::from_xy(MARGIN, (first.at.1 - first.size).max(0.0));
                    outline.push_child(OutlineNode::new(
                        text.clone(),
                        XyzDestination::new(first.page, place),
                    ));
                }
            }
            Block::Paragraph(pieces) => {
                let mut group = TagGroup::new(Tag::P);
                take(&mut group, pieces);
                tree.push(group);
            }
            Block::Table(rows) => {
                let mut table = TagGroup::new(Tag::Table);
                let mut body = TagGroup::new(Tag::TBody);
                for (index, cells) in rows.iter().enumerate() {
                    let mut row = TagGroup::new(Tag::TR);
                    for cell in cells {
                        let mut group = match index {
                            0 => TagGroup::new(Tag::TH(TableHeaderScope::Column)),
                            _ => TagGroup::new(Tag::TD),
                        };
                        take(&mut group, cell);
                        row.push(group);
                    }
                    if index == 0 {
                        let mut head = TagGroup::new(Tag::THead);
                        head.push(row);
                        table.push(head);
                    } else {
                        body.push(row);
                    }
                }
                table.push(body);
                tree.push(table);
            }
        }
    }
    document.set_tag_tree(tree);
    document.set_outline(outline);
    let mut about = Metadata::new()
        .title(title)
        .language(code.to_owned())
        .creator("MIDAS".to_owned());
    if let Some(at) = stamp(&record.made_at) {
        about = about.creation_date(at);
    }
    document.set_metadata(about);
    document.finish().map_err(|error| format!("{error:?}"))
}

#[cfg(test)]
mod tests {
    use super::{super::samples, *};

    fn text(bytes: &[u8]) -> (usize, String) {
        let document = lopdf::Document::load_mem(bytes).unwrap();
        let pages: Vec<u32> = document.get_pages().keys().copied().collect();
        (pages.len(), document.extract_text(&pages).unwrap())
    }

    #[test]
    fn a_report_reads_back_with_its_accents_and_odd_names() {
        for (language, title, word) in [
            (Language::Hungarian, "Riport: Tűzoltó Kft.", "Elérhető"),
            (Language::English, "Report: Tűzoltó Kft.", "Reachable"),
        ] {
            let bytes = write(&samples::record(5), &samples::work(), language).unwrap();
            assert!(bytes.starts_with(b"%PDF-"));
            if let Some(keep) = std::env::var_os("MIDAS_TEST_KEEP_REPORT") {
                std::fs::write(keep, &bytes).unwrap();
            }
            let (pages, text) = text(&bytes);
            assert!((1..=3).contains(&pages), "{pages} pages");
            for wanted in [title, word, "ŰRHAJÓ-ő", "PC-004", "1 h 10 min"] {
                assert!(text.contains(wanted), "{wanted} in {text}");
            }
        }
    }

    #[test]
    fn many_devices_fill_pages_and_none_leave_a_note() {
        let bytes = write(&samples::record(260), &samples::work(), Language::English).unwrap();
        let (pages, whole) = text(&bytes);
        assert!((6..=20).contains(&pages), "{pages} pages");
        assert!(whole.contains("PC-199") && !whole.contains("PC-200"));
        assert!(whole.contains("Altogether: 260"));
        assert!(bytes.len() < 400_000, "{} bytes", bytes.len());
        let empty = write(&samples::record(0), &samples::work(), Language::Hungarian).unwrap();
        assert!(text(&empty).1.contains("Nincs kezelt gép."));
    }

    #[test]
    fn lines_break_between_words_and_long_names_anywhere() {
        let fonts = Fonts::load().unwrap();
        let lines = fonts.wrap("one two three", 10.0, false, 45.0, 9);
        assert!(lines.len() > 1 && lines.concat().replace(' ', "") == "onetwothree");
        let long = "x".repeat(200);
        let lines = fonts.wrap(&long, 10.0, false, 100.0, 3);
        assert_eq!(lines.len(), 3);
        assert!(lines[2].ends_with('…'));
        for line in &lines {
            assert!(fonts.width(line, 10.0, false) <= 100.0);
        }
        assert_eq!(fonts.plain("a\u{7}ő日"), "a ő?");
    }
}
