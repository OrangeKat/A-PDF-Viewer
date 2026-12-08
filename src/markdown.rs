//! A deliberately small markdown model, just enough to style the notes
//! editor as you type.
//!
//! The editor displays the *source* text byte-for-byte (so cursor arithmetic
//! stays exact); this module only decides how each byte range is colored and
//! sized. Block kinds are per line; inline styles cover `**bold**`,
//! `*italic*`/`_italic_` and `` `code` ``. Everything unsupported is plain
//! text - and stays perfectly editable.

/// How a byte range of a line is styled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    /// Ordinary text.
    Normal,
    /// Markdown markers (`**`, `` ` ``, `#`, `-`) - faded out.
    Marker,
    Bold,
    Italic,
    Code,
}

/// A styled byte range over the line's raw text.
#[derive(Clone, Copy, Debug)]
pub struct Inline {
    pub start: usize,
    pub end: usize,
    pub style: InlineStyle,
}

/// What a line is, which drives its size, color and weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Normal,
    Heading { level: u8 },
    Bullet,
    Quote,
    /// The ``` fence lines themselves.
    Fence,
    /// A line inside a fenced code block.
    Code,
}

/// One parsed line: its block kind plus inlines that tile the raw line.
#[derive(Clone, Debug)]
pub struct Line {
    pub kind: BlockKind,
    pub inlines: Vec<Inline>,
}

impl Line {
    /// Font-size multiplier relative to the ambient text size.
    pub fn size_scale(&self) -> f32 {
        match self.kind {
            BlockKind::Heading { level: 1 } => 1.45,
            BlockKind::Heading { level: 2 } => 1.25,
            BlockKind::Heading { level: _ } => 1.1,
            _ => 1.0,
        }
    }
}

/// Parses a whole document into styled lines. Uses `split('\n')` (unlike
/// `str::lines`) so a trailing newline produces a final empty line for the
/// cursor to rest on; empty input yields one blank line.
pub fn parse_document(source: &str) -> Vec<Line> {
    let mut in_fence = false;
    let mut lines: Vec<Line> = source
        .split('\n')
        .map(|raw| {
            if raw.trim_start().starts_with("```") {
                in_fence = !in_fence;
                Line {
                    kind: BlockKind::Fence,
                    inlines: marker_whole(raw),
                }
            } else if in_fence {
                Line {
                    kind: BlockKind::Code,
                    inlines: vec![normal_span(raw)],
                }
            } else {
                parse_line(raw)
            }
        })
        .collect();

    if lines.is_empty() {
        lines.push(Line {
            kind: BlockKind::Normal,
            inlines: Vec::new(),
        });
    }
    lines
}

fn normal_span(raw: &str) -> Inline {
    Inline {
        start: 0,
        end: raw.len(),
        style: InlineStyle::Normal,
    }
}

fn marker_whole(raw: &str) -> Vec<Inline> {
    vec![Inline {
        start: 0,
        end: raw.len(),
        style: InlineStyle::Marker,
    }]
}

/// Parses one (non-fence, non-code) line.
pub fn parse_line(raw: &str) -> Line {
    let trimmed = raw.trim_start();
    let lead = raw.len() - trimmed.len();

    // Heading: 1-6 '#' followed by a space.
    if let Some(rest) = trimmed.strip_prefix('#') {
        let level = rest.chars().take_while(|&c| c == '#').count() + 1;
        if rest[level - 1..].starts_with(' ') && level <= 6 {
            let marker_end = (lead + level + 1).min(raw.len());
            let mut inlines = vec![Inline {
                start: 0,
                end: marker_end,
                style: InlineStyle::Marker,
            }];
            parse_inlines(&raw[marker_end..], marker_end, &mut inlines);
            return Line {
                kind: BlockKind::Heading {
                    level: level as u8,
                },
                inlines,
            };
        }
    }

    // Bullet: "- ", "* " or "+ ".
    for bullet in ["- ", "* ", "+ "] {
        if trimmed.starts_with(bullet) {
            let marker_end = lead + 2;
            let mut inlines = vec![
                Inline {
                    start: 0,
                    end: lead,
                    style: InlineStyle::Normal,
                },
                Inline {
                    start: lead,
                    end: marker_end,
                    style: InlineStyle::Marker,
                },
            ];
            parse_inlines(&raw[marker_end..], marker_end, &mut inlines);
            return Line {
                kind: BlockKind::Bullet,
                inlines,
            };
        }
    }

    // Quote: "> ".
    if trimmed.starts_with('>') {
        let marker_end = lead + 1;
        let mut inlines = vec![Inline {
            start: 0,
            end: marker_end,
            style: InlineStyle::Marker,
        }];
        parse_inlines(&raw[marker_end..], marker_end, &mut inlines);
        return Line {
            kind: BlockKind::Quote,
            inlines,
        };
    }

    let mut inlines = Vec::new();
    parse_inlines(raw, 0, &mut inlines);
    Line {
        kind: BlockKind::Normal,
        inlines,
    }
}

/// Parses inline markdown starting at byte offset `base`, pushing spans that
/// tile the text exactly (gaps become `Normal`).
fn parse_inlines(text: &str, base: usize, out: &mut Vec<Inline>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut plain = 0;

    fn flush(out: &mut Vec<Inline>, base: usize, from: usize, to: usize) {
        if from < to {
            out.push(Inline {
                start: base + from,
                end: base + to,
                style: InlineStyle::Normal,
            });
        }
    }

    while i < bytes.len() {
        let (marker_len, close_char, style) = match bytes[i] {
            b'`' => (1, b'`', InlineStyle::Code),
            b'*' if bytes.get(i + 1) == Some(&b'*') => (2, b'*', InlineStyle::Bold),
            b'*' => (1, b'*', InlineStyle::Italic),
            b'_' if !bytes.get(i + 1).is_some_and(|&b| b == b'_') => (1, b'_', InlineStyle::Italic),
            _ => {
                i += 1;
                continue;
            }
        };

        // Find a matching closer. For bold, the closer is the same doubled char.
        let close_at = if marker_len == 2 {
            (i + 2..bytes.len().saturating_sub(1))
                .find(|&j| bytes[j] == close_char && bytes[j + 1] == close_char)
        } else {
            (i + 1..bytes.len()).find(|&j| bytes[j] == close_char)
        };

        if let Some(close) = close_at {
            // A bold marker must not be the same `**` run as the opener.
            let same_run = marker_len == 2 && close < i + 2 + 1;
            if !same_run && close > i + marker_len {
                flush(out, base, plain, i);
                out.push(Inline {
                    start: base + i,
                    end: base + i + marker_len,
                    style: InlineStyle::Marker,
                });
                out.push(Inline {
                    start: base + i + marker_len,
                    end: base + close,
                    style,
                });
                let after = close + marker_len;
                out.push(Inline {
                    start: base + close,
                    end: base + after,
                    style: InlineStyle::Marker,
                });
                i = after;
                plain = i;
                continue;
            }
        }
        i += 1;
    }

    flush(out, base, plain, bytes.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styles(line: &Line) -> Vec<InlineStyle> {
        line.inlines.iter().map(|inline| inline.style).collect()
    }

    #[test]
    fn parses_headings_and_fades_the_marker() {
        let line = parse_line("## Chapter");
        assert_eq!(line.kind, BlockKind::Heading { level: 2 });
        assert_eq!(line.inlines[0].style, InlineStyle::Marker);
        assert!(line.inlines.iter().any(|i| i.style == InlineStyle::Normal));
        assert!((line.size_scale() - 1.25).abs() < 1e-6);
    }

    #[test]
    fn parses_bullets_and_quotes() {
        assert_eq!(parse_line("- item").kind, BlockKind::Bullet);
        assert_eq!(parse_line("* item").kind, BlockKind::Bullet);
        assert_eq!(parse_line("> quoted").kind, BlockKind::Quote);
        assert_eq!(parse_line("plain").kind, BlockKind::Normal);
    }

    #[test]
    fn inline_styles_tile_the_line_exactly() {
        let line = parse_line("a **bold** and `code` tail");
        let mut cursor = 0;
        for inline in &line.inlines {
            assert_eq!(inline.start, cursor, "spans must be contiguous");
            assert!(inline.end >= inline.start);
            cursor = inline.end;
        }
        assert_eq!(cursor, "a **bold** and `code` tail".len());
        assert!(line.inlines.iter().any(|i| i.style == InlineStyle::Bold));
        assert!(line.inlines.iter().any(|i| i.style == InlineStyle::Code));
    }

    #[test]
    fn unterminated_markers_stay_plain_text() {
        let line = parse_line("**open");
        assert_eq!(styles(&line), vec![InlineStyle::Normal]);
    }

    #[test]
    fn document_keeps_a_trailing_empty_line() {
        let lines = parse_document("one\ntwo\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2].kind, BlockKind::Normal);
    }

    #[test]
    fn fenced_code_is_marked_line_by_line() {
        let lines = parse_document("```\nlet x = 1;\n```\n");
        assert_eq!(lines[0].kind, BlockKind::Fence);
        assert_eq!(lines[1].kind, BlockKind::Code);
        assert_eq!(lines[2].kind, BlockKind::Fence);
    }
}
