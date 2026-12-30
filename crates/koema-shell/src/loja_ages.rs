//! The ages of the apps, for the Controle parental: what the two catalogues of the system say, the
//! repositories' and Flathub's. The Loja reads them (`koema-loja --idades`) and says them on its
//! output; they are kept in the memory of who asked and in no file, since a file of the account's own
//! is one the account can write.
//!
//! A first line, a line per rated app, fields apart by a tab, and a last line with how many there were.
//! All of it is good or none is: an answer cut short would take an app above the age for one with no
//! rating.

use std::{io::Read, path::Path, process::Stdio};

const MAGIC: &str = "koema-loja-idades\t1";
const END: &str = "fim";
/// The longest answer that is read. All the ages of today's catalogues are 0.22 MB: this is some 37
/// times that, and little for the memory of the session.
const MAX_BYTES: u64 = 8 << 20;

/// An app and its OARS levels by section. An app with no rating is not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aged {
    /// The menu entry or the Flatpak id, without `.desktop`.
    pub id: String,
    pub levels: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ages {
    /// The catalogues they are of ([`crate::loja_index::stamp`]); 0 when one of them could not be read,
    /// which is of no catalogue there is.
    pub stamp: u64,
    /// By menu entry, from the repositories' catalogue.
    pub system: Vec<Aged>,
    /// By Flatpak id, from Flathub's.
    pub flathub: Vec<Aged>,
}

/// `text` with what would break a line made plain: a level spelled so is unknown, and is not allowed.
fn field(text: &str) -> String {
    text.replace(|c: char| c.is_control() || c == ',' || c == '=', "_")
}

impl Ages {
    pub fn text(&self) -> String {
        let mut text = format!("{MAGIC}\t{}\n", self.stamp);
        for (of, all) in [("s", &self.system), ("f", &self.flathub)] {
            for age in all {
                let levels: Vec<_> = age.levels.iter().map(|(k, v)| format!("{}={}", field(k), field(v))).collect();
                text.push_str(&format!("{of}\t{}\t{}\n", field(&age.id), levels.join(",")));
            }
        }
        text.push_str(&format!("{END}\t{}\n", self.system.len() + self.flathub.len()));
        text
    }

    /// `None` for anything but a whole answer.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let stamp = lines.next()?.strip_prefix(MAGIC)?.strip_prefix('\t')?.parse().ok()?;
        let (end, count) = lines.next_back()?.split_once('\t')?;
        let mut ages = Self { stamp, system: Vec::new(), flathub: Vec::new() };
        for line in lines {
            let [of, id, levels] = line.split('\t').collect::<Vec<_>>()[..] else { return None };
            let pair = |pair: &str| pair.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned()));
            let levels = match levels {
                "" => Vec::new(),
                all => all.split(',').map(pair).collect::<Option<_>>()?,
            };
            let all = match of {
                "s" => &mut ages.system,
                "f" => &mut ages.flathub,
                _ => return None,
            };
            all.push(Aged { id: id.to_owned(), levels });
        }
        (end == END && count.parse() == Ok(ages.system.len() + ages.flathub.len())).then_some(ages)
    }
}

/// Asks the Loja, `program`, for the ages, and waits for it: it belongs on a thread of its own. `None`
/// when it failed, took too long, or its answer is not whole.
pub fn ask(program: &Path) -> Option<Ages> {
    let mut loja = crate::loja_index::unhurried(program, "--idades").stdout(Stdio::piped()).spawn().ok()?;
    // the pipe is closed after it: a Loja that has more to say ends there
    let answer = loja.stdout.take().and_then(limited);
    let ended_well = loja.wait().is_ok_and(|status| status.success());
    Ages::parse(&answer.filter(|_| ended_well)?)
}

/// All that `from` says; `None` when it is longer than [`MAX_BYTES`], or no text.
fn limited(from: impl Read) -> Option<String> {
    let mut text = String::new();
    from.take(MAX_BYTES + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_BYTES).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aged(id: &str, levels: &[(&str, &str)]) -> Aged {
        Aged { id: id.into(), levels: levels.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect() }
    }

    #[test]
    fn a_whole_answer_comes_back_and_one_cut_anywhere_does_not() {
        let ages = Ages {
            stamp: 7,
            system: vec![aged("zeroad", &[("violence-realistic", "mild")]), aged("livre", &[])],
            flathub: vec![aged("com.play0ad.zeroad", &[("violence-realistic", "intense"), ("sex-nudity", "none")])],
        };
        let text = ages.text();
        assert_eq!(Ages::parse(&text), Some(ages));
        for cut in 0..text.len() {
            assert_eq!(Ages::parse(&text[..cut]), None, "{:?}", &text[..cut]);
        }
        // a line gone from the middle, a level with no value, an answer of something else
        assert_eq!(Ages::parse(&text.replace("s\tlivre\t\n", "")), None);
        assert_eq!(Ages::parse(&text.replace("=intense", "")), None);
        assert_eq!(Ages::parse(&format!("aviso\n{text}")), None);
        assert_eq!(Ages::parse(&format!("{text}aviso\n")), None);
    }

    #[test]
    fn an_answer_too_long_is_none() {
        let long = |bytes| limited(std::io::repeat(b'a').take(bytes)).map(|text| text.len() as u64);
        assert_eq!(long(MAX_BYTES), Some(MAX_BYTES));
        assert_eq!(long(MAX_BYTES + 1), None);
        assert_eq!(limited(std::io::repeat(b'a')), None);
    }

    #[test]
    fn what_would_break_a_line_breaks_none_and_is_a_level_nobody_knows() {
        let ages = Ages { stamp: 1, system: vec![aged("a\tb\nc", &[("sex-nudity", "in,ten=se")])], flathub: vec![] };
        let read = Ages::parse(&ages.text()).unwrap();
        assert_eq!(read.system, [aged("a_b_c", &[("sex-nudity", "in_ten_se")])]);
    }
}
