//! Characters that make a text lie, and the visible marks the interface shows in their place.
//! A recipe or a build log is shown only through `visible`: a bidi override cannot reorder what the
//! person reads, a `\r` cannot rewrite a line that was already printed, and an escape sequence cannot
//! paint over the screen.

/// What a character does to a reader. `Control` is any other C0 or C1 control character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trick {
    /// Changes the direction of the text (Trojan Source).
    Direction,
    /// Takes no room or looks blank: zero-width, soft hyphen, word joiner, fillers, BOM.
    Invisible,
    CarriageReturn,
    Nul,
    Escape,
    Control,
}

/// `\n` and `\t` are ordinary; everything else that is not printable text is a trick.
pub fn trick(c: char) -> Option<Trick> {
    Some(match c {
        '\n' | '\t' => return None,
        '\r' => Trick::CarriageReturn,
        '\0' => Trick::Nul,
        '\x1b' => Trick::Escape,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => Trick::Direction,
        '\u{00AD}' | '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{180E}' | '\u{200B}'..='\u{200D}'
        | '\u{2028}' | '\u{2029}' | '\u{2060}'..='\u{2064}' | '\u{206A}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' => Trick::Invisible,
        c if c.is_control() => Trick::Control,
        _ => return None,
    })
}

/// Looks like a blank and is not one to the shell, or changes only how the letter before it is drawn. In a recipe,
/// where a blank tells one word from another, they are marked as well; elsewhere they are ordinary text.
pub fn odd(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FE00}'..='\u{FE0F}')
}

/// Whether the sign has a form in colour, which U+FE0F after it asks for.
pub fn takes_colour(c: char) -> bool {
    matches!(c, '\u{A9}' | '\u{AE}' | '\u{203C}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2194}'..='\u{21AA}' | '\u{231A}'..='\u{23FF}' | '\u{24C2}'
        | '\u{25AA}'..='\u{27BF}' | '\u{2934}' | '\u{2935}' | '\u{2B05}'..='\u{2B55}' | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}' | '\u{1F000}'..='\u{1FAFF}')
}

/// The text with every trick replaced by a mark that can be seen: `␍` for `\r`, `␀` for NUL, `␛`
/// for ESC and `⟨U+202E⟩` for the others.
pub fn visible(text: &str) -> String {
    marked(text, trick)
}

/// `visible` for the text of a recipe, with the letters of `odd` marked too.
pub fn visible_recipe(text: &str) -> String {
    marked(text, |c| trick(c).or(odd(c).then_some(Trick::Invisible)))
}

fn marked(text: &str, trick: fn(char) -> Option<Trick>) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match trick(c) {
            None => out.push(c),
            Some(Trick::CarriageReturn) => out.push('␍'),
            Some(Trick::Nul) => out.push('␀'),
            Some(Trick::Escape) => out.push('␛'),
            Some(_) => out.push_str(&format!("⟨U+{:04X}⟩", c as u32)),
        }
    }
    out
}

/// `visible` for bytes that may not be UTF-8: a byte that is not text shows as `⟨0xFF⟩`.
pub fn visible_bytes(bytes: &[u8]) -> String {
    marked_bytes(bytes, visible)
}

/// `visible_recipe` for bytes, as `visible_bytes`.
pub fn visible_recipe_bytes(bytes: &[u8]) -> String {
    marked_bytes(bytes, visible_recipe)
}

fn marked_bytes(bytes: &[u8], visible: fn(&str) -> String) -> String {
    let mut out = String::new();
    for chunk in bytes.utf8_chunks() {
        out.push_str(&visible(chunk.valid()));
        for b in chunk.invalid() {
            out.push_str(&format!("⟨0x{b:02X}⟩"));
        }
    }
    out
}
