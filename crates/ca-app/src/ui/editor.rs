//! Embedded Rhai editor: line numbers, syntax highlighting, diagnostics.

use super::{Action, Metrics, UiModel};
use ca_script::presets;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Key, Modifiers, TextEdit, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Keyword,
    Number,
    Str,
    Comment,
}

const KEYWORDS: &[&str] = &[
    "fn", "let", "const", "if", "else", "return", "loop", "while", "for", "in", "break",
    "continue", "true", "false", "switch", "do", "until",
];

fn color(kind: Kind) -> Color32 {
    match kind {
        Kind::Plain => Color32::from_rgb(210, 214, 222),
        Kind::Keyword => Color32::from_rgb(198, 120, 221),
        Kind::Number => Color32::from_rgb(209, 154, 102),
        Kind::Str => Color32::from_rgb(152, 195, 121),
        Kind::Comment => Color32::from_rgb(110, 118, 130),
    }
}

/// Splits `text` into `(kind, byte range)` runs covering it completely.
/// Every boundary falls on a char boundary.
fn tokenize(text: &str) -> Vec<(Kind, std::ops::Range<usize>)> {
    let b = text.as_bytes();
    let mut out: Vec<(Kind, std::ops::Range<usize>)> = Vec::new();
    let mut push = |kind: Kind, r: std::ops::Range<usize>| {
        if r.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((k, last)) if *k == kind && last.end == r.start => last.end = r.end,
            _ => out.push((kind, r)),
        }
    };
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"//") {
            let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
            push(Kind::Comment, i..end);
            i = end;
        } else if rest.starts_with(b"/*") {
            let end = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            push(Kind::Comment, i..end);
            i = end;
        } else if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' && b[j] != b'\n' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            let end = (j + usize::from(j < b.len() && b[j] == b'"')).min(b.len());
            // `j` may overshoot past a multi-byte char after a backslash; snap to a boundary.
            let end = (end..=b.len())
                .find(|&e| text.is_char_boundary(e))
                .unwrap_or(b.len());
            push(Kind::Str, i..end);
            i = end;
        } else if b[i].is_ascii_digit() {
            let end = (i..b.len())
                .find(|&k| !(b[k].is_ascii_alphanumeric() || b[k] == b'.' || b[k] == b'_'))
                .unwrap_or(b.len());
            push(Kind::Number, i..end);
            i = end;
        } else if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let end = (i..b.len())
                .find(|&k| !(b[k].is_ascii_alphanumeric() || b[k] == b'_'))
                .unwrap_or(b.len());
            let kind = if KEYWORDS.contains(&&text[i..end]) {
                Kind::Keyword
            } else {
                Kind::Plain
            };
            push(kind, i..end);
            i = end;
        } else {
            let len = text[i..].chars().next().map_or(1, char::len_utf8);
            push(Kind::Plain, i..i + len);
            i += len;
        }
    }
    out
}

fn highlight(text: &str, font: FontId, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    for (kind, range) in tokenize(text) {
        job.append(
            &text[range],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: color(kind),
                ..Default::default()
            },
        );
    }
    job
}

pub fn draw(ui: &mut Ui, m: &mut UiModel, metrics: &Metrics, out: &mut Vec<Action>) {
    let apply_shortcut = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R));
    ui.horizontal(|ui| {
        ui.heading("Rhai Rule Script");
        egui::ComboBox::from_id_salt("preset")
            .selected_text(
                // Name the preset only while the editor still holds its exact source.
                presets::ALL
                    .iter()
                    .find(|p| p.source == m.script)
                    .map_or("Custom script", |p| p.name),
            )
            .show_ui(ui, |ui| {
                for (i, p) in presets::ALL.iter().enumerate() {
                    if ui.selectable_label(m.preset_index == i, p.name).clicked() {
                        m.preset_index = i;
                        out.push(Action::LoadPreset(i));
                    }
                }
            });
        if ui.button("Compile & Apply Rule (Ctrl+R)").clicked() || apply_shortcut {
            out.push(Action::ApplyRule);
        }
    });

    // Status / diagnostics banner. The running rule is never interrupted by an edit error.
    match (&m.diagnostic, &m.runtime_error) {
        (Some(d), _) => {
            let loc = match (d.line, d.column) {
                (Some(l), Some(c)) => format!("line {l}, column {c}: "),
                (Some(l), None) => format!("line {l}: "),
                _ => String::new(),
            };
            ui.colored_label(
                Color32::from_rgb(255, 110, 110),
                format!("Error: {loc}{} (previous rule is still running)", d.message),
            );
        }
        (None, Some(e)) => {
            ui.colored_label(Color32::from_rgb(255, 170, 80), format!("Runtime: {e}"));
        }
        (None, None) => {
            ui.label(format!(
                "Status: {} (step {:.2} ms)",
                m.rule_status, metrics.step_ms
            ));
        }
    }

    let font = FontId::monospace(14.0);
    let line_count = m.script.matches('\n').count() + 1;
    let error_line = m.diagnostic.as_ref().and_then(|d| d.line);
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                // Line-number gutter, with the failing line marked.
                let mut gutter = LayoutJob::default();
                for n in 1..=line_count {
                    let c = if error_line == Some(n) {
                        Color32::from_rgb(255, 110, 110)
                    } else {
                        Color32::from_gray(110)
                    };
                    gutter.append(
                        &format!("{n:>3}\n"),
                        0.0,
                        TextFormat {
                            font_id: font.clone(),
                            color: c,
                            ..Default::default()
                        },
                    );
                }
                ui.label(gutter);
                let font_for_layout = font.clone();
                let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                    let job = highlight(buf.as_str(), font_for_layout.clone(), wrap);
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                ui.add(
                    TextEdit::multiline(&mut m.script)
                        .font(font.clone())
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(8)
                        .lock_focus(true)
                        .layouter(&mut layouter),
                );
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(Kind, &str)> {
        tokenize(src)
            .into_iter()
            .map(|(k, r)| (k, &src[r]))
            .collect()
    }

    #[test]
    fn tokens_cover_the_text_exactly() {
        for src in [
            "fn step(ctx) { let n = 3.5; // hi\n return \"s\\\"x\"; /* c */ }",
            "é€ \"unterminated é",
            "/* open",
            "\"bad \\é",
            "",
            "1_000 0x1F ident_2",
        ] {
            let joined: String = tokenize(src).into_iter().map(|(_, r)| &src[r]).collect();
            assert_eq!(joined, src);
        }
    }

    #[test]
    fn classifies_basic_tokens() {
        let k = kinds("fn x() { return 12; } // end");
        assert_eq!(k[0], (Kind::Keyword, "fn"));
        assert!(k.contains(&(Kind::Number, "12")));
        assert!(k.contains(&(Kind::Keyword, "return")));
        assert_eq!(k.last(), Some(&(Kind::Comment, "// end")));
        assert!(
            k.iter()
                .any(|(kind, t)| *kind == Kind::Plain && t.contains('x'))
        );
    }

    #[test]
    fn strings_stop_at_newline_and_handle_escapes() {
        let k = kinds("\"a\\\"b\" x\n\"open\nlet");
        assert_eq!(k[0], (Kind::Str, "\"a\\\"b\""));
        assert!(k.contains(&(Kind::Str, "\"open")));
        assert!(k.contains(&(Kind::Keyword, "let")));
    }
}
