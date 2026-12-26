//! Example state files of the Suspensão das atualizações, as the package `koema-suspensao` keeps them.

use std::{os::unix::fs::symlink, path::Path};

/// Motivos as long as one may be, in Portuguese, English and Spanish.
pub const LONG: [&str; 3] = [
    "Uma atualização recente do sistema pode fazer o computador não iniciar depois de reiniciado, porque uma peça que prepara a partida deixou de ser compatível com a versão nova do kernel. O defeito atinge todos os computadores com o KoemaOS, com qualquer placa de vídeo, e já está sendo corrigido.",
    "A recent system update can keep the computer from starting after it is restarted, because a part that prepares the startup is no longer compatible with the new version of the kernel. The fault affects every computer that runs KoemaOS, with any graphics card at all, and we are working on a repair.",
    "Una actualización reciente del sistema puede hacer que el equipo no arranque después de reiniciarlo, porque una pieza que prepara el arranque dejó de ser compatible con la nueva versión del kernel. El fallo afecta a todos los equipos con KoemaOS, con cualquier tarjeta gráfica, y ya se corrige.",
];

/// The Motivo of most tests.
pub const REASON: &str = "Uma atualização recente pode fazer o computador não iniciar.";

fn now() -> i64 {
    glib::real_time() / 1_000_000
}

fn text(at: i64) -> String {
    let time = glib::DateTime::from_unix_utc(at).unwrap();
    time.format("%Y-%m-%dT%H:%M:%SZ").unwrap().to_string()
}

/// A suspension signed at `signed` that holds until `until`, in seconds since 1970.
pub fn suspended_at(signed: i64, until: i64, reasons: [&str; 3]) -> String {
    format!(
        "formato=1\nestado=suspenso\nassinado={}\nvale-ate={}\nmotivo.pt-br={}\nmotivo.en={}\nmotivo.es={}\n",
        text(signed),
        text(until),
        reasons[0],
        reasons[1],
        reasons[2],
    )
}

/// One in force: signed an hour ago, for a week.
pub fn suspended(reasons: [&str; 3]) -> String {
    let signed = now() - 3600;
    suspended_at(signed, signed + 7 * 24 * 3600, reasons)
}

pub fn expired() -> String {
    let signed = now() - 8 * 24 * 3600;
    suspended_at(signed, signed + 7 * 24 * 3600, [REASON; 3])
}

/// One whose time ran out `ago` seconds ago.
#[allow(dead_code)]
pub fn ended(ago: i64) -> String {
    let until = now() - ago;
    suspended_at(until - 3600, until, [REASON; 3])
}

pub fn released() -> String {
    format!("formato=1\nestado=liberado\nassinado={}\n", text(now() - 60))
}

/// Keeps `text` as the state `path`, the way the package's `buscar` does: the state is a link that
/// never changes, through the link `atual`, to a file in a folder of its own; the new folder is made
/// whole, and one rename of `atual` puts it in place.
pub fn write(path: &Path, text: impl AsRef<[u8]>) {
    let folder = path.parent().unwrap();
    std::fs::create_dir_all(folder).unwrap();
    let current = std::fs::read_link(folder.join("atual")).unwrap_or_default();
    let mut number = 0;
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        let Some(pair) = name.strip_prefix(".par.") else { continue };
        number = number.max(pair.parse().unwrap());
        if Path::new(&name) != current {
            std::fs::remove_dir_all(entry.path()).unwrap();
        }
    }
    let name = format!(".par.{}", number + 1);
    let new = folder.join(&name);
    std::fs::create_dir(&new).unwrap();
    let file = new.join("atualizacoes");
    std::fs::write(&file, text).unwrap();
    if !path.is_symlink() {
        let _ = std::fs::remove_file(path);
        symlink("atual/atualizacoes", path).unwrap();
    }
    std::fs::File::open(&file).unwrap().sync_all().unwrap();
    symlink(&name, new.join("atual")).unwrap();
    std::fs::rename(new.join("atual"), folder.join("atual")).unwrap();
}

const DAY: i64 = 24 * 60 * 60;

/// A state file, and whether the updates are suspended by it, for the hook as for the screens.
pub struct Case {
    /// The rule of the package's `formato` it is about.
    pub rule: &'static str,
    pub what: &'static str,
    pub text: String,
    pub in_force: bool,
}

/// State files around every rule of the package's `formato`, at the moment `now`.
#[allow(dead_code)]
pub fn cases(now: i64) -> Vec<Case> {
    let signed = now - 3600;
    let good = suspended_at(signed, signed + 7 * DAY, ["não inicia", "does not start", "no arranca"]);
    let reason = |reason: &str| suspended_at(signed, signed + DAY, ["não inicia", reason, "no arranca"]);
    let mut cases = Vec::new();
    let mut case = |rule, what, text: String, in_force| cases.push(Case { rule, what, text, in_force });

    case("future", "signed two days ahead", suspended_at(now + 2 * DAY, now + 5 * DAY, [REASON; 3]), false);
    case("future", "signed half a day ahead", suspended_at(now + DAY / 2, now + 5 * DAY, [REASON; 3]), true);
    case("time", "in force", good.clone(), true);
    case("time", "over a minute ago", suspended_at(now - DAY, now - 60, [REASON; 3]), false);
    case("seven days", "a week", suspended_at(signed, signed + 7 * DAY, [REASON; 3]), true);
    case("seven days", "a second more", suspended_at(signed, signed + 7 * DAY + 1, [REASON; 3]), false);
    case("order", "ends as it is signed", suspended_at(now + 60, now + 60, [REASON; 3]), false);
    case("order", "ends before it is signed", suspended_at(now + 120, now + 60, [REASON; 3]), false);

    case("format", "another", good.replace("formato=1", "formato=2"), false);
    case("format", "a space after it", good.replace("formato=1", "formato=1 "), false);
    case("state", "one it does not know", good.replace("=suspenso", "=talvez"), false);
    case("state", "released", released(), false);

    for key in ["formato", "estado", "assinado", "vale-ate", "motivo.pt-br", "motivo.en", "motivo.es"] {
        let without = good.lines().filter(|line| !line.starts_with(key)).map(|line| format!("{line}\n")).collect();
        case("keys", key, without, false);
    }
    case("keys", "one more", format!("{good}novidade=1\n"), false);
    case("keys", "one twice", format!("{good}motivo.en=does not start\n"), false);
    case("keys", "a line that is none", format!("{good}<html>\n"), false);
    case("keys", "an empty line inside", good.replace("estado=", "\nestado="), false);
    case("keys", "a space before one", good.replace("estado=", " estado="), false);
    case("keys", "empty lines at the end", format!("{good}\n\n"), true);
    case("keys", "no end of line", good.trim_end().to_owned(), true);
    case("keys", "nothing at all", String::new(), false);

    let date = text(signed);
    case("dates", "in words", good.replace(&date, "yesterday"), false);
    case("dates", "without the zone", good.replace(&date, date.trim_end_matches('Z')), false);
    case("dates", "another zone", good.replace(&date, &date.replace('Z', "+00:00")), false);
    case("dates", "a space for the T", good.replace(&date, &date.replace('T', " ")), false);
    case("dates", "without its marks", good.replace(&date, "0020261224T203000Z "), false);
    case("dates", "a week date", good.replace(&date, "2026-W52-4T20:30:00Z"), false);
    case("dates", "a day of the year", good.replace(&date, "2026-358T20:30:00.0Z"), false);
    case("dates", "a month that is none", good.replace(&date, "2026-13-24T20:30:00Z"), false);
    case("dates", "a day that is none", good.replace(&date, "2026-02-30T20:30:00Z"), false);

    let until = text(signed + 7 * DAY);
    case("dates", "an end in words", good.replace(&until, "tomorrow"), false);
    case("dates", "an end without the zone", good.replace(&until, until.trim_end_matches('Z')), false);
    case("dates", "an end on a day that is none", good.replace(&until, "2026-02-30T20:30:00Z"), false);

    case("controls", "a return at the end of the lines", good.replace('\n', "\r\n"), false);
    case("controls", "a tab", reason("does\tnot start"), false);
    case("controls", "a bell", reason("does\u{7}not start"), false);
    case("controls", "a delete", reason("does\u{7f}not start"), false);

    case("empty Motivo", "nothing", reason(""), false);
    case("empty Motivo", "spaces", reason("   "), false);
    for (what, reasons) in [
        ("in Portuguese", ["\u{202e}não inicia", "does not start", "no arranca"]),
        ("in Spanish", ["não inicia", "does not start", "no\u{2028} arranca"]),
        ("none in Portuguese", ["", "does not start", "no arranca"]),
        ("none in Spanish", ["não inicia", "does not start", " "]),
    ] {
        case("other Motivos", what, suspended_at(signed, signed + DAY, reasons), false);
    }
    case("long Motivo", "300 letters", reason(&"ã".repeat(300)), true);
    case("long Motivo", "301 letters", reason(&"ã".repeat(301)), false);
    for (what, letter) in [
        ("a control of the second set", '\u{85}'),
        ("the last of them", '\u{9f}'),
        ("a line separator", '\u{2028}'),
        ("a paragraph separator", '\u{2029}'),
        ("a turn of direction", '\u{202a}'),
        ("the last of them", '\u{202e}'),
        ("an isolate", '\u{2066}'),
        ("the last of them", '\u{2069}'),
        ("a left-to-right mark", '\u{200e}'),
        ("a right-to-left mark", '\u{200f}'),
        ("an Arabic letter mark", '\u{61c}'),
    ] {
        case("letters of the Motivo", what, reason(&format!("does {letter}not start")), false);
    }
    case("letters of the Motivo", "plain ones, with signs and an equals", reason("«a» = b · c… <b>&"), true);
    case("letters of the Motivo", "the neighbours of the refused", reason("a\u{a0}\u{2027}\u{202f}\u{2065}\u{200d}b"), true);
    cases
}
