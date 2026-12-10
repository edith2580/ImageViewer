//! 파일명 · 폴더명 자연 정렬 (C# `NaturalStringComparer`).
//!
//! Windows 에서는 탐색기와 완전히 같은 `StrCmpLogicalW` 로 정렬하고,
//! 그 밖의 OS 에서는 숫자를 값으로 비교하는 대체 구현을 쓴다.

use std::cmp::Ordering;

/// 탐색기 순서로 비교한다. 같다고 보면 서수(ordinal) 비교로 순서를 정한다.
pub fn compare(x: &str, y: &str) -> Ordering {
    if x == y {
        return Ordering::Equal;
    }

    #[cfg(windows)]
    {
        let cmp = windows_logical(x, y);
        if cmp != Ordering::Equal {
            return cmp;
        }
        compare_ordinal(x, y)
    }

    #[cfg(not(windows))]
    compare_fallback(x, y)
}

/// `Option` 값 비교 (None 이 앞).
pub fn compare_opt(x: Option<&str>, y: Option<&str>) -> Ordering {
    match (x, y) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => compare(a, b),
    }
}

/// UTF-16 단위 서수 비교 (C# `string.CompareOrdinal`).
fn compare_ordinal(x: &str, y: &str) -> Ordering {
    x.encode_utf16().cmp(y.encode_utf16())
}

#[cfg(windows)]
fn windows_logical(x: &str, y: &str) -> Ordering {
    let wx: Vec<u16> = x.encode_utf16().chain(std::iter::once(0)).collect();
    let wy: Vec<u16> = y.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: 두 버퍼 모두 NUL 로 끝나는 UTF-16 문자열이고, 호출 동안 살아 있다.
    let r = unsafe { windows_sys::Win32::UI::Shell::StrCmpLogicalW(wx.as_ptr(), wy.as_ptr()) };
    r.cmp(&0)
}

/// 다른 OS 용 자연 정렬: 숫자 묶음은 값으로, 나머지는 대소문자를 무시하고 비교한다.
pub fn compare_fallback(x: &str, y: &str) -> Ordering {
    let xs: Vec<char> = x.chars().collect();
    let ys: Vec<char> = y.chars().collect();
    let (mut ix, mut iy) = (0usize, 0usize);

    while ix < xs.len() && iy < ys.len() {
        if xs[ix].is_ascii_digit() && ys[iy].is_ascii_digit() {
            let (sx, sy) = (ix, iy);
            while ix < xs.len() && xs[ix].is_ascii_digit() {
                ix += 1;
            }
            while iy < ys.len() && ys[iy].is_ascii_digit() {
                iy += 1;
            }

            let nx = trim_zeros(&xs[sx..ix]);
            let ny = trim_zeros(&ys[sy..iy]);
            let cmp = nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny));
            if cmp != Ordering::Equal {
                return cmp;
            }

            // 값이 같으면 앞자리 0이 많은 쪽을 먼저 (01 < 1, StrCmpLogicalW 와 같음)
            let len_cmp = (iy - sy).cmp(&(ix - sx));
            if len_cmp != Ordering::Equal {
                return len_cmp;
            }
            continue;
        }

        let (tx, ty) = (ix, iy);
        while ix < xs.len() && !xs[ix].is_ascii_digit() {
            ix += 1;
        }
        while iy < ys.len() && !ys[iy].is_ascii_digit() {
            iy += 1;
        }

        let text_cmp = compare_ignore_case(&xs[tx..ix], &ys[ty..iy]);
        if text_cmp != Ordering::Equal {
            return text_cmp;
        }
    }

    let remain = (xs.len() - ix).cmp(&(ys.len() - iy));
    if remain != Ordering::Equal {
        remain
    } else {
        compare_ordinal(x, y)
    }
}

fn trim_zeros(digits: &[char]) -> &[char] {
    let start = digits
        .iter()
        .position(|&c| c != '0')
        .unwrap_or(digits.len());
    &digits[start..]
}

fn compare_ignore_case(x: &[char], y: &[char]) -> Ordering {
    let lx = x.iter().flat_map(|c| c.to_lowercase());
    let ly = y.iter().flat_map(|c| c.to_lowercase());
    lx.cmp(ly)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut v: Vec<&str>, f: fn(&str, &str) -> Ordering) -> Vec<&str> {
        v.sort_by(|a, b| f(a, b));
        v
    }

    #[test]
    fn sorts_numbers_by_value() {
        for f in [compare as fn(&str, &str) -> Ordering, compare_fallback] {
            let names = sorted(
                vec!["image10.jpg", "image2.jpg", "image1.jpg", "Image3.jpg"],
                f,
            );
            assert_eq!(
                names,
                ["image1.jpg", "image2.jpg", "Image3.jpg", "image10.jpg"]
            );
        }
    }

    #[test]
    fn handles_korean_spaces_and_special_characters() {
        for f in [compare as fn(&str, &str) -> Ordering, compare_fallback] {
            let names = sorted(
                vec!["사진 10.png", "사진 2.png", "가나다.png", "[표지] 01.png"],
                f,
            );
            assert_eq!(names[2], "사진 2.png");
            assert_eq!(names[3], "사진 10.png");
        }
    }

    #[test]
    fn leading_zeros_compare_by_value() {
        for f in [compare as fn(&str, &str) -> Ordering, compare_fallback] {
            assert_eq!(f("p002", "p10"), Ordering::Less);
            assert_eq!(f("p01", "p1"), Ordering::Less);
            assert_eq!(f("same", "same"), Ordering::Equal);
        }
    }

    #[cfg(windows)]
    #[test]
    fn matches_windows_explorer_order_for_mixed_scripts() {
        let names = sorted(vec!["漢子", "가나다", "abc", "[표지]", "2", "10"], compare);
        assert_eq!(names, ["[표지]", "2", "10", "abc", "가나다", "漢子"]);
    }
}
