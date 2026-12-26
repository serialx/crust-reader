#![forbid(unsafe_code)]
use super::*;
use xp_ui::catalog::state::{State, AUTH, NO_TOKEN, PLUGINS, POLL_AUTH};
use xp_ui::model::{Input, BACK};

fn paths(json: &[u8]) -> Paths {
    Paths::read(Value::parse(json, MAX_DEPTH).unwrap()).unwrap()
}

const CODES: &[u8] = br#"{"user_code":"AB","device_code":"CD"}"#;

#[test]
fn schedule_wraps_and_back_wins_on_the_due_frame() {
    let paths = paths(b"{}");
    let mut times = [u32::MAX - 1001, u32::MAX - 1000].into_iter();
    let (challenge, first) =
        Challenge::begin(&paths, Ok((200, CODES)), || times.next().unwrap()).unwrap();
    assert_eq!(first, 3999);
    assert!(challenge.verify.is_empty());
    assert_eq!(challenge.schedule(|| 898998), Err(Failure::Authentication));
    let mut state = State::new(PLUGINS, -1, 0);
    state.set_mode(AUTH);
    state.auth_next_poll_ms = first;
    let mut input = Input {
        now_ms: 3998,
        ..Input::default()
    };
    assert_eq!(state.update(input, 0, false, 0).kind, 0);
    input.now_ms += 1;
    assert_eq!(state.update(input, 0, false, 0).kind, POLL_AUTH);
    input.released = BACK;
    assert_ne!(state.update(input, 0, false, 0).kind, POLL_AUTH);
    assert_eq!(state.mode, NO_TOKEN);
}

#[test]
fn mapped_codes_minimums_and_save_before_browse() {
    let paths = paths(br#"{"code_path":"codes.0","verify_url_path":"url","device_code_path":"codes.1","interval_path":"i","expires_path":"ttl","token_path":"saved.key","error_path":"msg"}"#);
    let body = br#"{"codes":[-17,"x\u0000y"],"url":"https:\/\/example.invalid","i":2,"ttl":1}"#;
    let (mut challenge, first) = Challenge::begin(&paths, Ok((201, body)), || 42).unwrap();
    assert_eq!(first, 3042);
    assert_eq!(challenge.user, b"-17");
    assert_eq!(challenge.device, b"x");
    assert_eq!(challenge.verify, b"https://example.invalid");
    assert_eq!(challenge.schedule(|| first), Ok(6042));
    assert_eq!(
        challenge.receive(
            &paths,
            Ok((400, br#"{"msg":"slow_down"}"#)),
            |_| unreachable!()
        ),
        Ok(Outcome::Pending)
    );
    assert_eq!(challenge.schedule(|| 6042), Ok(14042));
    assert_eq!(challenge.schedule(|| 60042), Err(Failure::Authentication));
    // A decoded token takes priority over the error even on an HTTP error.
    let both = br#"{"saved":{"key":-0},"msg":"access_denied"}"#;
    for saved in [false, true] {
        let mut writes = 0;
        let outcome = challenge.receive(&paths, Ok((403, both)), |value| {
            assert_eq!(value, b"0");
            writes += 1;
            saved
        });
        assert_eq!(writes, 1);
        assert_eq!(
            outcome,
            if saved {
                Ok(Outcome::StartBrowse)
            } else {
                Err(Failure::Authentication)
            }
        );
    }
}

#[test]
fn transient_failures_do_not_extend_the_deadline() {
    let paths = paths(b"{}");
    for (status, body) in [
        (500, CODES),
        (200, b"{" as &[u8]),
        (200, br#"{"user_code":"AB"}"#),
    ] {
        assert!(matches!(
            Challenge::begin(&paths, Ok((status, body)), || unreachable!()),
            Err(Failure::Authentication)
        ));
    }
    assert!(matches!(
        Challenge::begin(&paths, Err(Failure::Refused), || unreachable!()),
        Err(Failure::Refused)
    ));
    let (mut challenge, _) = Challenge::begin(&paths, Ok((200, CODES)), || 0).unwrap();
    for (status, body) in [
        (-1, br#"{"access_token":"ignored"}"# as &[u8]),
        (401, b"{"),
        (400, br#"{"error":"authorization_pending"}"#),
        (200, br#"{"error":"other"}"#),
    ] {
        assert_eq!(
            challenge.receive(&paths, Ok((status, body)), |_| unreachable!()),
            Ok(Outcome::Pending)
        );
    }
    assert_eq!(challenge.schedule(|| 900000), Err(Failure::Authentication));
    assert_eq!(
        challenge.receive(&paths, Err(Failure::Refused), |_| unreachable!()),
        Err(Failure::Refused)
    );
    for body in [
        br#"{"error":"expired_token"}"# as &[u8],
        br#"{"error":"access_denied"}"#,
    ] {
        assert_eq!(
            challenge.receive(&paths, Ok((400, body)), |_| unreachable!()),
            Err(Failure::Authentication)
        );
    }
}
