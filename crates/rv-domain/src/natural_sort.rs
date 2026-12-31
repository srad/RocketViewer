use std::cmp::Ordering;

/// Windows Explorer (`StrCmpLogicalW`-style) natural ordering comparator:
/// - Compares non-digit runs ASCII-case-insensitively.
/// - Compares digit runs by numerical value without integer overflow.
/// - Breaks numeric ties by longer digit run first (e.g. `"photo01.jpg"` < `"Photo1.jpg"`).
/// - Breaks total ties lexicographically for strict weak ordering.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ba = a.as_bytes();
    let bb = b.as_bytes();
    let mut ia = 0usize;
    let mut ib = 0usize;

    while ia < ba.len() && ib < bb.len() {
        let da = ba[ia].is_ascii_digit();
        let db = bb[ib].is_ascii_digit();

        if da && db {
            let start_a = ia;
            while ia < ba.len() && ba[ia].is_ascii_digit() {
                ia += 1;
            }
            let start_b = ib;
            while ib < bb.len() && bb[ib].is_ascii_digit() {
                ib += 1;
            }
            let slice_a = &ba[start_a..ia];
            let slice_b = &bb[start_b..ib];

            let trim_a = trim_leading_zeros(slice_a);
            let trim_b = trim_leading_zeros(slice_b);

            let num_ord = trim_a
                .len()
                .cmp(&trim_b.len())
                .then_with(|| trim_a.cmp(trim_b));
            if num_ord != Ordering::Equal {
                return num_ord;
            }

            let len_tie = slice_b.len().cmp(&slice_a.len());
            if len_tie != Ordering::Equal {
                return len_tie;
            }
        } else {
            let ca = ba[ia].to_ascii_lowercase();
            let cb = bb[ib].to_ascii_lowercase();
            if ca != cb {
                return ca.cmp(&cb);
            }
            ia += 1;
            ib += 1;
        }
    }

    ba.len().cmp(&bb.len()).then_with(|| a.cmp(b))
}

fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let first_non_zero = digits
        .iter()
        .position(|&b| b != b'0')
        .unwrap_or(digits.len());
    &digits[first_non_zero..]
}
