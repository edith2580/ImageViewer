//! C# `System.Text.Json` 의 `ReadCommentHandling = Skip`, `AllowTrailingCommas = true` 처럼
//! 주석(`//`, `/* */`)과 끝 쉼표가 있는 JSON 을 읽을 수 있게 전처리한다.

/// 주석을 지우고, `}` · `]` 앞의 끝 쉼표를 지운다. 문자열 안의 내용은 건드리지 않는다.
pub(crate) fn clean(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                out.push(c);
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    out.push(d);
                    i += 1;
                    if d == '\\' && i < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                    } else if d == '"' {
                        break;
                    }
                }
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            ',' => {
                // 다음 의미 있는 문자가 닫는 괄호면 버린다 (사이의 주석도 건너뛴다).
                let mut j = i + 1;
                loop {
                    while j < chars.len() && chars[j].is_whitespace() {
                        j += 1;
                    }
                    if chars.get(j) == Some(&'/') && chars.get(j + 1) == Some(&'/') {
                        while j < chars.len() && chars[j] != '\n' {
                            j += 1;
                        }
                    } else if chars.get(j) == Some(&'/') && chars.get(j + 1) == Some(&'*') {
                        j += 2;
                        while j < chars.len()
                            && !(chars[j] == '*' && chars.get(j + 1) == Some(&'/'))
                        {
                            j += 1;
                        }
                        j += 2;
                    } else {
                        break;
                    }
                }
                if !matches!(chars.get(j), Some('}') | Some(']')) {
                    out.push(c);
                }
                i += 1;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn strips_comments_and_trailing_commas_outside_strings() {
        let text = "{ // 주석\n \"a\": \"x // y, }\", /* b */ \"b\": [1, 2,], }";
        let v: serde_json::Value = serde_json::from_str(&clean(text)).unwrap();
        assert_eq!(v["a"], "x // y, }");
        assert_eq!(v["b"], serde_json::json!([1, 2]));
    }

    #[test]
    fn keeps_escaped_quotes() {
        let v: serde_json::Value = serde_json::from_str(&clean(r#"{"a": "q\"//,]"}"#)).unwrap();
        assert_eq!(v["a"], "q\"//,]");
    }
}
