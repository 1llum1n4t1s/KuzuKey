use pdf_oxide::PdfDocument;

#[derive(Debug)]
pub struct PdfText {
    pub text: String,
    pub unread: Vec<usize>,
}

pub fn text(bytes: Vec<u8>, max_chars: usize) -> Result<PdfText, String> {
    std::panic::catch_unwind(|| read(bytes, max_chars)).unwrap_or_else(|_| Err(broken()))
}

pub fn broken() -> String {
    "PDF を読めませんでした。壊れているか、パスワードが付いています".to_string()
}

fn read(bytes: Vec<u8>, max_chars: usize) -> Result<PdfText, String> {
    let document = PdfDocument::from_bytes(bytes).map_err(|_| broken())?;
    let pages = document.page_count().map_err(|_| broken())?;
    let mut text = String::new();
    let mut length = 0;
    let mut unread = Vec::new();
    for page in 0..pages {
        let Ok(mut spans) = document.extract_spans(page) else {
            unread.push(page + 1);
            continue;
        };
        spans.sort_by_key(|span| span.sequence);
        let pieces: Vec<Piece> = spans
            .iter()
            .map(|span| Piece {
                text: &span.text,
                x: span.bbox.x,
                y: span.bbox.y,
                width: span.bbox.width,
                height: span.bbox.height,
            })
            .collect();
        let part = page_text(&pieces);
        length += part.chars().count() + 1;
        text.push_str(&part);
        text.push('\n');
        if length > max_chars {
            break;
        }
    }
    if text.trim().is_empty() {
        return Err(if !unread.is_empty() {
            broken()
        } else {
            "PDF に文字がありません（画像だけの PDF は読めません）".to_string()
        });
    }
    Ok(PdfText { text, unread })
}

struct Piece<'a> {
    text: &'a str,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

struct Part {
    text: String,
    x: f32,
    y: f32,
    right: f32,
    height: f32,
}

impl Part {
    fn same_row(&self, y: f32) -> bool {
        (self.y - y).abs() < self.height / 2.0
    }

    fn single(&self) -> bool {
        self.text.chars().nth(1).is_none()
    }

    fn above_in_column(&self, below: &Part) -> bool {
        self.single()
            && below.single()
            && (self.x - below.x).abs() < self.height / 2.0
            && self.y > below.y
            && self.y - below.y < self.height * 2.0
    }

    fn wraps_to_left(&self, next: &Part, bottom: f32) -> bool {
        self.single()
            && next.single()
            && next.y > self.y
            && self.x > next.x
            && self.x - next.x < self.height * 2.5
            && self.y < bottom + self.height * 1.5
    }

    fn wraps_to(&self, next: &Part, edge: impl FnOnce() -> f32) -> bool {
        let drop = self.y - next.y;
        drop > 0.0
            && drop < self.height * 2.0
            && (self.height - next.height).abs() < 1.0
            && (self.x - next.x).abs() < self.height * 2.5
            && self.right - self.x > self.height * MIN_WRAPPED
            && self.right > edge() - self.height * 1.5
    }
}

const CELL_GAP: f32 = 0.3;
const MIN_WRAPPED: f32 = 10.0;

fn page_text(pieces: &[Piece]) -> String {
    let mut parts: Vec<Part> = Vec::new();
    for piece in pieces.iter().filter(|piece| !piece.text.trim().is_empty()) {
        let right = piece.x + piece.width;
        match parts.last_mut() {
            Some(last)
                if last.same_row(piece.y)
                    && piece.x >= last.x
                    && piece.x - last.right <= piece.height * CELL_GAP =>
            {
                if piece.x > last.right {
                    space_between_latin(&mut last.text, piece.text);
                }
                last.text.push_str(piece.text);
                last.right = right;
            }
            _ => parts.push(Part {
                text: piece.text.to_string(),
                x: piece.x,
                y: piece.y,
                right,
                height: piece.height,
            }),
        }
    }
    let alone: Vec<bool> = (0..parts.len())
        .map(|i| {
            let beside = |other: Option<&Part>| other.is_some_and(|o| parts[i].same_row(o.y));
            !beside(i.checked_sub(1).and_then(|j| parts.get(j))) && !beside(parts.get(i + 1))
        })
        .collect();
    let edge = |part: &Part| {
        parts
            .iter()
            .zip(&alone)
            .filter(|(other, alone)| **alone && (other.x - part.x).abs() < part.height * 2.5)
            .map(|(other, _)| other.right)
            .fold(0.0, f32::max)
    };
    let bottom = parts
        .iter()
        .filter(|part| part.single())
        .map(|part| part.y)
        .fold(f32::MAX, f32::min);
    let mut text = String::new();
    let mut previous: Option<(&Part, bool)> = None;
    for (part, alone) in parts.iter().zip(alone.iter().copied()) {
        if let Some((last, last_alone)) = previous {
            if last.above_in_column(part) || last.wraps_to_left(part, bottom) {
            } else if last.same_row(part.y) {
                text.push('\t');
            } else if last_alone && alone && last.wraps_to(part, || edge(last)) {
                space_between_latin(&mut text, &part.text);
            } else {
                text.push('\n');
            }
        }
        text.push_str(&part.text);
        previous = Some((part, alone));
    }
    text
}

fn space_between_latin(text: &mut String, next: &str) {
    if text.ends_with(|last: char| last.is_ascii_alphanumeric())
        && next.starts_with(|first: char| first.is_ascii_alphanumeric())
    {
        text.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::{page_text, Piece};

    fn piece(text: &str, x: f32, y: f32) -> Piece<'_> {
        Piece {
            text,
            x,
            y,
            width: text.chars().count() as f32 * 11.0,
            height: 11.0,
        }
    }

    #[test]
    fn wrapped_paragraphs_are_joined() {
        let pieces = [
            piece("行の幅が狭い段落では形態", 33.0, 488.0),
            piece("素解析器の辞書や誤り訂正", 33.0, 468.0),
            piece("符号。", 33.0, 448.0),
            piece("次の段落", 33.0, 400.0),
        ];
        assert_eq!(
            page_text(&pieces),
            "行の幅が狭い段落では形態素解析器の辞書や誤り訂正符号。\n次の段落"
        );
    }

    #[test]
    fn table_cells_and_short_lines_stay_apart() {
        let pieces = [
            piece("量子暗号", 37.0, 547.0),
            piece("鈴木研究室", 86.0, 547.0),
            piece("格子暗号", 37.0, 535.0),
            piece("佐藤研究室の量子計算班", 86.0, 535.0),
            piece("形態素解析", 37.0, 500.0),
            piece("構文解析", 37.0, 488.0),
        ];
        assert_eq!(
            page_text(&pieces),
            "量子暗号\t鈴木研究室\n格子暗号\t佐藤研究室の量子計算班\n形態素解析\n構文解析"
        );
    }

    #[test]
    fn columns_wrap_separately() {
        let pieces = [
            piece("段組みの本文は、行の途中で改", 33.0, 700.0),
            piece("行されることがある。", 33.0, 680.0),
            piece("右の段も同じように折り返して", 333.0, 700.0),
            piece("続く。", 333.0, 680.0),
        ];
        assert_eq!(
            page_text(&pieces),
            "段組みの本文は、行の途中で改行されることがある。\n右の段も同じように折り返して続く。"
        );
    }

    #[test]
    fn vertical_writing_and_split_runs_are_joined() {
        let vertical = [
            piece("縦", 37.0, 672.0),
            piece("書", 37.0, 660.0),
            piece("き", 37.0, 648.0),
        ];
        assert_eq!(page_text(&vertical), "縦書き");
        let two_columns = [
            piece("縦", 76.0, 672.0),
            piece("書", 76.0, 660.0),
            piece("き", 57.0, 672.0),
        ];
        assert_eq!(page_text(&two_columns), "縦書き");
        let runs = [
            piece("Kuzu", 33.0, 700.0),
            piece("Key", 77.0, 700.0),
            piece("IME", 113.0, 700.0),
        ];
        assert_eq!(page_text(&runs), "KuzuKey IME");
    }
}
