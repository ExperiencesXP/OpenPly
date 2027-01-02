use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use openply_practice::lessons::Goal;
use openply_practice::tablebase::{
    PracticeError, TablebaseClient, TablebaseResponse, best_defence, judge_move,
};

fn response() -> TablebaseResponse {
    serde_json::from_str(include_str!("../fixtures/tablebase-kr.json")).expect("recorded response")
}

fn fixture_server(
    replies: Vec<(u16, String)>,
) -> (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("fixture listener");
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    let handle = thread::spawn(move || {
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().expect("fixture connection");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = [0u8; 8192];
            let read = stream.read(&mut buffer).expect("read request");
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            recorded.lock().unwrap().push(request);
            let reason = if status == 200 {
                "OK"
            } else {
                "Too Many Requests"
            };
            let reply = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).expect("write response");
        }
    });
    (format!("http://{address}/standard"), requests, handle)
}

#[tokio::test]
async fn fetches_the_standard_endpoint_with_the_fen_and_identifying_user_agent() {
    let (url, requests, server) = fixture_server(vec![(
        200,
        include_str!("../fixtures/tablebase-kr.json").to_string(),
    )]);
    let client = TablebaseClient::new(url, Duration::ZERO).unwrap();

    let hit = client
        .fetch("8/8/8/8/8/5k2/8/R5K1 w - - 0 1")
        .await
        .unwrap();
    assert_eq!(hit.category, "win");
    assert_eq!(hit.dtm, Some(25));
    assert_eq!(hit.moves.len(), 15);
    server.join().unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].starts_with("GET /standard?fen="),
        "{}",
        requests[0]
    );
    let header = requests[0].to_lowercase();
    assert!(
        header.contains("user-agent: openply/0.1.0 (+https://github.com/experiencesxp/openply)"),
        "{}",
        requests[0]
    );
}

#[tokio::test]
async fn a_429_pauses_requests_without_making_anyone_wait() {
    let (url, requests, server) = fixture_server(vec![
        (429, "{\"error\":\"slow down\"}".to_string()),
        (
            200,
            include_str!("../fixtures/tablebase-kr.json").to_string(),
        ),
    ]);
    let client = TablebaseClient::new(url, Duration::from_millis(600)).unwrap();
    for _ in 0..3 {
        let asked = Instant::now();
        assert!(client.fetch("fen").await.is_err());
        assert!(asked.elapsed() < Duration::from_millis(500));
    }
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "nothing is sent meanwhile"
    );
    tokio::time::sleep(Duration::from_millis(650)).await;
    assert_eq!(client.fetch("fen").await.unwrap().category, "win");
    server.join().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_server_that_never_answers_is_given_up() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/standard", silent.local_addr().unwrap());
    let client = TablebaseClient::new(url, Duration::ZERO).unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(20), client.fetch("fen")).await;
    assert!(answer.expect("the request times out").is_err());
}

#[tokio::test]
async fn malformed_json_is_an_error_not_a_fabricated_evaluation() {
    let (url, _requests, server) = fixture_server(vec![(200, "{\"category\":".to_string())]);
    let client = TablebaseClient::new(url, Duration::ZERO).unwrap();
    assert!(matches!(
        client.fetch("fen").await,
        Err(PracticeError::Tablebase(_))
    ));
    server.join().unwrap();
}

#[test]
fn exact_judgement_keeps_wins_and_names_a_drawing_move() {
    let mut before = response();
    before.moves = vec![
        serde_json::from_value(
            serde_json::json!({"uci":"a1e1","san":"Re1","category":"loss","dtm":-24,"dtz":-24}),
        )
        .unwrap(),
        serde_json::from_value(
            serde_json::json!({"uci":"a1a2","san":"Ra2","category":"draw","dtm":0,"dtz":0}),
        )
        .unwrap(),
        serde_json::from_value(
            serde_json::json!({"uci":"a1h1","san":"Rh1","category":"win","dtm":30,"dtz":30}),
        )
        .unwrap(),
    ];
    let best = judge_move(&before, "a1e1", Goal::Win).unwrap();
    assert!(best.keeps_result);
    assert_eq!(best.dtm_cost, Some(0));
    let draw = judge_move(&before, "a1a2", Goal::Win).unwrap();
    assert!(!draw.keeps_result);
    assert_eq!(draw.drawing_move.as_deref(), Some("Ra2"));
    assert_eq!(draw.best_san.as_deref(), Some("Re1"));
    assert!(draw.feedback.contains("throws away the win"));
    assert!(draw.feedback.contains("Ra2"));
    let loss = judge_move(&before, "a1h1", Goal::Win).unwrap();
    assert!(!loss.keeps_result);
    assert!(loss.feedback.contains("loses"));
}

#[test]
fn the_best_defence_maximises_resistance_not_the_attackers_mate_speed() {
    let mut defence = response();
    defence.category = "loss".to_string();
    defence.dtm = Some(-20);
    defence.moves = vec![
        serde_json::from_value(
            serde_json::json!({"uci":"f3e3","san":"Ke3","category":"win","dtm":20,"dtz":20}),
        )
        .unwrap(),
        serde_json::from_value(
            serde_json::json!({"uci":"f3g3","san":"Kg3","category":"win","dtm":30,"dtz":18}),
        )
        .unwrap(),
        serde_json::from_value(
            serde_json::json!({"uci":"f3f2","san":"Kf2","category":"win","dtm":30,"dtz":22}),
        )
        .unwrap(),
    ];
    let best = best_defence(&defence).unwrap();
    assert_eq!(best.uci, "f3f2");
    assert_eq!(best.san, "Kf2");
}

fn tb_move(value: serde_json::Value) -> openply_practice::tablebase::TablebaseMove {
    serde_json::from_value(value).unwrap()
}

#[test]
fn mate_in_n_reads_lichess_dtm_as_plies() {
    let mut before = response();
    before.moves = vec![
        // Mate in 3: after the move the opponent is mated in 4 plies.
        tb_move(serde_json::json!({"uci":"a1a7","san":"Ra7","category":"loss","dtm":-4,"dtz":-4})),
        // Mate in 4.
        tb_move(serde_json::json!({"uci":"a1a6","san":"Ra6","category":"loss","dtm":-6,"dtz":-6})),
    ];
    let fast = judge_move(&before, "a1a7", Goal::MateIn(3)).unwrap();
    assert!(fast.keeps_result, "{}", fast.feedback);
    assert_eq!(fast.best_uci.as_deref(), Some("a1a7"));
    let slow = judge_move(&before, "a1a6", Goal::MateIn(3)).unwrap();
    assert!(!slow.keeps_result);
    assert!(slow.feedback.contains("still wins"), "{}", slow.feedback);

    // Under a plain win goal the slower mate costs 2 plies, i.e. one extra move.
    let cost = judge_move(&before, "a1a6", Goal::Win).unwrap();
    assert!(cost.keeps_result);
    assert_eq!(cost.dtm_cost, Some(2));
    assert!(
        cost.feedback.contains("adds 1 move to"),
        "{}",
        cost.feedback
    );

    let mut mate = response();
    mate.moves = vec![tb_move(
        serde_json::json!({"uci":"a1a8","san":"Ra8#","category":"loss","dtm":0,"dtz":0,"checkmate":true}),
    )];
    assert!(
        judge_move(&mate, "a1a8", Goal::MateIn(1))
            .unwrap()
            .keeps_result
    );
}

#[test]
fn blessed_losses_and_cursed_wins_are_fifty_move_draws() {
    let mut before = response();
    before.moves = vec![
        tb_move(
            serde_json::json!({"uci":"a1e1","san":"Re1","category":"loss","dtm":-24,"dtz":-24}),
        ),
        tb_move(
            serde_json::json!({"uci":"a1b1","san":"Rb1","category":"blessed-loss","dtm":-90,"dtz":-120}),
        ),
    ];
    let blessed = judge_move(&before, "a1b1", Goal::Win).unwrap();
    assert!(!blessed.keeps_result, "the 50-move rule draws it");
    assert_eq!(blessed.best_uci.as_deref(), Some("a1e1"));
    assert_eq!(blessed.drawing_move.as_deref(), Some("Rb1"));
    assert!(
        blessed.feedback.contains("only a draw"),
        "{}",
        blessed.feedback
    );

    let mut drawn = response();
    drawn.category = "draw".to_string();
    drawn.moves = vec![
        tb_move(
            serde_json::json!({"uci":"h1h2","san":"Kh2","category":"cursed-win","dtm":80,"dtz":110}),
        ),
        tb_move(serde_json::json!({"uci":"h1g1","san":"Kg1","category":"win","dtm":30,"dtz":30})),
    ];
    assert!(judge_move(&drawn, "h1h2", Goal::Draw).unwrap().keeps_result);
    assert!(!judge_move(&drawn, "h1g1", Goal::Draw).unwrap().keeps_result);
}

#[test]
fn an_unknown_mate_distance_is_not_a_mate_in_zero() {
    let mut before = response();
    before.moves = vec![
        tb_move(
            serde_json::json!({"uci":"a1a2","san":"Ra2","category":"loss","dtm":null,"dtz":-40}),
        ),
        tb_move(serde_json::json!({"uci":"a1e1","san":"Re1","category":"loss","dtm":-24,"dtz":-6})),
    ];
    assert_eq!(best_defence(&before).unwrap().uci, "a1e1");
    let slow = judge_move(&before, "a1a2", Goal::Win).unwrap();
    assert_eq!(slow.best_uci.as_deref(), Some("a1e1"));
    assert_eq!(slow.dtm_cost, None);
    assert_eq!(slow.dtz_cost, Some(34));
    assert!(!slow.feedback.contains("fastest"), "{}", slow.feedback);

    before.category = "loss".into();
    before.moves = vec![
        tb_move(serde_json::json!({"uci":"f3e3","san":"Ke3","category":"win","dtm":20,"dtz":4})),
        tb_move(serde_json::json!({"uci":"f3g3","san":"Kg3","category":"win","dtm":null,"dtz":30})),
    ];
    assert_eq!(best_defence(&before).unwrap().uci, "f3g3");

    // Nothing at all is known about the second move, so it is not the best one either way.
    before.moves[1].dtz = None;
    assert_eq!(best_defence(&before).unwrap().uci, "f3e3");
}

#[test]
fn a_best_move_chosen_by_dtz_is_not_called_the_fastest_win() {
    let mut before = response();
    before.moves = vec![
        tb_move(serde_json::json!({"uci":"a1e1","san":"Re1","category":"loss","dtm":-30,"dtz":-2})),
        tb_move(
            serde_json::json!({"uci":"a1b1","san":"Rb1","category":"loss","dtm":-10,"dtz":-10}),
        ),
        tb_move(
            serde_json::json!({"uci":"a1a2","san":"Ra2","category":"loss","dtm":null,"dtz":-20}),
        ),
    ];
    let judged = judge_move(&before, "a1e1", Goal::Win).unwrap();
    assert_eq!(judged.best_uci.as_deref(), Some("a1e1"));
    assert_eq!((judged.dtm_cost, judged.dtz_cost), (None, Some(0)));
    assert!(!judged.feedback.contains("fastest"), "{}", judged.feedback);

    // With every distance known the comparison stands.
    before.moves.pop();
    let judged = judge_move(&before, "a1e1", Goal::Win).unwrap();
    assert_eq!(judged.best_uci.as_deref(), Some("a1b1"));
    assert_eq!(judged.dtm_cost, Some(20));
}

#[test]
fn the_result_comes_before_the_distance() {
    let mut before = response();
    before.moves = vec![
        tb_move(
            serde_json::json!({"uci":"a1b1","san":"Rb1","category":"blessed-loss","dtm":-10,"dtz":-2}),
        ),
        tb_move(
            serde_json::json!({"uci":"a1e1","san":"Re1","category":"loss","dtm":-24,"dtz":-24}),
        ),
    ];
    assert_eq!(best_defence(&before).unwrap().uci, "a1e1");

    // A defender saved by the 50-move rule must not walk into a longer but real loss.
    before.category = "blessed-loss".into();
    before.moves = vec![
        tb_move(serde_json::json!({"uci":"f3e3","san":"Ke3","category":"win","dtm":90,"dtz":90})),
        tb_move(
            serde_json::json!({"uci":"f3g3","san":"Kg3","category":"cursed-win","dtm":60,"dtz":60}),
        ),
    ];
    assert_eq!(best_defence(&before).unwrap().uci, "f3g3");
    let held = judge_move(&before, "f3g3", Goal::Draw).unwrap();
    assert!(held.keeps_result);
    assert!(!held.feedback.contains("conversion"), "{}", held.feedback);
}
