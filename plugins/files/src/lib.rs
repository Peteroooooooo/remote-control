//! Shared ordering for paginated listings and the remote browser.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn natural_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let (a, b) = (left.to_lowercase(), right.to_lowercase());
    let (mut x, mut y) = (a.as_str(), b.as_str());
    while !x.is_empty() && !y.is_empty() {
        let (l, r) = (x.as_bytes()[0], y.as_bytes()[0]);
        if l.is_ascii_digit() && r.is_ascii_digit() {
            let split = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let (xl, xr) = x.split_at(split(x));
            let (yl, yr) = y.split_at(split(y));
            let (n, m) = (xl.trim_start_matches('0'), yl.trim_start_matches('0'));
            let order = n.len().cmp(&m.len()).then(n.cmp(m));
            if !order.is_eq() {
                return order;
            }
            (x, y) = (xr, yr);
        } else {
            let (c, d) = (x.chars().next().unwrap(), y.chars().next().unwrap());
            if c != d {
                return c.cmp(&d);
            }
            (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
        }
    }
    x.len().cmp(&y.len()).then_with(|| left.cmp(right))
}

#[test]
fn stable_order_across_page_boundaries() {
    assert!(natural_cmp("file2", "file10").is_lt());
    assert!(natural_cmp("file02", "file2").is_ne());
    assert!(natural_cmp("资料9", "资料10").is_lt());
}
