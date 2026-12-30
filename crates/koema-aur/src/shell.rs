//! What bash takes for a comment, for text in quotes and for code in a script, read without running anything.
//! From where it stops following bash (`Reader::lose`) no text is a comment nor data, and every rule looks at it; when a
//! text ends inside something still open, or closes a parenthesis that nothing opened, that is so from its beginning. It stops at:
//! - `$[ ]`, `${ command; }`, `$$` before a quote or a bracket, `<((` and `>((`;
//! - a single quote inside `"${ }"`; a quote, a backslash or a loose `#` inside `(( ))`, and a `((` that turns out to be
//!   two parentheses of commands;
//! - a `[` inside a word and a pattern such as `@( )`, with a blank, a quote or a `#` in them;
//! - `=~` with a `(` or a `|` and, on the rest of the line, a `#`, a quote or a backslash, or with something still open
//!   at the end of the line;
//! - `case` inside parentheses, and a backslash in an array inside them;
//! - a here-document whose word is not plain or quoted text, or that waits for its lines when a line ends inside
//!   something else;
//! - a null byte, `alias`, `expand_`, `BASH_ALIASES`, `posix` and `POSIXLY_CORRECT`, anywhere: from the beginning.
//!
//! What it cannot see:
//! - an alias whose name is put together by the script (`${a}as`, `eval`), where neither what turns the aliases on is
//!   written whole: also in a script that `sh` runs, which has them on from the beginning;
//! - what a file that the script reads changes in the shell.
//!
//! And a file that runs and says no language, by its name or its first line, is not read here at all: no line of it is
//! a comment, but a command with quotes or a backslash in its name (`c\url`) is not known for what it is.

/// What a byte is to bash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    /// Code, the marks of substitutions and what is inside them included.
    Plain,
    /// In quotes, after a backslash or in a here-document: the letter itself.
    Literal,
    /// The quotes, and the backslash that protects a letter.
    Mark,
    /// A backslash at the end of a line, and that end: the two lines are one.
    Join,
    /// The same where it is not known whether that is what it does: the second line may also stand on its own.
    MayJoin,
    Comment,
}

pub(crate) struct Reading {
    /// Of each byte.
    pub class: Vec<Class>,
    /// Of each line, whether it begins inside something (a string, a substitution, an array, a here-document).
    pub open: Vec<bool>,
    /// Where the reading stopped following bash; the length of the text when it did not.
    pub lost: usize,
}

enum Inside {
    /// `word`: what comes after the parenthesis goes on the same word.
    Paren { word: bool, array: bool },
    Double,
    /// `${`, with whether it is in double quotes.
    Param(bool),
    /// `((`, with the parentheses open in it.
    Sum { word: bool, depth: usize },
}

struct HereDoc {
    end: Vec<u8>,
    tabs: bool,
    quoted: bool,
    depth: usize,
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
    class: Vec<Class>,
    open: Vec<bool>,
    inside: Vec<Inside>,
    docs: Vec<HereDoc>,
    /// Whether the letter before is of the same word: a `#` begins no comment then.
    word: bool,
    /// The byte before, joins apart.
    before: u8,
    /// Up to where the rest of a line was seen to have no pattern that is not followed.
    plain_until: usize,
    lost: bool,
    /// The `case` open, and whether a parenthesis closed that nothing opened.
    cases: usize,
    broken: bool,
}

const BREAKS: &[u8] = b" \t\n;&|<>()";

/// Reads `text` as bash would.
pub(crate) fn read(text: &str) -> Reading {
    let b = text.as_bytes();
    let mut r = Reader { b, i: 0, class: Vec::with_capacity(b.len()), open: vec![false], inside: Vec::new(), docs: Vec::new(), word: false, before: b'\n', plain_until: 0, lost: false, cases: 0, broken: false };
    // bash throws a null byte away before it reads the line; an alias may stand for half a string
    r.lost = b.contains(&0) || has_alias(b);
    while r.i < b.len() && !r.lost && !r.broken {
        r.step();
    }
    let lost = match (r.lost, r.inside.is_empty() && !r.broken) {
        // a mark was taken for another somewhere: nothing of it is to be trusted
        (_, false) if !r.lost => 0,
        (true, _) => r.i.min(b.len()),
        _ => b.len(),
    };
    if lost < b.len() {
        // the line where it happened included
        let line = text[..lost].matches('\n').count();
        r.class.truncate(lost);
        r.open.truncate(line);
        r.open.push(true);
        for at in lost..b.len() {
            r.class.push(if joins(b, at) { Class::MayJoin } else { Class::Plain });
            if b[at] == b'\n' {
                r.open.push(true);
            }
        }
    }
    Reading { class: r.class, open: r.open, lost }
}

/// Whether the byte is of a backslash that ends a line, or the end of that line.
fn joins(b: &[u8], at: usize) -> bool {
    let last = if b[at] == b'\n' { at.checked_sub(1) } else { (b.get(at + 1) == Some(&b'\n')).then_some(at) };
    last.is_some_and(|last| b[..=last].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 1)
}

/// Whether something may be open at the end of what follows a `=~` on its line, so that the pattern goes on in the next.
fn may_go_on(line: &[u8]) -> bool {
    // which marks a backslash takes the meaning from is not followed
    if line.contains(&b'\\') && line.iter().any(|c| b"'\"`{(".contains(c)) {
        return true;
    }
    let (mut quote, mut braces, mut groups, mut at) = (None, 0, 0, 0);
    while let Some(c) = line.get(at) {
        match (c, quote) {
            (b'`', _) => return true,
            (c, Some(open)) if *c == open => quote = None,
            (_, Some(b'\'')) => {}
            (b'{', _) => {
                // `${name}` and `{1,3}` open nothing
                let end = line[at + 1..].iter().position(|c| !c.is_ascii_alphanumeric() && !b"_,".contains(c)).map(|end| at + 1 + end);
                match end.filter(|end| line[*end] == b'}') {
                    Some(end) => at = end,
                    None if quote.is_some() => return true,
                    None => braces += 1,
                }
            }
            // a command inside it, with quotes and lines of its own
            (b'(', _) if quote.is_some() || at > 0 && b"$<>".contains(&line[at - 1]) => return true,
            (_, Some(_)) => {}
            (b'\'' | b'"', None) => quote = Some(*c),
            (b'(', None) => groups += 1,
            (b'}', None) if braces == 0 => return true,
            (b')', None) if groups == 0 => return true,
            (b'}', None) => braces -= 1,
            (b')', None) => groups -= 1,
            _ => {}
        }
        at += 1;
    }
    quote.is_some() || braces > 0 || groups > 0
}

/// Whether the text speaks of aliases, whatever the quotes, backslashes and joins in the middle of the word.
fn has_alias(b: &[u8]) -> bool {
    let bare: Vec<u8> = (0..b.len()).filter(|at| !joins(b, *at) && !b"'\"\\".contains(&b[*at])).map(|at| b[at]).collect();
    let word = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || b"_-".contains(c));
    let has = |name: &[u8]| bare.windows(name.len()).any(|w| w == name);
    let alone = |name: &[u8]| bare.windows(name.len()).enumerate().any(|(at, w)| w == name && !word(at.checked_sub(1).and_then(|at| bare.get(at))) && !word(bare.get(at + name.len())));
    alone(b"alias") || alone(b"posix") || has(b"POSIXLY_CORRECT") || has(b"expand_") || has(b"BASH_ALIASES")
}

impl Reader<'_> {
    /// The byte that many ahead, with the joins still there.
    fn raw(&self, ahead: usize) -> u8 {
        self.b.get(self.i + ahead).copied().unwrap_or(b'\n')
    }

    /// The bytes from here on as bash sees them: it takes the joins away before it looks at what comes next.
    fn ahead(&self) -> impl Iterator<Item = u8> {
        let mut at = self.i;
        std::iter::from_fn(move || {
            while self.b.get(at) == Some(&b'\\') && self.b.get(at + 1) == Some(&b'\n') {
                at += 2;
            }
            at += 1;
            self.b.get(at - 1).copied()
        })
    }

    fn at(&self, ahead: usize) -> u8 {
        self.ahead().nth(ahead).unwrap_or(b'\n')
    }

    /// Takes a mark of that many bytes, and the joins in the middle of it.
    fn take_mark(&mut self, count: usize, class: Class) {
        for _ in 0..count {
            while self.raw(0) == b'\\' && self.i + 1 < self.b.len() && self.raw(1) == b'\n' {
                self.take(2, Class::Join);
            }
            self.take(1, class);
        }
    }

    /// Stops following: what comes from here on is all code.
    fn lose(&mut self) {
        self.lost = true;
    }

    fn take(&mut self, count: usize, class: Class) {
        for _ in 0..count.min(self.b.len() - self.i) {
            let c = self.b[self.i];
            self.class.push(class);
            self.i += 1;
            if class != Class::Join {
                self.before = c;
            }
            if c == b'\n' {
                self.open.push(!self.inside.is_empty());
                if !matches!(class, Class::Join | Class::MayJoin) && !self.docs.is_empty() {
                    // a line that ends in the middle of something, with a here-document to come
                    return self.lose();
                }
            }
        }
    }

    /// Text that goes over lines without being on `inside`. Its lines are joined whoever reads it: a shell may be what
    /// it is given to.
    fn take_whole(&mut self, count: usize, class: Class) {
        let lines = self.open.len();
        for _ in 0..count {
            self.take(1, if self.i < self.b.len() && joins(self.b, self.i) { Class::MayJoin } else { class });
        }
        self.open[lines..].fill(true);
    }

    fn step(&mut self) {
        match self.inside.last() {
            Some(Inside::Double) => self.in_double(),
            Some(Inside::Param(quoted)) => self.in_param(*quoted),
            Some(Inside::Sum { word, depth }) => self.in_sum(*word, *depth),
            _ => self.in_code(),
        }
    }

    fn in_code(&mut self) {
        let array = matches!(self.inside.last(), Some(Inside::Paren { array: true, .. }));
        match self.raw(0) {
            b'\\' if self.raw(1) == b'\n' => self.take(2, Class::Join),
            // bash reads the array of a substitution twice, and the second time the letter may be a quote
            b'\\' if array && self.inside.len() > 1 => self.lose(),
            // bash refuses the list, leaves the rest of the line and runs the next one
            b'<' | b'>' if array && self.at(1) != b'(' => self.lose(),
            b';' | b'&' | b'|' if array => self.lose(),
            b'(' if array && !self.word => self.lose(),
            b'\\' => {
                self.take(1, Class::Mark);
                self.take(1, Class::Literal);
                self.word = true;
            }
            b'\n' => {
                self.word = false;
                let docs = std::mem::take(&mut self.docs);
                self.take(1, Class::Plain);
                for doc in docs {
                    self.here_document(&doc);
                }
            }
            b'#' if !self.word => {
                let end = self.b[self.i..].iter().position(|c| *c == b'\n').unwrap_or(self.b.len() - self.i);
                self.take(end, Class::Comment);
            }
            b'\'' => self.single(),
            b'"' => self.double(),
            b'`' => self.backticks(),
            b'$' => self.dollar(false),
            b'(' if self.word => match self.before {
                // `for((`, `if((`: a sum, with no comments in it
                _ if self.at(1) == b'(' => self.lose(),
                b'=' => self.enter(1, Inside::Paren { word: true, array: true }),
                // `@(a|b)`, a pattern
                b'@' | b'?' | b'*' | b'+' | b'!' => self.simple_until(b')'),
                _ => self.enter(1, Inside::Paren { word: false, array: false }),
            },
            b'(' if self.at(1) == b'(' => self.enter(2, Inside::Sum { word: false, depth: 0 }),
            b'(' => self.enter(1, Inside::Paren { word: false, array: false }),
            b')' => {
                // on its own it ends a pattern of `case`, or some mark before was taken for another
                self.broken |= self.inside.is_empty() && self.cases == 0;
                let closed = self.inside.pop();
                self.word = matches!(closed, Some(Inside::Paren { word: true, .. }));
                self.take(1, Class::Plain);
            }
            b'<' if self.at(1) == b'<' && self.at(2) == b'<' => {
                self.word = false;
                self.take_mark(3, Class::Plain);
            }
            b'<' if self.at(1) == b'<' => self.here_document_begins(),
            // it is read by its parentheses alone, with no comments in it
            b'<' | b'>' if self.at(1) == b'(' && self.at(2) == b'(' => self.lose(),
            b'<' | b'>' if self.at(1) == b'(' => self.enter(2, Inside::Paren { word: true, array: false }),
            b' ' | b'\t' | b';' | b'&' | b'|' | b'<' | b'>' => {
                self.word = false;
                self.take(1, Class::Plain);
            }
            b'[' if !self.word && !array => {
                self.word = true;
                self.take_mark(if self.at(1) == b'[' { 2 } else { 1 }, Class::Plain);
            }
            // `a[...]=`, where bash takes blanks and `#` too
            b'[' => self.simple_until(b']'),
            _ => {
                if !self.word && self.is_not_followed() {
                    return self.lose();
                }
                self.word = true;
                self.take(1, Class::Plain);
            }
        }
    }

    /// Whether the word that begins here changes how bash reads what comes after it.
    fn is_not_followed(&mut self) -> bool {
        let word: Vec<u8> = self.ahead().take(5).take_while(|c| !BREAKS.contains(c)).collect();
        match &word[..] {
            // its patterns close a parenthesis that none opened
            b"case" => {
                self.cases += 1;
                !self.inside.is_empty()
            }
            b"esac" => {
                self.cases = self.cases.saturating_sub(1);
                false
            }
            // the pattern has rules of its own for parentheses and bars
            b"=~" if self.i >= self.plain_until => {
                let line: Vec<u8> = self.ahead().take_while(|c| *c != b'\n').collect();
                self.plain_until = self.i + line.len();
                may_go_on(&line) || line.iter().any(|c| b"(|".contains(c)) && line.iter().any(|c| b"#'\"\\".contains(c))
            }
            _ => false,
        }
    }

    fn enter(&mut self, count: usize, inside: Inside) {
        self.word = false;
        self.take_mark(count, Class::Plain);
        self.inside.push(inside);
    }

    /// Up to `end` on the same word, when nothing there could be read in two ways.
    fn simple_until(&mut self, end: u8) {
        let rest = &self.b[self.i + 1..];
        let count = rest.iter().position(|c| *c == end || b" \t\n#'\"\\`({[".contains(c));
        match count {
            Some(count) if rest[count] == end => {
                self.word = true;
                self.take(count + 2, Class::Plain);
            }
            _ => self.lose(),
        }
    }

    fn single(&mut self) {
        let Some(count) = self.b[self.i + 1..].iter().position(|c| *c == b'\'') else { return self.lose() };
        self.take(1, Class::Mark);
        self.take_whole(count, Class::Literal);
        self.take(1, Class::Mark);
        self.word = true;
    }

    fn double(&mut self) {
        self.take(1, Class::Mark);
        self.inside.push(Inside::Double);
    }

    /// The first backtick that no backslash protects closes it, whatever is in between.
    fn backticks(&mut self) {
        let Some(count) = self.unprotected(1, b'`') else { return self.lose() };
        self.take_whole(count + 2, Class::Plain);
        self.word = true;
    }

    /// How many bytes there are from `from` ahead to the first `end` with no backslash before it.
    fn unprotected(&self, from: usize, end: u8) -> Option<usize> {
        let rest = self.b.get(self.i + from..)?;
        let mut at = 0;
        while at < rest.len() {
            match rest[at] {
                c if c == end => return Some(at),
                b'\\' => at += 2,
                _ => at += 1,
            }
        }
        None
    }

    fn dollar(&mut self, quoted: bool) {
        self.word = true;
        match (self.at(1), self.at(2)) {
            (b'(', b'(') => self.enter(3, Inside::Sum { word: true, depth: 0 }),
            (b'(', _) => self.enter(2, Inside::Paren { word: true, array: false }),
            // `${ command; }`, and `$[1 + 1]`
            (b'{', b' ' | b'\t' | b'\n' | b'|') | (b'[', _) | (b'$', b'\'' | b'(' | b'{' | b'[') => self.lose(),
            (b'{', _) => self.enter(2, Inside::Param(quoted)),
            (b'\'', _) if !quoted => {
                if self.raw(1) != b'\'' {
                    return self.lose();
                }
                let Some(count) = self.unprotected(2, b'\'') else { return self.lose() };
                self.take(2, Class::Mark);
                self.take_whole(count, Class::Literal);
                self.take(1, Class::Mark);
            }
            (b'$', _) => self.take_mark(2, Class::Plain),
            _ => self.take(1, Class::Plain),
        }
    }

    /// A backslash in double quotes protects only these.
    fn backslash_in_quotes(&mut self) {
        match self.raw(1) {
            b'\n' => self.take(2, Class::Join),
            b'$' | b'`' | b'"' | b'\\' => {
                self.take(1, Class::Mark);
                self.take(1, Class::Literal);
            }
            _ => self.take(2, Class::Literal),
        }
    }

    fn in_double(&mut self) {
        match self.raw(0) {
            b'"' => {
                self.inside.pop();
                self.take(1, Class::Mark);
                self.word = true;
            }
            b'\\' => self.backslash_in_quotes(),
            b'`' => self.backticks(),
            b'$' => self.dollar(true),
            _ => self.take(1, Class::Literal),
        }
    }

    fn in_param(&mut self, quoted: bool) {
        match self.raw(0) {
            b'}' => {
                self.inside.pop();
                self.take(1, Class::Plain);
                self.word = true;
            }
            // whether it is a quote there depends on what comes before it
            b'\'' if quoted => self.lose(),
            b'\'' => self.single(),
            b'"' => self.double(),
            b'\\' if quoted => self.backslash_in_quotes(),
            b'\\' if self.raw(1) == b'\n' => self.take(2, Class::Join),
            b'\\' => {
                self.take(1, Class::Mark);
                self.take(1, Class::Literal);
            }
            b'`' => self.backticks(),
            b'$' => self.dollar(quoted),
            // a substitution, whose own `}` closes nothing here
            b'<' | b'>' if !quoted && self.at(1) == b'(' => self.lose(),
            // letters of the value
            b'(' | b')' => self.take(1, Class::Literal),
            _ => self.take(1, Class::Plain),
        }
    }

    fn in_sum(&mut self, word: bool, depth: usize) {
        let set = |r: &mut Self, depth| *r.inside.last_mut().unwrap() = Inside::Sum { word, depth };
        match self.raw(0) {
            b'(' => {
                set(self, depth + 1);
                self.take(1, Class::Plain);
            }
            b')' if depth > 0 => {
                set(self, depth - 1);
                self.take(1, Class::Plain);
            }
            b')' if self.at(1) == b')' => {
                self.inside.pop();
                self.take_mark(2, Class::Plain);
                self.word = word;
            }
            // two parentheses of commands, after all; or quotes, or what could be a comment of theirs
            b')' | b'\'' | b'"' => self.lose(),
            b'#' if !self.before.is_ascii_alphanumeric() => self.lose(),
            b'\\' if self.raw(1) == b'\n' => self.take(2, Class::Join),
            b'\\' => self.lose(),
            b'`' => self.backticks(),
            b'$' => self.dollar(true),
            _ => self.take(1, Class::Plain),
        }
    }

    fn here_document_begins(&mut self) {
        if self.raw(1) != b'<' || self.raw(2) == b'\\' {
            return self.lose();
        }
        let tabs = self.raw(2) == b'-';
        let mut ahead = if tabs { 3 } else { 2 };
        while matches!(self.raw(ahead), b' ' | b'\t') {
            ahead += 1;
        }
        let (mut end, mut quoted, from) = (Vec::new(), false, ahead);
        while !BREAKS.contains(&self.raw(ahead)) {
            match self.raw(ahead) {
                q @ (b'\'' | b'"') => {
                    let rest = &self.b[self.i + ahead + 1..];
                    let Some(count) = rest.iter().position(|c| *c == q || b"\n\\$`".contains(c)).filter(|at| rest[*at] == q) else { return self.lose() };
                    end.extend(&rest[..count]);
                    (quoted, ahead) = (true, ahead + count + 2);
                }
                b'\\' | b'$' | b'`' | b'#' => return self.lose(),
                c => {
                    end.push(c);
                    ahead += 1;
                }
            }
        }
        if ahead == from {
            return self.lose();
        }
        self.docs.push(HereDoc { end, tabs, quoted, depth: self.inside.len() });
        self.take(ahead, Class::Plain);
        self.word = true;
    }

    fn here_document(&mut self, doc: &HereDoc) {
        if self.lost || doc.depth != self.inside.len() {
            return self.lose();
        }
        while self.i < self.b.len() {
            let rest = &self.b[self.i..];
            // the lines that a backslash joins are one, unless the word that ends it is in quotes
            let (mut line, mut count) = (Vec::new(), 0);
            loop {
                let end = rest[count..].iter().position(|c| *c == b'\n').map_or(rest.len(), |at| count + at);
                let part = &rest[count..end];
                line.extend(part);
                count = (end + 1).min(rest.len());
                if doc.quoted || count == rest.len() || part.iter().rev().take_while(|c| **c == b'\\').count() % 2 == 0 {
                    break;
                }
                line.pop();
            }
            let text = if doc.tabs { &line[line.iter().take_while(|c| **c == b'\t').count()..] } else { &line[..] };
            let ends = text == doc.end;
            // in a substitution bash also takes `END)`
            if !ends && doc.depth > 0 && text.starts_with(&doc.end) {
                return self.lose();
            }
            let runs = !doc.quoted && line.iter().any(|c| b"$`".contains(c));
            self.open.pop();
            self.open.push(true);
            self.take_whole(count, if runs { Class::Plain } else { Class::Literal });
            if ends {
                let last = self.open.len() - 1;
                self.open[last] = doc.depth > 0;
                return;
            }
        }
    }
}

/// The value of one line without the comment after it.
pub(crate) fn without_comment(line: &str) -> &str {
    let class = read(line).class;
    &line[..class.iter().position(|c| *c == Class::Comment).unwrap_or(line.len())]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// The real bash, with no program to call (its PATH is a folder that is not there), none of the variables of who runs the tests, and restricted.
    /// With `run` false it only reads the script.
    fn bash(script: &str, run: bool) -> (bool, String) {
        // a spoiled loop may not end, nor one in a substitution that outlives the script
        let out = Command::new("/usr/bin/timeout")
            .args(["2", "/usr/bin/bash", "--norc", "--noprofile", "-r"])
            .args((!run).then_some("-n"))
            .args(["-c", script])
            .env_clear()
            .env("PATH", "/nonexistent")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned())
    }

    fn comments(text: &str) -> Vec<(usize, usize)> {
        let class = read(text).class;
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (i, _) in class.iter().enumerate().filter(|(_, c)| **c == Class::Comment) {
            match out.last_mut() {
                Some((_, end)) if *end == i => *end += 1,
                _ => out.push((i, i + 1)),
            }
        }
        out
    }

    /// Whether bash takes what is between the two for a comment: any other text could be there, and would not run.
    fn bash_agrees(text: &str, (from, to): (usize, usize)) -> bool {
        let with = |note: &str| format!("{}{note}{}", &text[..from], &text[to..]);
        ["# ;;)", "# ' ;;)", "# \" ;;)", "# ` ;;)", "# } ;;)"].iter().all(|note| bash(&with(note), false).0)
            && ["# ; echo RAN", "# $(echo RAN >&2)", "# '; echo RAN; '", "# \"; echo RAN; \"", "# }; echo RAN"].iter().all(|note| !bash(&with(note), true).1.contains("RAN"))
    }

    #[test]
    fn a_comment_is_what_bash_takes_for_one() {
        // the notes that are comments, by how many there are in each text
        for (text, count) in [
            ("echo a # n", 1),
            ("echo a;# n", 1),
            ("echo a\t# don't\necho 'b' # n", 2),
            ("echo 'a\nb' # n", 1),
            ("echo \"a $(echo \"b # c\" # n\n)\" # n", 2),
            ("a=(b # n's\n c)# d\necho # n", 2),
            ("read a <<E # n\n' # b\nE\necho # n", 2),
            ("read a <<'E' <<-F\n$( # b\nE\n\t`\n\tF\necho # n", 1),
            ("read a <<E\nb\\\nE\nE\necho # n", 1),
            ("(( 1 << 2 ))# n's\necho $(( 16#f )) # n", 2),
            ("echo ${a#b} ${a/#b/ # } $# # n", 1),
            ("[[ a == b ]] # n's\n[ a = b ] # n", 2),
            ("case a in # n's\n b) echo;; (a) echo;;# n\nesac # n", 3),
            ("f() { echo; } # n's\nf # n", 2),
            ("echo $'a\\'b' $\"a\" # n", 1),
            ("echo `echo '` # n", 1),
            ("echo \\\n# n\necho a\\\n# n", 1),
            ("echo a\u{A0}# n\necho \\# \\ # n", 0),
            ("echo $$ \"$$\" # n", 1),
            ("echo {a,b}# n", 0),
        ] {
            let found = comments(text);
            assert_eq!(found.len(), count, "{text:?}");
            for at in found {
                assert!(bash_agrees(text, at), "{text:?} {at:?}");
            }
        }
    }

    /// The seed of this run: a new one, or the one KOEMA_SHELL_SEED gives, to see a failure again.
    pub(crate) fn seed() -> u64 {
        let given = std::env::var("KOEMA_SHELL_SEED").ok().and_then(|seed| seed.parse().ok());
        given.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1)
    }

    /// How many scripts to look at: `ordinary`, or as many as KOEMA_SHELL_TEXTS asks for.
    pub(crate) fn wanted(ordinary: usize) -> usize {
        std::env::var("KOEMA_SHELL_TEXTS").ok().and_then(|n| n.parse().ok()).unwrap_or(ordinary)
    }

    /// Scripts written by chance from the grammar of the shell, so that nearly all of them run, with the marks of quotes
    /// and comments where they may be misread.
    pub(crate) struct Writer(pub u64);

    impl Writer {
        fn below(&mut self, count: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % count as u64) as usize
        }

        fn one(&mut self, of: &[&str]) -> String {
            of[self.below(of.len())].to_owned()
        }

        fn some(&mut self, from: usize, to: usize, mut part: impl FnMut(&mut Self) -> String) -> String {
            let count = from + self.below(to - from + 1);
            (0..count).map(|_| part(self)).collect()
        }

        fn sum(&mut self) -> String {
            self.one(&["1", "1+1", "(1)*2", "16#f", "1<<2", " 1 ", "1 # n", "\"1\""])
        }

        fn in_quotes(&mut self, depth: usize) -> String {
            self.some(1, 3, |w| match w.below(if depth == 0 { 6 } else { 9 }) {
                0..6 => w.one(&["a", " # n", "\n# n", "'", "\\\"", ")", "}", "\\$", "\\\\", "$'", "#"]),
                6 => format!("$({})", w.commands(depth - 1)),
                7 => format!("${{v:-{}}}", w.one(&["a", "}\"\"", "\"# n\"", "\"a\"", "# n"])),
                _ => format!("$(({}))", w.sum()),
            })
        }

        fn value(&mut self, depth: usize) -> String {
            self.some(0, 2, |w| match w.below(if depth == 0 { 2 } else { 4 }) {
                0 => w.one(&["a", " # n", "#", "\\}", "(", " ", "\n# n", "<("]),
                1 => w.one(&["'a'", "' # n'", "'}'", "'\"'"]),
                2 => format!("\"{}\"", w.in_quotes(depth - 1)),
                _ => w.word(depth - 1),
            })
        }

        fn word(&mut self, depth: usize) -> String {
            self.some(1, 3, |w| match w.below(if depth == 0 { 5 } else { 11 }) {
                0 | 1 => w.one(&["a", "1", "#", "-", "\\#", "\\\"", "\\'", "a\\ b", "{a,b}", "~", "%", "\u{A0}#", "b[1]"]),
                2 => w.one(&["'a'", "' # n'", "'\n# n'", "'\"'", "'a\n'", "'}'", "')'", "'\\'"]),
                3 => w.one(&["$'a\\' # n'", "$'\\\\'", "$'# '", "$\"a # n\""]),
                4 => w.one(&["$#", "$$", "$?", "$1", "$v#", "${#v}", "${v#a}", "$", "`echo a`", "`echo # n`", "`echo 'a'`"]),
                5 => format!("\"{}\"", w.in_quotes(depth - 1)),
                6 => format!("$({}{})", w.commands(depth - 1), w.one(&["", "\n"])),
                7 => format!("${{v{}{}}}", w.one(&[":-", "-", "+", "#", "%", "/a/", ":+", "//", ",", "^"]), w.value(depth - 1)),
                8 => format!("$(({}))", w.sum()),
                9 => format!("{}({}{})", w.one(&["<", "<", ">"]), w.one(&["", "", "(echo a)\n"]), w.commands(depth - 1) + "\n"),
                _ => format!("{}({})", w.one(&["@", "+", "*", "?", "!"]), w.one(&["a|b", "a # b", "'a'|b", "a|#b", "(a)"])),
            })
        }

        fn condition(&mut self, depth: usize) -> String {
            match self.below(5) {
                0 => format!("a == {}", self.word(depth)),
                1 => format!("-n {}", self.word(depth)),
                2 => self.one(&["a == b || ( -n a )", "a = !(b)", "a < b", "! a == b", "a == a* && b"]),
                _ => format!("a =~ {}", self.one(&["a|b", "^a$", "(a|b)", "a|#b", "$v", "[a-z]+", "(a # n)", "a.*(b)", "^[#]", "[[:alpha:]]", "'a'|#", "a||#b"])),
            }
        }

        fn command(&mut self, depth: usize) -> String {
            let less = depth.saturating_sub(1);
            match self.below(if depth == 0 { 5 } else { 24 }) {
                0..3 => format!("echo {}", self.word(less)),
                3 => ":".to_owned(),
                4 => format!(": # {}{}", self.one(&["a", "'", "\"", ")", "}", "`", "\\"]), self.one(&["", " ;", "#", "'"])),
                5 => format!("v={}", self.word(less)),
                6 | 7 => {
                    let begins = self.one(&["arr=(", "arr+=(", "local v; arr=("]) + &self.one(&["", "\n", " # n'\n"]);
                    begins + &self.word(less) + &self.one(&[" ", "\n", " # n'\n"]) + &self.one(&["[0]=a", "b", "", "[0 # n]=1"]) + ")"
                }
                8 => format!("(( {} ))", self.sum()),
                9..12 => format!("[[ {} ]]", self.condition(less)),
                12 => format!("{{ {}\n}}", self.commands(less)),
                13 => format!("( {}\n)", self.commands(less)),
                14 => self.one(&["((echo a); echo b)", "( (echo a); echo b)", "for ((1; 0; 1)); do :; done", "while false; do :; done", "! :", "f() { :; }"]),
                15 | 16 => {
                    let begins = format!("case a in {}{})", self.one(&["", "("]), self.one(&["b|a", "a", "# n'\na"]));
                    begins + " " + &self.commands(less) + "\n;; z) ;; esac"
                }
                17 => format!("if :; then {}\nfi", self.commands(less)),
                18 => format!("for x in {}; do :; done", self.word(less)),
                19 | 20 => {
                    let (begins, ends) = [("E", "E"), ("'E'", "E"), ("-E", "\tE"), ("\"E\"", "E"), (" E", "E"), ("\\E", "E")][self.below(6)];
                    let after = self.one(&["", "; :", " # n'", " <<F\n'\nE\n\"\nF"]);
                    let lines = self.one(&["'", "a", "# $(echo a)", "\"", "a\\\\", "a\\", "E "]);
                    format!("read b <<{begins}{after}\n{lines}\n{ends}\n")
                }
                21 => format!("read b <<<{}", self.word(less)),
                22 => self.one(&["declare -A m; m[0 # n]=1", "declare -A m; m[a[0] # ]=1", "if((1 # ));then :;fi", "for((1; 0;# ));do :;done", "echo ${v:-<(echo })# n}", "echo $[ 1 ]", "echo ${ echo a; }"]),
                _ => {
                    let word = self.one(&["alias", "\\alias", "a\\lias", "al\\\nias", "'alias'", "\"ali\"as"]);
                    let sets = self.one(&["@ q='echo \"'", "BASH_ALIASES[q]='echo \"'"]).replace('@', &word);
                    format!("shopt -s expand_aliases\n{sets}\nq # n\"")
                }
            }
        }

        fn commands(&mut self, depth: usize) -> String {
            let first = self.command(depth);
            if self.below(3) > 0 {
                return first;
            }
            first + &self.one(&[";", "\n", " && ", "\n", " | ", "# n\n", " # '\n", ";# n\"\n"]) + &self.command(depth)
        }

        /// Takes something out of a text or puts a mark anywhere in it: what the grammar above cannot write, and bash may
        /// still run.
        fn spoil(&mut self, text: &mut String) {
            const MARKS: [&str; 41] = [
                "'", "\"", "\\", "`", "$(", "<(", ">(", ")", ")", "}", "}", "{ ", "${v:-", "$((", "((", "))", "(", "$'", "$[", "#", " #", " # ", "\n", ";", "|",
                "&", "=(", "[", "]", "[[ ", " ]]", " <<E\n", "\nE\n", " ", ";;", "=~", "!", "@(", "esac", "case a in ", "a[",
            ];
            for _ in 0..=self.below(4) {
                let mut other = text.clone();
                let places: Vec<usize> = other.char_indices().map(|(at, _)| at).collect();
                let blanks: Vec<usize> = places.iter().copied().filter(|at| other[*at..].starts_with(' ')).collect();
                let at = places[self.below(places.len())];
                match self.below(4) {
                    0 if !blanks.is_empty() => drop(other.remove(blanks[self.below(blanks.len())])),
                    1 => drop(other.remove(at)),
                    _ => other.insert_str(at, &self.one(&MARKS)),
                }
                if other.contains("CMD") {
                    *text = other;
                }
            }
        }

        /// One form that the reader has a rule of its own for, with marks and ends of lines dropped inside it.
        fn aimed(&mut self) -> String {
            const PARTS: [&str; 40] = [
                "a", "a", " ", "#", " #", " # n", "\n", "\n", "'a'", "'a\n'", "\"a\"", "\"a\nb\"", "'", "\"", "$(echo)", "$(echo\n)", "`echo`", "`echo\n`", "\"`echo\necho`\"",
                "${v}", "${v-\na}", "${v-\"}\"\na}", "{", "}", "<(echo\n)", "(a)", "(a\n)", "(", ")", "|", "|", "|#", "$((1\n))", "\\\"", "\\'", "$'\\''", "[", "]", "[0]", ";",
            ];
            let inside = self.some(1, 5, |w| w.one(&PARTS));
            let form = self.one(&[
                "[[ a =~ @ ]]", "[[ a =~ @ ]]", "[[ a == @ ]]", "m[@]=1", "m[@]+=1", "echo ${v-@}", "echo ${v#@}", "echo \"${v-@}\"", "arr=(@)", "arr=([@]=a)", "echo <(@\n)",
                "echo $(@\n)", "echo @(@)", "(( @ ))", "echo $((@))", "echo \"@\"", "echo $'@'", "read b <<E@\na\nE\n", "read b <<E\n@\nE\n", "for((@;0;1));do :;done", "echo `@`",
            ]);
            format!("declare -A m; {}", form.replacen("@(@)", "\u{1}(@)", 1).replace('@', &inside).replace('\u{1}', "@"))
        }

        /// A script with `CMD` once, where a command goes.
        pub(crate) fn script(&mut self) -> String {
            let mut text = if self.below(3) == 0 { self.aimed() } else { self.commands(3) };
            text += &self.one(&["\n", "; ", "# n; ", ")# n; ", " # n; ", "\"# n\"; ", " && ", "#; "]);
            text += "CMD";
            match self.below(4) {
                0 => text = text + "\n" + &self.command(1),
                // the next pattern closes a parenthesis that was misread as open
                1 => text = format!("case a in a) {text}\n;; z) ;; esac"),
                _ => {}
            }
            if self.below(2) == 0 {
                self.spoil(&mut text);
            }
            // a backslash at the end of a line, in the middle of anything
            for _ in 0..[0, 0, 1, 1, 2, 3][self.below(6)] {
                let places: Vec<usize> = text.char_indices().filter(|(_, c)| " $<>(=[@?*+!~&|{".contains(*c) || c.is_ascii_lowercase()).map(|(at, _)| at + 1).collect();
                if !places.is_empty() {
                    text.insert_str(places[self.below(places.len())], "\\\n");
                }
            }
            text
        }
    }

    /// Those of `texts` whose `CMD` the real bash runs, the shortest first.
    pub(crate) fn that_run(texts: Vec<String>) -> Vec<String> {
        let runs = |text: &String| bash(&format!("ulimit -t 2\nshopt -s extglob\nharmless() {{ echo R\"\"AN; }}\n{}", text.replace("CMD", "harmless")), true).1.contains("RAN");
        let mut run: Vec<String> = std::thread::scope(|scope| {
            let parts: Vec<_> = texts.chunks(texts.len().div_ceil(4).max(1)).map(|part| scope.spawn(move || part.iter().filter(|text| runs(text)).cloned().collect::<Vec<_>>())).collect();
            parts.into_iter().flat_map(|part| part.join().unwrap()).collect()
        });
        run.sort_by_key(String::len);
        run
    }

    /// Of all that is taken for a comment, bash runs nothing.
    #[test]
    fn no_command_that_bash_runs_is_in_a_comment() {
        let (seed, wanted) = (seed(), wanted(20_000));
        println!("KOEMA_SHELL_SEED={seed}, {wanted} scripts");
        let mut writer = Writer(seed);
        let hidden = |text: &String| text.find("CMD").is_some_and(|at| read(text).class[at..at + 3].contains(&Class::Comment));
        let texts: Vec<String> = (0..wanted).map(|_| writer.script()).filter(hidden).collect();
        let count = texts.len();
        let wrong = that_run(texts);
        assert!(wrong.is_empty(), "KOEMA_SHELL_SEED={seed}: {} of {count} in comments run: {:#?}", wrong.len(), &wrong[..wrong.len().min(SHOWN)]);
    }

    /// How many are printed of what fails.
    pub(crate) const SHOWN: usize = 40;

    /// The time grows with the text, not with its square: bash is given at most what a file of a recipe may have.
    #[test]
    fn a_text_of_the_largest_size_is_read_at_once() {
        let size = crate::recipe::MAX_FILE as usize;
        for text in ["=~ ", "=~ a|", "read a <<E\n\\\\\\\n", "\\\\\\\n", "$\\\n", "a[", "<<E ", "$(", "'", "`", "alias"] {
            let (first, rest) = if text.starts_with("read") { text.split_at(11) } else { ("", text) };
            // a small part first, so that a square is known for what it is without waiting for the whole of it
            for (size, seconds) in [(size / 16, 6), (size, 60)] {
                let text = first.to_owned() + &rest.repeat(size / rest.len());
                let begun = std::time::Instant::now();
                read(&text);
                let took = begun.elapsed();
                println!("{size} bytes of {rest:?}: {took:?}");
                assert!(took.as_secs() < seconds, "{size} bytes of {rest:?}: {took:?}");
            }
        }
    }
}
