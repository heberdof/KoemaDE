//! Which of the KoemaDE's own programs another of them starts. Nothing is started.

use koema_config::own_program::beside_or_installed;
use koema_shell::own_program::word;
use std::path::Path;

#[test]
fn a_program_of_ours_is_the_one_beside_or_the_installed_one() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("own-program");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("koema-shell");
    for name in ["koema-painel", "koema-loja", "koema-appimage-abrir"] {
        // a full path, never looked for in the `PATH`
        assert_eq!(
            beside_or_installed(Some(&exe), name),
            Path::new("/usr/bin").join(name)
        );
        std::fs::write(dir.join(name), "").unwrap();
        assert_eq!(
            beside_or_installed(Some(&exe), name),
            dir.join(name),
            "as after `cargo build`"
        );
        // a program that cannot tell where it is: not the current folder's, nor the bare name
        assert_eq!(beside_or_installed(None, name), Path::new("/usr/bin").join(name));
    }
    assert!(
        Path::new("Cargo.toml").is_file(),
        "the test runs in the folder of its package"
    );
    assert_eq!(
        beside_or_installed(Some(Path::new("koema-shell")), "Cargo.toml"),
        Path::new("/usr/bin/Cargo.toml")
    );
}

#[test]
fn a_build_folder_of_any_name_is_one_word_of_the_command_line() {
    assert_eq!(word(Path::new("/usr/bin/koema-painel")), "/usr/bin/koema-painel");
    assert_eq!(
        word(Path::new("/a b/50%/koema-painel")),
        "'/a b/50%%/koema-painel'"
    );
}

/// What a string that names a program may be, by what is written just before it. Anything else fails
/// the test below, and is to be read before it is added here: `format!`, `Command::new` and a constant
/// that ends up in one never are.
const NOT_A_START: &[&str] = &[
    // the rule itself: beside, else `/usr/bin`
    "own_program(",
    "own_program::command(",
    // joined to a folder, never started alone
    "with_file_name(",
    // catalogues, PAM, the journal, style classes, packages, caches and the name told to web servers
    "textdomain(",
    "bind_textdomain_codeset(",
    "TEXT_DOMAIN: &str =",
    "SERVICE: &str =",
    "JOURNAL_STREAM_SOCKET),",
    "css_class(",
    "package_version(root,",
    "\"koemaos\",",
    "user_cache_dir().join(",
    "user_agent:",
    "Client::plain(",
    "Client::plain_to(",
    // texts for a person
    "gettext(",
    "eprintln!(",
    ".expect(",
    "write!(out,",
    "let body = (",
];

/// `source` without its comments and its unit tests, which start what they like: they are the end of
/// each file. A quote as a character is blanked, for [`texts`].
fn code(source: &str) -> String {
    let source = source.split("#[cfg(test)]\nmod ").next().unwrap();
    let code: Vec<_> = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    code.join("\n").replace("'\"'", "' '").replace("'\\\"'", "' '")
}

/// Where each string of `code` is, without its quotes.
fn texts(code: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut rest = 0;
    while let Some(open) = code[rest..].find('"').map(|at| rest + at) {
        let text = open + 1;
        let end = if code[..open].ends_with("r#") {
            code[text..].find("\"#").map(|at| text + at)
        } else {
            let mut escaped = false;
            code[text..].char_indices().find_map(|(at, c)| {
                let ends = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                ends.then_some(text + at)
            })
        };
        let Some(end) = end else { break };
        found.push(text..end);
        rest = end + 1;
    }
    found
}

/// Whether what is written before the string at `text` is one of `contexts`.
fn after(code: &str, text: &std::ops::Range<usize>, contexts: &[&str]) -> bool {
    let before = code[..text.start - 1].trim_end_matches(['r', '#']).trim_end();
    contexts.iter().any(|context| before.ends_with(context))
}

/// The strings of `source` that name one of `names` by its bare name, as a word (`koema-loja`,
/// `exec koema-loja --x`, `Exec=koema-loja`), and are not one of [`NOT_A_START`].
fn bare_names(source: &str, names: &[String]) -> Vec<String> {
    let code = code(source);
    let word = |c: char| c.is_whitespace() || "'\"\\;&|()=".contains(c);
    (texts(&code).into_iter())
        .filter(|text| {
            code[text.clone()]
                .split(word)
                .any(|said| names.iter().any(|name| name == said))
        })
        .filter(|text| !after(&code, text, NOT_A_START))
        .map(|text| code[text].to_owned())
        .collect()
}

/// The calls that start the program, or the command line, given first.
const STARTS: &[&str] = &[
    "Command::new(",
    "Subprocess::new(",
    "Subprocess::newv(",
    "create_from_commandline(",
    "spawn_command_line_async(",
    "spawn_command_line_sync(",
    "launch_command(",
    "spawn(",
];

/// The programs still started by a bare name, each where it is and why. The person's own `PATH` is
/// what a planted one needs, and it then has what the person has already.
const STILL_OPEN: &[(&str, &str, &str)] = &[
    (
        "koema-comp/src/main.rs",
        "systemctl",
        "the person's own manager: no password, nothing privileged",
    ),
    (
        "koema-comp/src/main.rs",
        "dbus-update-activation-environment",
        "is given the session's variables only",
    ),
    (
        "koema-comp/src/logind.rs",
        "systemd-ac-power",
        "says whether the machine is plugged in",
    ),
    (
        "koema-loja/src/opening.rs",
        "sh",
        "keeps what an app wrote when it failed; its script names head, tee and cat",
    ),
    (
        "smithay/examples/minimal.rs",
        "weston-terminal",
        "an example, which is never built",
    ),
];

/// Where `code` ends the piece that starts at `from`: the first of `ends` that is in no string and in no
/// bracket opened after `from`.
fn piece<'a>(code: &'a str, texts: &[std::ops::Range<usize>], from: usize, ends: &[char]) -> &'a str {
    let mut depth = 0;
    for (at, c) in code[from..].char_indices().map(|(at, c)| (from + at, c)) {
        if texts.iter().any(|text| text.contains(&at)) {
            continue;
        }
        if depth == 0 && ends.contains(&c) {
            return &code[from..at];
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return &code[from..at];
        }
    }
    &code[from..]
}

/// The constants of `source` that are a string, by name.
fn constants(source: &str) -> Vec<(String, String)> {
    let code = code(source);
    let texts = texts(&code);
    (code.match_indices("const ").chain(code.match_indices("static ")))
        .filter_map(|(at, word)| {
            let whole = piece(&code, &texts, at + word.len(), &[';']);
            let (name, value) = whole.split_once(": &str =")?;
            Some((name.to_owned(), value.trim().trim_matches('"').to_owned()))
        })
        .collect()
}

/// The programs `source` starts by a text with no `/` in it: written in the call, or in what the name
/// given to the call is made from, in the same file or as one of `constants`.
fn bare_starts(source: &str, constants: &[(String, String)]) -> Vec<String> {
    let code = code(source);
    let texts = texts(&code);
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    // the first word of each string of a piece, if it can be a program
    let programs = |piece: &str| -> Vec<String> {
        let start = piece.as_ptr() as usize - code.as_ptr() as usize;
        let inside = texts
            .iter()
            .filter(|text| start <= text.start && text.end <= start + piece.len());
        inside
            .filter(|text| {
                !after(&code, text, NOT_A_START)
                    && !after(&code, text, &["test_var!(", "var(", "var_os(", "var_os(\n"])
            })
            .filter_map(|text| code[text.clone()].split_whitespace().next())
            .filter(|word| !word.contains('/') && !word.starts_with(['-', '{']))
            .map(str::to_owned)
            .collect()
    };
    let mut found = Vec::new();
    for call in STARTS {
        for (at, _) in code.match_indices(call) {
            if code[..at].ends_with(is_name) || texts.iter().any(|text| text.contains(&at)) {
                continue;
            }
            let given = piece(&code, &texts, at + call.len(), &[',']);
            // a thread, or a task
            if given.trim_start().starts_with('|') || given.trim_start().starts_with("move ") {
                continue;
            }
            let written = programs(given);
            // `p.as_str()` is about `p`, and so is `OsStr::new(&p)`
            let mut path = given.trim().trim_start_matches(['&', '*', '[']);
            loop {
                let end = path
                    .find(|c: char| !is_name(c) && c != '.' && c != ':')
                    .unwrap_or(path.len());
                let (said, rest) = path.split_at(end);
                path = said;
                let Some(inside) = rest.strip_prefix('(') else {
                    break;
                };
                if let Some((receiver, _)) = said.rsplit_once('.') {
                    path = receiver;
                    break;
                }
                if !said.contains("::") {
                    break;
                }
                path = inside.trim_start().trim_start_matches(['&', '*', '[']);
            }
            let name = path.rsplit(['.', ':']).next().unwrap();
            if !written.is_empty() || name.is_empty() {
                found.extend(written);
                continue;
            }
            found.extend(
                constants
                    .iter()
                    .filter(|(have, value)| have == name && !value.contains('/'))
                    .map(|(_, value)| value.clone()),
            );
            for (before, ends) in [("let ", &[';'][..]), ("let mut ", &[';']), ("", &[',', ';'])] {
                for (defined, _) in code.match_indices(&format!("{before}{name}")) {
                    let rest = defined + before.len() + name.len();
                    // a variable, or a field given its value
                    let value = match before {
                        "" => code[rest..].starts_with(": ") && !code[..defined].ends_with(is_name),
                        _ => !code[rest..].starts_with(is_name),
                    };
                    if value {
                        found.extend(programs(piece(&code, &texts, rest, ends)));
                    }
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The Rust sources of the packages and of the copy of Smithay (`crates/*/src`, `vendor/`).
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize().unwrap();
    let root = root.ancestors().nth(2).unwrap();
    let mut folders: Vec<_> = (std::fs::read_dir(root.join("crates")).unwrap())
        .map(|krate| krate.unwrap().path().join("src"))
        .collect();
    folders.push(root.join("vendor"));
    let mut sources = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                sources.push((
                    path.display().to_string(),
                    std::fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }
    sources
}

/// No program is started by a text with no `/`, which the `PATH` would choose, but those of
/// [`STILL_OPEN`]: that list is what is open.
///
/// Not read: `alvor/`, which starts `/usr/bin/bash` to isolate its thumbnails, and nothing else; `onda/`,
/// `fotos/`, `iso/`, the shell scripts, the `.desktop` files (they have a test of their own), the tests.
/// Not seen: a name that comes from another function, from a `match`, or from another file and is not a
/// constant; the command inside the arguments of a shell; a setting (`-c`, `$TERMINAL`, an app's
/// `.desktop`).
#[test]
fn no_source_starts_a_program_by_a_name_the_path_would_choose() {
    let constants_of_all = [
        ("TOOL".to_owned(), "pkexec".to_owned()),
        ("FIXED".to_owned(), "/usr/bin/nice".to_owned()),
    ];
    for (spelled, program) in [
        (r#"Command::new("pkexec")"#, "pkexec"),
        ("Command::new(\n    \"pkexec\",\n)", "pkexec"),
        (r#"gio::Subprocess::newv(&["pw-top".as_ref()], flags)"#, "pw-top"),
        (
            r#"let argv = [OsStr::new("pw-top"), "-b".as_ref()]; gio::Subprocess::newv(&argv, flags)"#,
            "pw-top",
        ),
        (
            r#"AppInfo::create_from_commandline("foot -e top", None, NONE)"#,
            "foot",
        ),
        (r#"launch_command(&format!("foot {page}"))"#, "foot"),
        ("Command::new(sandbox::TOOL)", "pkexec"),
        (
            r#"let c = c.unwrap_or_else(|| "foot".into()); Command::new(c)"#,
            "foot",
        ),
        (
            r#"let p = String::from("foot"); Command::new(p.as_str())"#,
            "foot",
        ),
        (
            r#"let p = String::from("foot"); Command::new(&p.clone())"#,
            "foot",
        ),
        (
            r#"let p = Path::new("foot"); Command::new(p.to_string_lossy().as_ref())"#,
            "foot",
        ),
        (
            r#"let p = "foot"; gio::Subprocess::newv(&[OsStr::new(p)], flags)"#,
            "foot",
        ),
        (r#"let p = "foot"; Command::new(OsStr::new(&p))"#, "foot"),
        (
            r#"Self { program: "orca".into(), } fn go(&self) { Command::new(self.program.as_os_str()); }"#,
            "orca",
        ),
        (
            r#"Self { program: "orca".into(), } fn go(&self) { Command::new(&self.program); }"#,
            "orca",
        ),
    ] {
        assert_eq!(bare_starts(spelled, &constants_of_all), [program], "{spelled}");
    }
    for spelled in [
        r#"Command::new("/usr/bin/pkexec").arg("koema")"#,
        r#"Command::new(FIXED)"#,
        r#"Command::new(Path::new("/usr/bin").join(program))"#,
        r#"let c = own_program::command("koema-loja", "--x"); launch_command(&c)"#,
        r#"thread::spawn(move || work("name"))"#,
        // not seen, as the test says: the name comes from another function
        r#"fn go(p: &str) { Command::new(p); } fn all() { go("foot"); }"#,
    ] {
        assert_eq!(
            bare_starts(spelled, &constants_of_all),
            Vec::<String>::new(),
            "{spelled}"
        );
    }

    let sources = sources();
    assert!(
        sources
            .iter()
            .any(|(path, _)| path.ends_with("xwayland/xserver.rs")),
        "the copy of Smithay is read"
    );
    let constants: Vec<_> = sources.iter().flat_map(|(_, text)| constants(text)).collect();
    let mut open: Vec<_> = STILL_OPEN
        .iter()
        .map(|(file, program, _)| (*file, *program))
        .collect();
    let mut left = Vec::new();
    for (path, text) in &sources {
        for program in bare_starts(text, &constants) {
            match STILL_OPEN
                .iter()
                .find(|(file, name, _)| path.ends_with(file) && *name == program)
            {
                Some((file, name, _)) => open.retain(|known| known != &(*file, *name)),
                None => left.push(format!("{path}: {program}")),
            }
        }
    }
    assert!(left.is_empty(), "{left:#?}");
    assert!(open.is_empty(), "closed, and still in the list: {open:#?}");
}

/// Every program of ours is started by [`koema_shell::own_program`], and the three the Widgets start by their
/// full path: no source has its bare name but as [`NOT_A_START`]
/// says. The sources are read, so what this build leaves out is read too.
#[test]
fn no_source_starts_a_program_of_ours_by_its_bare_name() {
    let names = ["koema-loja".to_owned()];
    for spelled in [
        r#"Command::new("koema-loja")"#,
        r#"fn loja() -> String { "koema-loja".into() }"#,
        r#"const LOJA: &str = "koema-loja";"#,
        r#"format!("koema-loja --aplicativo {id}")"#,
        r##"let quote = '"'; run(r#"sh -c "exec koema-loja""#)"##,
        "vec![\n    // the shop\n    \"koema-loja\".into()]",
        r#"out += "Exec=koema-loja\n""#,
    ] {
        assert_eq!(bare_names(spelled, &names).len(), 1, "{spelled}");
    }
    assert!(
        bare_names(
            r#"own_program("koema-loja"); "/usr/bin/koema-loja"; "koema-loja: erro""#,
            &names
        )
        .is_empty()
    );

    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let entries = |folder: &Path| -> Vec<_> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .collect()
    };
    let mut names: Vec<String> = ["pw-dump", "pw-cli", "ddcutil"].map(String::from).into();
    for krate in entries(&crates) {
        let source = krate.join("src");
        // nothing starts `koemactl`, and texts name it
        if source.join("main.rs").is_file() && !krate.ends_with("koemactl") {
            names.push(
                krate
                    .canonicalize()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into(),
            );
        }
        names.extend(
            entries(&source.join("bin"))
                .iter()
                .map(|bin| bin.file_stem().unwrap().to_string_lossy().into()),
        );
    }
    for name in [
        "koema-comp",
        "koema-shell",
        "koema-lock",
        "koema-login",
        "koema-painel",
        "koema-loja",
        "koema-appimage-abrir",
    ] {
        assert!(names.iter().any(|found| found == name), "{name}");
    }
    let left: Vec<_> = (sources().iter())
        .flat_map(|(path, text)| {
            bare_names(text, &names)
                .into_iter()
                .map(move |said| format!("{path}: {said}"))
        })
        .collect();
    assert!(left.is_empty(), "{left:#?}");
}
