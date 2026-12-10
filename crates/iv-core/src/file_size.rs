//! 바이트 수 표기 (C# `FileSizeHelper`).

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// 사람이 읽기 쉬운 문자열로 바꾼다 (예: 2.1 MB, 850 KB). 음수는 "-".
pub fn format(bytes: i64) -> String {
    if bytes < 0 {
        return "-".to_owned();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    // KB 는 정수, 그 이상은 소수점 한 자리 (반올림은 .NET 처럼 0.5 를 올림)
    if unit == 1 {
        format!("{} {}", value.round(), UNITS[unit])
    } else {
        format!("{:.1} {}", (value * 10.0).round() / 10.0, UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats() {
        for (bytes, expected) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (850 * 1024, "850 KB"),
            (2_202_010, "2.1 MB"),
            (-1, "-"),
        ] {
            assert_eq!(super::format(bytes), expected);
        }
    }
}
