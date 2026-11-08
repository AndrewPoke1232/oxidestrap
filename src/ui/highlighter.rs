use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};

pub struct OneDarkPro;

impl OneDarkPro {
    pub const BG: Color32 = Color32::from_rgb(40, 44, 52);             // #282c34
    pub const KEY: Color32 = Color32::from_rgb(224, 108, 117);         // #e06c75 (Coral Red)
    pub const STRING: Color32 = Color32::from_rgb(152, 195, 121);      // #98c379 (Green)
    pub const NUMBER: Color32 = Color32::from_rgb(209, 154, 102);      // #d19a66 (Dark Orange)
    pub const BOOLEAN: Color32 = Color32::from_rgb(86, 182, 194);      // #56b6c2 (Cyan)
    pub const PUNCTUATION: Color32 = Color32::from_rgb(171, 178, 191);    // #abb2bf (Light Slate)
    pub const BRACKET: Color32 = Color32::from_rgb(229, 192, 123);     // #e5c07b (Chalky Gold)
    pub const COMMENT: Color32 = Color32::from_rgb(92, 99, 112);       // #5c6370 (Muted Slate)
    pub const SELECTION_BG: Color32 = Color32::from_rgb(62, 68, 81);    // #3e4451 (One Dark Selection)
}

pub fn highlight_json(
    ui: &egui::Ui,
    text: &str,
    wrap_width: f32,
    selected_line_range: Option<(usize, usize)>,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;

    let font_id = FontId::monospace(12.5);

    let is_line_selected = |line: usize| -> bool {
        if let Some((start, end)) = selected_line_range {
            let s = start.min(end);
            let e = start.max(end);
            line >= s && line <= e
        } else {
            false
        }
    };

    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut current_line: usize = 1;

    let make_format = |color: Color32, line: usize| -> TextFormat {
        let bg = if is_line_selected(line) {
            OneDarkPro::SELECTION_BG
        } else {
            Color32::TRANSPARENT
        };
        TextFormat {
            font_id: font_id.clone(),
            color,
            background: bg,
            ..Default::default()
        }
    };

    while i < len {
        let ch = chars[i];

        // 1. Line Comments (// ...)
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            let start = i;
            let token_line = current_line;
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            let slice: String = chars[start..i].iter().collect();
            job.append(&slice, 0.0, make_format(OneDarkPro::COMMENT, token_line));
            continue;
        }

        // 2. Strings: Object Keys vs Values
        if ch == '"' {
            let start = i;
            let token_line = current_line;
            i += 1;
            while i < len {
                if chars[i] == '\\' && i + 1 < len {
                    i += 2;
                } else if chars[i] == '"' {
                    i += 1;
                    break;
                } else if chars[i] == '\n' {
                    break;
                } else {
                    i += 1;
                }
            }
            let slice: String = chars[start..i].iter().collect();

            // Look ahead for ':' to classify as JSON Object Key
            let mut lookahead = i;
            while lookahead < len && chars[lookahead].is_whitespace() {
                lookahead += 1;
            }
            let is_key = lookahead < len && chars[lookahead] == ':';

            let color = if is_key {
                OneDarkPro::KEY
            } else {
                OneDarkPro::STRING
            };

            job.append(&slice, 0.0, make_format(color, token_line));
            continue;
        }

        // 3. Numbers
        if ch.is_ascii_digit() || (ch == '-' && i + 1 < len && chars[i + 1].is_ascii_digit()) {
            let start = i;
            let token_line = current_line;
            if ch == '-' {
                i += 1;
            }
            while i < len && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == 'e' || chars[i] == 'E' || chars[i] == '+' || chars[i] == '-') {
                i += 1;
            }
            let slice: String = chars[start..i].iter().collect();
            job.append(&slice, 0.0, make_format(OneDarkPro::NUMBER, token_line));
            continue;
        }

        // 4. Booleans & Null
        if ch.is_ascii_alphabetic() {
            let start = i;
            let token_line = current_line;
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let slice: String = chars[start..i].iter().collect();
            match slice.as_str() {
                "true" | "false" | "null" | "True" | "False" => {
                    job.append(&slice, 0.0, make_format(OneDarkPro::BOOLEAN, token_line));
                }
                _ => {
                    job.append(&slice, 0.0, make_format(OneDarkPro::PUNCTUATION, token_line));
                }
            }
            continue;
        }

        // 5. Brackets
        if ch == '{' || ch == '}' || ch == '[' || ch == ']' {
            let token_line = current_line;
            job.append(&ch.to_string(), 0.0, make_format(OneDarkPro::BRACKET, token_line));
            i += 1;
            continue;
        }

        // 6. Colons & Commas
        if ch == ':' || ch == ',' {
            let token_line = current_line;
            job.append(&ch.to_string(), 0.0, make_format(OneDarkPro::PUNCTUATION, token_line));
            i += 1;
            continue;
        }

        // 7. Newline & Whitespace
        let token_line = current_line;
        if ch == '\n' {
            current_line += 1;
        }
        job.append(&ch.to_string(), 0.0, make_format(OneDarkPro::PUNCTUATION, token_line));
        i += 1;
    }

    ui.fonts(|f| f.layout_job(job))
}
