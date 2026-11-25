use openply_puzzles::glicko::GlickoRating;

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

#[test]
fn glickmans_worked_example_matches_the_paper() {
    let player = GlickoRating::new(1500.0, 200.0, 0.06);
    let updated = player.update(&[
        (GlickoRating::new(1400.0, 30.0, 0.06), 1.0),
        (GlickoRating::new(1550.0, 100.0, 0.06), 0.0),
        (GlickoRating::new(1700.0, 300.0, 0.06), 0.0),
    ]);
    close(updated.rating, 1464.06, 0.01);
    close(updated.deviation, 151.52, 0.01);
    close(updated.volatility, 0.05999, 0.00001);
}

#[test]
fn a_local_rating_starts_at_1500_and_moves_in_the_result_direction() {
    let start = GlickoRating::default();
    assert_eq!(start.rating, 1500.0);
    let opponent = GlickoRating::new(1500.0, 80.0, 0.06);
    let win = start.update(&[(opponent, 1.0)]);
    let loss = start.update(&[(opponent, 0.0)]);
    assert!(win.rating > start.rating);
    assert!(loss.rating < start.rating);
    assert!(win.deviation < start.deviation);
}
