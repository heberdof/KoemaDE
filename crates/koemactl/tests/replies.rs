//! What `koemactl` makes of Koema Comp's replies, with a socket that answers what the test wants.

#[path = "../../koema-shell/tests/short_dir/mod.rs"]
mod short_dir;

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
};

/// `koemactl toggle-tiling` against a socket that answers `reply` to it: its exit code, and what
/// it printed to the output and to the error output.
fn told(name: &str, reply: &'static str) -> (u8, String, String) {
    asked(name, "toggle-tiling", "{\"command\":\"toggle-tiling\"}\n", reply)
}

/// The same for the word `command`, which is to send the line `request`.
fn asked(name: &str, command: &str, request: &str, reply: &'static str) -> (u8, String, String) {
    let path = short_dir::fresh(name).join("koema-comp.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        stream.write_all(reply.as_bytes()).unwrap();
        request
    });
    let sent = request;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = koemactl::run(&[command.into()], Some(&path), &mut out, &mut err);
    assert_eq!(server.join().unwrap(), sent, "one line asked");
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn an_ok_is_printed_unless_it_is_null_and_anything_else_is_an_error() {
    assert_eq!(
        told("null", "{\"version\":1,\"ok\":null}\n"),
        (0, "".into(), "".into())
    );
    assert_eq!(
        told("object", "{\"version\":1,\"ok\":{\"window\":41}}\n"),
        (0, "{\"window\":41}\n".into(), "".into())
    );
    assert_eq!(
        told(
            "error",
            "{\"version\":1,\"error\":\"unknown command \\\"x\\\"\"}\n"
        ),
        (1, "".into(), "koemactl: unknown command \"x\"\n".into())
    );
    let (code, out, err) = told("version", "{\"version\":2,\"ok\":null}\n");
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("version 2"), "{err}");
    let (code, _, err) = told("garbage", "not json\n");
    assert_eq!(code, 1);
    assert!(err.contains("not JSON"), "{err}");
    // Koema Comp closed the connection without a word
    let (code, _, err) = told("silence", "");
    assert_eq!(code, 1);
    assert!(err.contains("without a reply"), "{err}");
}

/// `subscribe` prints the reply and each line after it, and ends when Koema Comp closes.
#[test]
fn subscribe_prints_every_line_until_koema_comp_closes_and_a_refusal_is_an_error() {
    let events = "{\"query\":\"events\"}\n";
    let lines = "{\"version\":1,\"ok\":{\"windows\":[]}}\n{\"version\":1,\"event\":\"focus\"}\n";
    assert_eq!(
        asked("subscribe", "subscribe", events, lines),
        (0, lines.into(), "".into())
    );
    let refused = "{\"version\":1,\"error\":\"there are already 8 subscribers of the events\"}\n";
    assert_eq!(
        asked("refused", "subscribe", events, refused),
        (
            1,
            "".into(),
            "koemactl: there are already 8 subscribers of the events\n".into()
        )
    );
    let (code, out, err) = asked("subscribe-silence", "subscribe", events, "");
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("without a reply"), "{err}");
    let (code, _, err) = asked(
        "subscribe-version",
        "subscribe",
        events,
        "{\"version\":2,\"ok\":{}}\n",
    );
    assert_eq!(code, 1);
    assert!(err.contains("version 2"), "{err}");
}

#[test]
fn the_help_in_english_uses_the_english_word_for_a_workspace() {
    for args in [vec![], vec!["--help".to_owned()]] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(koemactl::run(&args, None, &mut out, &mut err), 0);
        let help = String::from_utf8(out).unwrap();
        let left: Vec<&str> = help
            .lines()
            .filter(|line| line.contains("Trabalho") || line.contains("Área"))
            .collect();
        assert!(left.is_empty(), "{left:#?}");
        assert!(help.contains("in the active Workspace"));
    }
}
