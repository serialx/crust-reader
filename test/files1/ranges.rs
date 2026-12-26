#![forbid(unsafe_code)]
// Build the deepest legal chain of balanced cuts using the actual stack.
fn main() {
    let mut stack = Pending::default();
    let limit = (i32::MAX as usize) / 4;
    let root = Span {
        start: 0,
        end: limit,
        depth: 56,
    };
    let mut current = root;
    while current.end - current.start > INSERTION_LIMIT {
        let n = current.end - current.start;
        current = stack.split(current, n / 2).expect("legal split");
        assert_eq!(current.end - current.start, n / 2);
    }
    assert_eq!(stack.used, 25);
    // Even a caller trying to split another long range cannot overrun it.
    assert!(stack.split(root, limit / 2).is_none());
    assert_eq!(stack.used, 25);
    let mut total = current.end - current.start;
    let mut depth = current.depth;
    while let Some(span) = stack.pop() {
        assert_eq!(span.depth, depth);
        assert_eq!(span.start, total);
        total = span.end;
        depth += 1;
    }
    assert_eq!((depth, total), (56, limit));
    assert!(stack.pop().is_none());
    println!("25 ranges, overflow refused, all spans restored");
}
