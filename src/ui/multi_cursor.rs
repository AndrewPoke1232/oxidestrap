/// Engine for managing multiple simultaneous text editing cursors (carets)
pub struct MultiCursorEngine;

impl MultiCursorEngine {
    /// Helper: Returns a list of (start_index, length_excluding_newline) for each line in the text
    fn get_lines(chars: &[char]) -> Vec<(usize, usize)> {
        let mut lines = Vec::new();
        let mut line_start = 0;
        let mut line_len = 0;

        for (i, &ch) in chars.iter().enumerate() {
            if ch == '\n' {
                let trimmed_len = if line_len > 0 && chars[i - 1] == '\r' {
                    line_len - 1
                } else {
                    line_len
                };
                lines.push((line_start, trimmed_len));
                line_start = i + 1;
                line_len = 0;
            } else {
                line_len += 1;
            }
        }
        lines.push((line_start, line_len));
        lines
    }

    /// Helper: Finds (line_index, column) for a given character index
    fn get_line_and_col(lines: &[(usize, usize)], cursor: usize) -> (usize, usize) {
        let mut found_line = 0;
        for (i, &(start, _)) in lines.iter().enumerate() {
            if cursor >= start {
                found_line = i;
            } else {
                break;
            }
        }
        let col = cursor.saturating_sub(lines[found_line].0).min(lines[found_line].1);
        (found_line, col)
    }

    /// Inserts text simultaneously at every cursor position in a single O(N + K*M) pass
    /// and advances each cursor.
    pub fn insert_text(text: &mut String, cursors: &mut Vec<usize>, text_to_insert: &str) {
        if cursors.is_empty() || text_to_insert.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let orig_len = chars.len();
        for c in cursors.iter_mut() {
            *c = (*c).min(orig_len);
        }
        cursors.sort_unstable();
        cursors.dedup();

        let insert_len = text_to_insert.chars().count();
        let mut out = String::with_capacity(
            text.len()
                .saturating_add(text_to_insert.len().saturating_mul(cursors.len())),
        );
        let mut prev_pos = 0usize;
        let mut offset = 0usize;

        for c in cursors.iter_mut() {
            let pos = *c;
            for &ch in &chars[prev_pos..pos] {
                out.push(ch);
            }
            out.push_str(text_to_insert);
            prev_pos = pos;
            *c = pos + offset + insert_len;
            offset += insert_len;
        }
        for &ch in &chars[prev_pos..] {
            out.push(ch);
        }

        *text = out;
    }

    /// Deletes the character before each cursor (Backspace) simultaneously
    pub fn backspace(text: &mut String, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let mut chars: Vec<char> = text.chars().collect();
        let orig_len = chars.len();
        for c in cursors.iter_mut() {
            *c = (*c).min(orig_len);
        }
        cursors.sort_unstable();
        cursors.dedup();

        let mut removed = 0usize;
        for c in cursors.iter_mut() {
            let actual_pos = c.saturating_sub(removed);
            if actual_pos > 0 && actual_pos <= chars.len() {
                chars.remove(actual_pos - 1);
                *c = actual_pos - 1;
                removed += 1;
            } else {
                *c = actual_pos.min(chars.len());
            }
        }

        *text = chars.into_iter().collect();
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Deletes the character after each cursor (Delete) simultaneously
    pub fn delete_forward(text: &mut String, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let mut chars: Vec<char> = text.chars().collect();
        let orig_len = chars.len();
        for c in cursors.iter_mut() {
            *c = (*c).min(orig_len);
        }
        cursors.sort_unstable();
        cursors.dedup();

        let mut removed = 0usize;
        for c in cursors.iter_mut() {
            let actual_pos = c.saturating_sub(removed);
            if actual_pos < chars.len() {
                chars.remove(actual_pos);
                *c = actual_pos;
                removed += 1;
            } else {
                *c = actual_pos.min(chars.len());
            }
        }

        *text = chars.into_iter().collect();
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Moves all cursors one position to the left
    pub fn move_left(text_len: usize, cursors: &mut Vec<usize>) {
        for c in cursors.iter_mut() {
            *c = (*c).min(text_len).saturating_sub(1);
        }
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Moves all cursors one position to the right
    pub fn move_right(text_len: usize, cursors: &mut Vec<usize>) {
        for c in cursors.iter_mut() {
            *c = c.saturating_add(1).min(text_len);
        }
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Moves all cursors up one line while preserving column position
    pub fn move_up(text: &str, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = Self::get_lines(&chars);

        for c in cursors.iter_mut() {
            let (line_idx, col) = Self::get_line_and_col(&lines, *c);
            if line_idx > 0 {
                let target_line = line_idx - 1;
                let (target_start, target_len) = lines[target_line];
                let target_col = col.min(target_len);
                *c = target_start + target_col;
            } else {
                *c = 0;
            }
        }
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Moves all cursors down one line while preserving column position
    pub fn move_down(text: &str, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = Self::get_lines(&chars);

        for c in cursors.iter_mut() {
            let (line_idx, col) = Self::get_line_and_col(&lines, *c);
            if line_idx + 1 < lines.len() {
                let target_line = line_idx + 1;
                let (target_start, target_len) = lines[target_line];
                let target_col = col.min(target_len);
                *c = target_start + target_col;
            } else {
                *c = chars.len();
            }
        }
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Moves all cursors to the beginning of their respective lines
    pub fn move_home(text: &str, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = Self::get_lines(&chars);

        for c in cursors.iter_mut() {
            let (line_idx, _) = Self::get_line_and_col(&lines, *c);
            *c = lines[line_idx].0;
        }
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Moves all cursors to the end of their respective lines
    pub fn move_end(text: &str, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = Self::get_lines(&chars);

        for c in cursors.iter_mut() {
            let (line_idx, _) = Self::get_line_and_col(&lines, *c);
            let (start, len) = lines[line_idx];
            *c = start + len;
        }
        cursors.sort_unstable();
        cursors.dedup();
    }

    /// Duplicates the topmost cursor onto the line above at the matching column
    pub fn add_cursor_above(text: &str, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = Self::get_lines(&chars);
        if let Some(&min_cursor) = cursors.iter().min() {
            let (line_idx, col) = Self::get_line_and_col(&lines, min_cursor);
            if line_idx > 0 {
                let (target_start, target_len) = lines[line_idx - 1];
                let target_col = col.min(target_len);
                let new_cursor = target_start + target_col;
                if !cursors.contains(&new_cursor) {
                    cursors.push(new_cursor);
                    cursors.sort_unstable();
                    cursors.dedup();
                }
            }
        }
    }

    /// Duplicates the bottommost cursor onto the line below at the matching column
    pub fn add_cursor_below(text: &str, cursors: &mut Vec<usize>) {
        if cursors.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let lines = Self::get_lines(&chars);
        if let Some(&max_cursor) = cursors.iter().max() {
            let (line_idx, col) = Self::get_line_and_col(&lines, max_cursor);
            if line_idx + 1 < lines.len() {
                let (target_start, target_len) = lines[line_idx + 1];
                let target_col = col.min(target_len);
                let new_cursor = target_start + target_col;
                if !cursors.contains(&new_cursor) {
                    cursors.push(new_cursor);
                    cursors.sort_unstable();
                    cursors.dedup();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_multi_cursor_simultaneous_insert() {
        let mut text = "foo = 1;\nbar = 2;\nbaz = 3;".to_string();
        // Cursors at after 'foo', 'bar', 'baz'
        let mut cursors = vec![3, 12, 21];

        MultiCursorEngine::insert_text(&mut text, &mut cursors, "_mod");

        assert_eq!(text, "foo_mod = 1;\nbar_mod = 2;\nbaz_mod = 3;");
        assert_eq!(cursors, vec![7, 20, 33]);
    }

    #[test]
    fn test_multi_cursor_simultaneous_backspace() {
        let mut text = "flagA = 1;\nflagB = 2;".to_string();
        // Cursors at end of "flagA" (5) and "flagB" (16)
        let mut cursors = vec![5, 16];

        MultiCursorEngine::backspace(&mut text, &mut cursors);

        assert_eq!(text, "flag = 1;\nflag = 2;");
        assert_eq!(cursors, vec![4, 14]);
    }

    #[test]
    fn test_multi_cursor_simultaneous_delete() {
        let mut text = "foo_x;\nbar_y;".to_string();
        // Cursors before '_x' (3) and before '_y' (10)
        let mut cursors = vec![3, 10];

        MultiCursorEngine::delete_forward(&mut text, &mut cursors);

        assert_eq!(text, "foox;\nbary;");
        assert_eq!(cursors, vec![3, 9]);
    }

    #[test]
    fn test_multi_cursor_vertical_movement() {
        let text = "alpha\nbeta\ngamma";
        // Cursors at col 2: 'l' in alpha (idx 2), 't' in beta (idx 8)
        let mut cursors = vec![2, 8];

        MultiCursorEngine::move_down(text, &mut cursors);
        // alpha(col 2) -> beta(idx 8)
        // beta(col 2) -> gamma(idx 13)
        assert_eq!(cursors, vec![8, 13]);

        MultiCursorEngine::move_up(text, &mut cursors);
        assert_eq!(cursors, vec![2, 8]);
    }

    #[test]
    fn test_multi_cursor_home_and_end() {
        let text = "first_line\nsecond_line";
        // Cursors in middle of line 1 (idx 5) and line 2 (idx 16)
        let mut cursors = vec![5, 16];

        MultiCursorEngine::move_home(text, &mut cursors);
        assert_eq!(cursors, vec![0, 11]);

        MultiCursorEngine::move_end(text, &mut cursors);
        assert_eq!(cursors, vec![10, 22]);
    }

    #[test]
    fn test_multi_cursor_add_above_and_below() {
        let text = "line0\nline1\nline2";
        let mut cursors = vec![8]; // col 2 on line1 ("line1" start is 6, 6+2 = 8)

        MultiCursorEngine::add_cursor_below(text, &mut cursors);
        assert_eq!(cursors, vec![8, 14]); // line2 start is 12, 12+2 = 14

        MultiCursorEngine::add_cursor_above(text, &mut cursors);
        assert_eq!(cursors, vec![2, 8, 14]); // line0 start is 0, 0+2 = 2
    }

    #[test]
    fn test_multi_cursor_crlf_move_end_usize_max_move_right_and_unsorted_dedup() {
        // 1. CRLF move_end lands BEFORE '\r', never between '\r' and '\n'
        let crlf_text = "abc\r\ndefg\r\nhi";
        // Line 0: "abc" (0..3), \r\n at 3,4
        // Line 1: "defg" (5..9), \r\n at 9,10
        // Line 2: "hi" (11..13)
        let mut cursors = vec![1, 6, 11];
        MultiCursorEngine::move_end(crlf_text, &mut cursors);
        assert_eq!(cursors, vec![3, 9, 13]);

        // 2. move_right with usize::MAX must saturate cleanly without overflow panic
        let mut max_cursors = vec![usize::MAX, 2, usize::MAX];
        MultiCursorEngine::move_right(10, &mut max_cursors);
        assert_eq!(max_cursors, vec![3, 10]);

        // 3. Unsorted duplicate cursors deduplicate cleanly in move_left and move_right
        let mut dup_left = vec![5, 2, 5, 0, 2];
        MultiCursorEngine::move_left(10, &mut dup_left);
        assert_eq!(dup_left, vec![0, 1, 4]);

        let mut dup_right = vec![5, 2, 5, 9, 2];
        MultiCursorEngine::move_right(10, &mut dup_right);
        assert_eq!(dup_right, vec![3, 6, 10]);

        // 4. Out-of-bounds duplicate cursors clamp & dedup up front in insert_text & backspace
        let mut text = "hello".to_string();
        let mut oob = vec![999, 500, 5];
        MultiCursorEngine::insert_text(&mut text, &mut oob, "!");
        assert_eq!(text, "hello!");
        assert_eq!(oob, vec![6]);

        let mut oob_bs = vec![usize::MAX, 100];
        MultiCursorEngine::backspace(&mut text, &mut oob_bs);
        assert_eq!(text, "hello");
        assert_eq!(oob_bs, vec![5]);
    }
}
