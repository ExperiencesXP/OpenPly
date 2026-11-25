use openply_parity::labels::{Labels, parse_labels};

#[test]
fn real_example_reproduces_committed_move_labels() {
    let raw = include_str!("fixtures/kjsdiweh-labels-as-typed.txt");
    let expected: Labels =
        serde_json::from_str(include_str!("fixtures/kjsdiweh-labels-expected.json"))
            .expect("expected labels parse");
    let actual = parse_labels(raw).labels;
    let projection = |labels: &Labels| {
        labels
            .moves
            .iter()
            .map(|row| (row.number, row.white.clone(), row.black.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(projection(&actual), projection(&expected));
}
