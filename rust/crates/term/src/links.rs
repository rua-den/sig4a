//! http(s) URL detection within one terminal row.

fn starts_with_at(cells: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(k, p)| cells.get(i + k).is_some_and(|c| c.eq_ignore_ascii_case(&p)))
}

fn is_url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '"' | '\'' | '`' | '\0')
}

/// Returns the `(start_col, end_col_inclusive, url)` of the http(s) URL covering `col`, if any.
/// `cells` holds one char per column. URLs wrapped across rows are not joined.
pub fn url_at(cells: &[char], col: usize) -> Option<(usize, usize, String)> {
    if col >= cells.len() || !is_url_char(cells[col]) {
        return None;
    }
    // Walk back to the start of the non-space token, then scan forward for scheme starts.
    let mut tok_start = col;
    while tok_start > 0 && is_url_char(cells[tok_start - 1]) {
        tok_start -= 1;
    }
    let mut i = tok_start;
    while i <= col {
        if starts_with_at(cells, i, "http://") || starts_with_at(cells, i, "https://") {
            let mut end = i;
            while end + 1 < cells.len() && is_url_char(cells[end + 1]) {
                end += 1;
            }
            // Trim trailing punctuation that is usually not part of the link.
            while end > i {
                let c = cells[end];
                let open = match c {
                    ')' => Some('('),
                    ']' => Some('['),
                    '}' => Some('{'),
                    _ => None,
                };
                let trim = match open {
                    Some(o) => {
                        let slice = &cells[i..=end];
                        slice.iter().filter(|x| **x == c).count()
                            > slice.iter().filter(|x| **x == o).count()
                    }
                    None => matches!(c, '.' | ',' | ';' | ':' | '!' | '?'),
                };
                if trim {
                    end -= 1;
                } else {
                    break;
                }
            }
            if col <= end {
                return Some((i, end, cells[i..=end].iter().collect()));
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn finds_url_under_cursor() {
        let row = chars("see https://example.com/a?b=1, ok");
        let (s, e, u) = url_at(&row, 10).unwrap();
        assert_eq!(u, "https://example.com/a?b=1");
        assert_eq!((s, e), (4, 28));
        assert!(url_at(&row, 1).is_none());
        assert!(url_at(&row, 31).is_none());
    }

    #[test]
    fn trims_unbalanced_paren_only() {
        assert_eq!(
            url_at(&chars("(http://a.b/c)"), 5).unwrap().2,
            "http://a.b/c"
        );
        assert_eq!(
            url_at(&chars("http://a.b/x_(y)"), 3).unwrap().2,
            "http://a.b/x_(y)"
        );
    }

    #[test]
    fn ignores_plain_text() {
        assert!(url_at(&chars("ftp://nope"), 2).is_none());
    }
}
