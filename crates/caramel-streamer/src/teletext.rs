//! Teletext subtitles of TV recordings (ETSI EN 300 706, carried as EN 300 472 says) read as
//! text cues (`CAR-379`).
//!
//! A teletext page is a grid of 25 rows of 40 characters. A subtitle page is sent when its
//! text changes, often again in between, and its text is what lies inside "boxes": the rest
//! of the page is transparent. Colours and places are dropped, as for every text subtitle.
//!
//! Read: the Latin alphabets, with their national variants and the accents of the X/26
//! packets, and the Cyrillic, Greek and Hebrew ones (`CAR-386`). An Arabic page gives no cue.

use crate::subtitles::SubtitleCue;

const COLUMNS: usize = 40;
/// Rows of text (1 to 24); row 0 is the page's header.
const ROWS: usize = 25;
/// How long a page stays up when nothing says what follows it.
const DEFAULT_MS: u64 = 4_000;
/// Longest a page stays up: a channel that leaves teletext does not take its last line down.
const MAX_CUE_MS: u64 = 60_000;

/// Most pages one request may put together: more than one per picture of the longest window.
const MAX_PAGES: usize = 20_000;

/// The 13 characters that change from one Latin alphabet to another, at these codes.
const NATIONAL_CODES: [u8; 13] = [
    0x23, 0x24, 0x40, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x7B, 0x7C, 0x7D, 0x7E,
];
const ENGLISH: &str = "£$@←½→↑#—¼‖¾÷";
const GERMAN: &str = "#$§ÄÖÜ^_°äöüß";
const SWEDISH: &str = "#¤ÉÄÖÅÜ_éäöåü";
const ITALIAN: &str = "£$é°ç→↑#ùàòèì";
const FRENCH: &str = "éïàëêùî#èâôûç";
const SPANISH: &str = "ç$¡áéíóú¿üñèà";
const CZECH: &str = "#ůčťžýířéáěúš";
const POLISH: &str = "#ńąƵŚŁćóężśłź";
const TURKISH: &str = "₺ğİŞÖÇÜĞışöçü";
const SERBIAN: &str = "#ËČĆŽĐŠëčćžđš";
const ROMANIAN: &str = "#¤ŢÂŞĂÎıţâşăî";
const ESTONIAN: &str = "#õŠÄÖŽÜÕšäöžü";
const LATVIAN: &str = "#$ŠėęŽčūšąųžį";

/// The G2 characters (0x20 to 0x7F) that an X/26 packet may place, Latin set.
const G2_LATIN: &str = " ¡¢£$¥#§¤‘“«←↑→↓°±²³×µ¶·÷’”»¼½¾¿ \
\u{300}\u{301}\u{302}\u{303}\u{304}\u{306}\u{307}\u{308}\u{323}\u{30A}\u{327}\u{332}\u{30B}\u{328}\u{30C}\
―¹®©™♪₠‰α   ⅛⅜⅝⅞ΩÆÐªĦ ĲĿŁØŒºÞŦŊŉĸæđðħıĳŀłøœßþŧŋ■";

/// The same for Cyrillic pages: its codes from 0x50, the ones before are those of Latin.
const G2_CYRILLIC_END: &str = "―¹®©™♪₠‰αŁłß⅛⅜⅝⅞DEFGIJKLNQRSUVWZdefgijklnqrsuvwz";
/// The same for Greek pages; the marks (0x40 to 0x4F) are left out.
const G2_GREEK: &str = " ab£ehi§:‘“k←↑→↓°±²³xmnp÷’”t¼½¾x                \
?¹®©™♪₠‰αΊΎΏ⅛⅜⅝⅞CDFGJLQRSUVWYZΆΉcdfgjlqrsuvwyzΈ■";

/// Whole character sets (0x20 to 0x7E), for the alphabets other than Latin.
const SERBIAN_CYRILLIC: &str = " !\"#$%&'()*+,-./0123456789:;<=>?\
ЧАБЦДЕФГХИЈКЛМНОПЌРСТУВЃЉЊЗЋЖЂШЏчабцдефгхијклмнопќрстувѓљњзћжђш";
const RUSSIAN: &str = " !\"#$%ы'()*+,-./0123456789:;<=>?\
ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЪЗШЭЩЧЫюабцдефгхийклмнопярстужвьъзшэщч";
const UKRAINIAN: &str = " !\"#$%ї'()*+,-./0123456789:;<=>?\
ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬІЗШЄЩЧЇюабцдефгхийклмнопярстужвьізшєщч";
const GREEK: &str = " !\"#$%&'()*+,-./0123456789:;«=»?\
ΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ\u{374}ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ";
const HEBREW: &str = " !\"#$%&'()*+,-./0123456789:;<=>?\
@ABCDEFGHIJKLMNOPQRSTUVWXYZ←½→↑#אבגדהוזחטיךכלםמןנסעףפץצקרשת₪‖¾÷";

/// The characters of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alphabet {
    /// Latin, with these characters at [`NATIONAL_CODES`].
    Latin(&'static str),
    /// Another alphabet: its characters from 0x20 to 0x7E.
    Other(&'static str),
}

impl Alphabet {
    fn letter(self, code: u8) -> char {
        if code == 0x7F {
            return '■';
        }
        match self {
            Self::Latin(national) => match NATIONAL_CODES.iter().position(|c| *c == code) {
                Some(at) => national.chars().nth(at).unwrap_or(' '),
                None => char::from(code),
            },
            Self::Other(set) => set
                .chars()
                .nth(usize::from(code.saturating_sub(0x20)))
                .unwrap_or(' '),
        }
    }

    /// The character an X/26 packet takes from the second set, when it is known here.
    fn symbol(self, code: u8) -> Option<char> {
        let (set, first) = match self {
            Self::Other(GREEK) => (G2_GREEK, 0x20),
            Self::Other(HEBREW) => return None,
            Self::Other(_) if code >= 0x50 => (G2_CYRILLIC_END, 0x50),
            _ => (G2_LATIN, 0x20),
        };
        set.chars().nth(usize::from(code.checked_sub(first)?))
    }
}

/// The alphabet of a page (EN 300 706 table 32): `region` is the upper four bits of the
/// character set code, `national` its three lower bits, from the page header.
fn alphabet(region: u8, national: u8) -> Option<Alphabet> {
    let other = match (region, national) {
        (4, 0) => Some(SERBIAN_CYRILLIC),
        (4, 4) => Some(RUSSIAN),
        (4, 5) => Some(UKRAINIAN),
        (6, 7) => Some(GREEK),
        (10, 5) => Some(HEBREW),
        _ => None,
    };
    other
        .map(Alphabet::Other)
        .or_else(|| latin(region, national).map(Alphabet::Latin))
}

/// The national Latin characters of [`alphabet`].
fn latin(region: u8, national: u8) -> Option<&'static str> {
    Some(match (region, national) {
        (1, 0) => POLISH,
        (0 | 2 | 8, 0) => ENGLISH,
        (0 | 1 | 2 | 4, 1) => GERMAN,
        (0..=2, 2) => SWEDISH,
        (4, 2) => ESTONIAN,
        (0..=2, 3) => ITALIAN,
        (4, 3) => LATVIAN,
        (0..=2 | 8, 4) => FRENCH,
        (0 | 2, 5) => SPANISH,
        (3, 5) => SERBIAN,
        (0 | 1 | 4, 6) => CZECH,
        (2 | 6, 6) => TURKISH,
        (3, 7) => ROMANIAN,
        _ => return None,
    })
}

/// The alphabets a channel of this language uses without saying so, since the TV sets sold in
/// the country already have them, by the three bits of the page header. `None` for one that is
/// not read here.
fn home_alphabets(language: Option<&str>) -> [Option<Alphabet>; 8] {
    std::array::from_fn(|national| {
        let national = u8::try_from(national).unwrap_or_default();
        let region = match language {
            Some("pol") => 1,
            Some("tur") => 2,
            Some("hrv" | "scr" | "slv" | "bos" | "ron" | "rum") => 3,
            // The Baltic countries share a region with the Cyrillic alphabets.
            Some("est" | "lav" | "lit") => {
                return latin(4, national)
                    .or_else(|| latin(0, national))
                    .map(Alphabet::Latin);
            }
            Some("mkd" | "mac") => 4,
            // Both alphabets are in use: option 0 is the Cyrillic one, 5 the Latin one.
            Some("srp" | "scc") if national == 0 => 4,
            Some("srp" | "scc") => 3,
            Some("rus" | "ukr" | "bul" | "bel") if national != 0 => 4,
            Some("ell" | "gre") => 6,
            Some("heb") => 10,
            Some("ara" | "fas" | "per") => return None,
            _ => 0,
        };
        // Not every option of a region exists: the others are those of region 0.
        alphabet(region, national).or_else(|| alphabet(0, national))
    })
}

/// A Hamming 8/4 byte, one wrong bit corrected.
fn hamming_8_4(byte: u8) -> Option<u8> {
    (0..16).find(|&value| (encode_8_4(value) ^ byte).count_ones() <= 1)
}

fn encode_8_4(value: u8) -> u8 {
    let d = |i: u8| value >> i & 1;
    let p1 = 1 ^ d(0) ^ d(2) ^ d(3);
    let p2 = 1 ^ d(0) ^ d(1) ^ d(3);
    let p3 = 1 ^ d(0) ^ d(1) ^ d(2);
    let p4 = 1 ^ p1 ^ d(0) ^ p2 ^ d(1) ^ p3 ^ d(2) ^ d(3);
    p1 | d(0) << 1 | p2 << 2 | d(1) << 3 | p3 << 4 | d(2) << 5 | p4 << 6 | d(3) << 7
}

/// The 18 data bits of a Hamming 24/18 triplet; `None` when a check fails.
fn hamming_24_18(bytes: [u8; 3]) -> Option<u32> {
    let word = u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16;
    // Bit positions count from 1; the check bits are at the powers of two.
    let mut syndrome = 0;
    for position in 1..=23 {
        if word >> (position - 1) & 1 == 1 {
            syndrome ^= position;
        }
    }
    let word = match (syndrome ^ 0x1F, word.count_ones() % 2 == 1) {
        (0, _) => word,
        (wrong @ 1..=23, false) => word ^ 1 << (wrong - 1),
        _ => return None,
    };
    Some(
        word >> 2 & 1
            | (word >> 4 & 0x7) << 1
            | (word >> 8 & 0x7F) << 4
            | (word >> 16 & 0x7F) << 11,
    )
}

/// What an X/26 packet puts over a character of the page.
#[derive(Debug, Clone, Copy)]
enum Overlay {
    Char(char),
    /// A character of the page's second set (G2), and one of its first set.
    Symbol(u8),
    Letter(u8),
    /// A basic Latin character and the mark over it.
    Marked(u8, Option<char>),
}

/// Reads one teletext subtitle page out of a stream.
pub(crate) struct Decoder {
    /// Magazine (1 to 8) and page; the first subtitle page seen when unknown.
    page: Option<(u8, u8)>,
    /// The alphabets the channel's language says, used when no packet names a region.
    home: [Option<Alphabet>; 8],
    /// The region an M/29 packet names for the whole magazine.
    region: Option<u8>,
    /// The rows of the page as received, control codes included.
    rows: [Option<[u8; COLUMNS]>; ROWS],
    overlays: [[Option<Overlay>; COLUMNS]; ROWS],
    /// The text of the page, and whether something changed since it was put together.
    text: String,
    changed: bool,
    /// Pages that may still be put together.
    pages_left: usize,
    designation: Option<u8>,
    national: u8,
    /// When the page being received started.
    receiving: Option<u64>,
    shown: Option<(u64, u64, String)>,
    cues: Vec<SubtitleCue>,
}

impl Decoder {
    pub(crate) fn new(page: Option<(u8, u8)>, language: Option<&str>) -> Self {
        Self {
            page,
            home: home_alphabets(language),
            region: None,
            rows: [None; ROWS],
            overlays: [[None; COLUMNS]; ROWS],
            text: String::new(),
            changed: false,
            pages_left: MAX_PAGES,
            designation: None,
            national: 0,
            receiving: None,
            shown: None,
            cues: Vec::new(),
        }
    }

    /// The cues read, in order.
    pub(crate) fn finish(mut self) -> Vec<SubtitleCue> {
        self.end_page();
        if let Some((start, last_sent, text)) = self.shown.take() {
            self.keep(start, last_sent.saturating_add(DEFAULT_MS), text);
        }
        self.cues
    }

    /// Reads one PES payload that arrives at `at_ms`.
    pub(crate) fn push(&mut self, at_ms: u64, data: &[u8]) {
        let Some((0x10..=0x1F, mut units)) = data.split_first() else {
            return;
        };
        while let [kind, len, tail @ ..] = units {
            let Some((unit, next)) = tail.split_at_checked(usize::from(*len)) else {
                return;
            };
            units = next;
            // Line number, framing code, then the 42 bytes of the teletext packet, the first
            // bit sent being the lowest one.
            if matches!(kind, 0x02 | 0x03)
                && let Some(packet) = unit.get(2..).and_then(|p| p.first_chunk::<42>())
            {
                self.packet(at_ms, &packet.map(u8::reverse_bits));
            }
        }
    }

    fn packet(&mut self, at_ms: u64, packet: &[u8; 42]) {
        let (Some(low), Some(high)) = (hamming_8_4(packet[0]), hamming_8_4(packet[1])) else {
            return;
        };
        let magazine = if low & 7 == 0 { 8 } else { low & 7 };
        let row = high << 1 | low >> 3;
        let mut body = [0; COLUMNS];
        body.copy_from_slice(&packet[2..]);
        if row == 0 {
            self.header(at_ms, magazine, &body);
            return;
        }
        if self.page.is_none_or(|(own, _)| own != magazine) {
            return;
        }
        if row == 29 {
            // For the whole magazine, whichever page is being sent.
            self.region = designation(&body).or(self.region);
            self.changed = true;
            return;
        }
        if self.receiving.is_none() {
            return;
        }
        self.changed = true;
        match row {
            1..=24 => {
                // Bit 7 is odd parity: a wrong byte shows as a space.
                self.rows[usize::from(row)] = Some(body.map(|b| {
                    if b.count_ones() % 2 == 1 {
                        b & 0x7F
                    } else {
                        b' '
                    }
                }));
            }
            26 => self.enhancement(&body),
            28 => self.designation = designation(&body).or(self.designation),
            _ => {}
        }
    }

    /// A page header: ends the page before it, and starts ours when it is the one.
    fn header(&mut self, at_ms: u64, magazine: u8, body: &[u8; COLUMNS]) {
        let mut h = [0; 8];
        for (value, byte) in h.iter_mut().zip(body) {
            let Some(read) = hamming_8_4(*byte) else {
                return;
            };
            *value = read;
        }
        let page = h[1] << 4 | h[0];
        let subtitle = h[5] & 8 != 0;
        let serial = h[7] & 1 == 1;
        // Several magazines may be sent at once, unless the header says otherwise.
        if serial || self.page.is_none_or(|(own, _)| own == magazine) {
            self.end_page();
        }
        if self.page.is_none() && subtitle {
            self.page = Some((magazine, page));
        }
        if self.page != Some((magazine, page)) {
            return;
        }
        self.receiving = Some(at_ms);
        let national = (h[7] & 2) << 1 | (h[7] & 4) >> 1 | (h[7] & 8) >> 3;
        self.changed |= national != self.national;
        self.national = national;
        // C4: a new page. Without it, only the rows that change are sent.
        if h[3] & 8 != 0 {
            self.rows = [None; ROWS];
            self.overlays = [[None; COLUMNS]; ROWS];
            self.changed = true;
            self.designation = None;
        }
    }

    /// An X/26 packet: 13 triplets that move over the page and place characters on it.
    fn enhancement(&mut self, body: &[u8; COLUMNS]) {
        let mut row = 0;
        for triplet in body[1..].as_chunks::<3>().0 {
            let Some(value) = hamming_24_18(*triplet) else {
                continue;
            };
            let [address, mode, data] = [value & 0x3F, value >> 6 & 0x1F, value >> 11 & 0x7F]
                .map(|v| u8::try_from(v).unwrap_or_default());
            if address >= 40 {
                match mode {
                    // Set active position; address 40 is row 24.
                    0x04 | 0x01 => {
                        row = if address == 40 {
                            24
                        } else {
                            usize::from(address) - 40
                        }
                    }
                    0x07 => row = 0,
                    0x1F => return,
                    _ => {}
                }
                continue;
            }
            let g2 = |code: u8| {
                (code >= 0x20)
                    .then(|| G2_LATIN.chars().nth(usize::from(code - 0x20)))
                    .flatten()
            };
            let text = match mode {
                0x0F => Some(Overlay::Symbol(data)),
                0x10 if data == b'*' => Some(Overlay::Char('@')),
                0x09 => Some(Overlay::Letter(data)),
                0x10 => Some(Overlay::Marked(data, None)),
                0x11..=0x1F => Some(Overlay::Marked(data, g2(0x40 + (mode & 0x0F)))),
                _ => None,
            };
            if row > 0
                && text.is_some()
                && let Some(cell) = self
                    .overlays
                    .get_mut(row)
                    .and_then(|cells| cells.get_mut(usize::from(address)))
            {
                *cell = text;
            }
        }
    }

    /// The page is whole: it takes the place of what was on screen.
    fn end_page(&mut self) {
        let Some(at_ms) = self.receiving.take() else {
            return;
        };
        if self.changed {
            let Some(left) = self.pages_left.checked_sub(1) else {
                return;
            };
            self.pages_left = left;
            self.text = self.page_text();
            self.changed = false;
        }
        if let Some((_, last_sent, shown)) = &mut self.shown
            && *shown == self.text
        {
            *last_sent = at_ms;
            return;
        }
        if let Some((start, _, shown)) = self.shown.take() {
            self.keep(start, at_ms, shown);
        }
        if !self.text.is_empty() {
            self.shown = Some((at_ms, at_ms, self.text.clone()));
        }
    }

    fn keep(&mut self, start_ms: u64, end_ms: u64, text: String) {
        if end_ms > start_ms {
            self.cues.push(SubtitleCue {
                start_ms,
                end_ms: end_ms.min(start_ms.saturating_add(MAX_CUE_MS)),
                text,
            });
        }
    }

    /// The text inside the boxes of the page, one line per row.
    fn page_text(&self) -> String {
        let alphabet = match self.designation.or(self.region) {
            Some(region) => alphabet(region, self.national),
            None => self.home[usize::from(self.national & 7)],
        };
        let Some(alphabet) = alphabet else {
            return String::new();
        };
        let mut lines: Vec<String> = Vec::new();
        for (number, row) in self.rows.iter().enumerate() {
            let Some(row) = row else { continue };
            let mut line = String::new();
            let (mut boxed, mut mosaic) = (false, false);
            for (column, &code) in row.iter().enumerate() {
                match code {
                    0x0A => boxed = false,
                    0x0B => boxed = true,
                    0x00..=0x07 => mosaic = false,
                    0x10..=0x17 => mosaic = true,
                    _ => {}
                }
                // A control code takes the place of a character.
                let mut c = if code < 0x20 || mosaic && !(0x40..0x60).contains(&code) {
                    ' '
                } else {
                    alphabet.letter(code)
                };
                let mut mark = None;
                match self.overlays[number][column] {
                    Some(Overlay::Char(over)) => c = over,
                    Some(Overlay::Symbol(code)) => c = alphabet.symbol(code).unwrap_or(c),
                    Some(Overlay::Letter(code)) if code >= 0x20 => {
                        c = match alphabet {
                            Alphabet::Latin(_) => char::from(code),
                            Alphabet::Other(_) => alphabet.letter(code),
                        };
                    }
                    Some(Overlay::Marked(code, over)) if code >= 0x20 => {
                        c = char::from(code);
                        mark = over;
                    }
                    _ => {}
                }
                if boxed {
                    line.push(c);
                    line.extend(mark);
                }
            }
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if !line.is_empty() {
                lines.push(if alphabet == Alphabet::Other(HEBREW) {
                    reading_order(&line)
                } else {
                    line
                });
            }
        }
        lines.join("\n")
    }
}

/// A row of Hebrew in the order it is read. A teletext row holds its characters from left to
/// right as they show on screen, while text starts with the first letter read: the row is
/// turned around, except the numbers and Latin words, which read from left to right.
fn reading_order(row: &str) -> String {
    let row: Vec<char> = row.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(row.len());
    let mut end = row.len();
    while let Some(&last) = end.checked_sub(1).and_then(|at| row.get(at)) {
        let start = left_to_right_run(&row[..end]);
        if start < end {
            out.extend(&row[start..end]);
            end = start;
        } else {
            // A bracket shows mirrored in text that reads from right to left.
            out.push(match last {
                '(' => ')',
                ')' => '(',
                '<' => '>',
                '>' => '<',
                other => other,
            });
            end -= 1;
        }
    }
    out.into_iter().collect()
}

/// Where the number or Latin words that end `row` start: its length when there are none.
fn left_to_right_run(row: &[char]) -> usize {
    let sign = |c: char| matches!(c, '%' | '$' | '#' | '₪');
    let mut start = row.len();
    // `25%`: the sign goes with its number.
    if let [.., number, last] = row
        && sign(*last)
        && number.is_ascii_digit()
    {
        start -= 1;
    }
    loop {
        let word = row[..start]
            .iter()
            .rposition(|c| !c.is_ascii_alphanumeric())
            .map_or(0, |at| at + 1);
        if word == start {
            // Nothing before the separator: it is not part of the run.
            return start;
        }
        start = word;
        let Some((&separator, before)) = row[..start].split_last() else {
            return start;
        };
        let starts_with_digit = row[start].is_ascii_digit();
        if sign(separator) && starts_with_digit {
            return start - 1;
        }
        let previous = before
            .iter()
            .rposition(|c| !c.is_ascii_alphanumeric())
            .map_or(before, |at| &before[at + 1..]);
        let joins = match previous {
            [] => false,
            _ if previous.iter().any(char::is_ascii_alphabetic) => {
                matches!(separator, ' ' | '-' | '.' | ',' | ':' | '/' | '\'' | '&')
            }
            // Two numbers side by side are read one after the other, from the right.
            _ => starts_with_digit && matches!(separator, '-' | '.' | ',' | ':' | '/'),
        };
        if !joins {
            return start;
        }
        start -= 1;
    }
}

/// The character set region of an X/28/0 or M/29/0 packet (also /4).
fn designation(body: &[u8; COLUMNS]) -> Option<u8> {
    if !matches!(hamming_8_4(body[0])?, 0 | 4) {
        return None;
    }
    let triplet = hamming_24_18([body[1], body[2], body[3]])?;
    // Page function 0 (a page of text) and coding 0, then seven bits of G0/G2 designation,
    // the three lower ones being those of the page header.
    (triplet & 0x7F == 0).then(|| u8::try_from(triplet >> 10 & 0x0F).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hamming_codes_are_those_of_the_standard_and_mend_one_bit() {
        // EN 300 706 table 1.
        let codes = [
            0x15, 0x02, 0x49, 0x5E, 0x64, 0x73, 0x38, 0x2F, 0xD0, 0xC7, 0x8C, 0x9B, 0xA1, 0xB6,
            0xFD, 0xEA,
        ];
        for (value, code) in (0..).zip(codes) {
            assert_eq!(encode_8_4(value), code);
            for bit in 0..8 {
                assert_eq!(hamming_8_4(code ^ 1 << bit), Some(value));
            }
        }
        assert_eq!(hamming_8_4(0x15 ^ 0b11), None);

        let triplet = triplet(0x2_A5C3);
        assert_eq!(hamming_24_18(triplet), Some(0x2_A5C3));
        for bit in 0..24 {
            let mut wrong = triplet;
            wrong[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(hamming_24_18(wrong), Some(0x2_A5C3), "bit {bit}");
        }
        assert_eq!(
            hamming_24_18([triplet[0] ^ 0b11, triplet[1], triplet[2]]),
            None
        );
    }

    #[test]
    fn character_tables_have_one_character_per_code() {
        for table in [
            ENGLISH, GERMAN, SWEDISH, ITALIAN, FRENCH, SPANISH, CZECH, POLISH, TURKISH, SERBIAN,
            ROMANIAN, ESTONIAN, LATVIAN,
        ] {
            assert_eq!(table.chars().count(), NATIONAL_CODES.len(), "{table}");
        }
        assert_eq!(G2_LATIN.chars().count(), 96);
        assert_eq!(G2_GREEK.chars().count(), 96);
        assert_eq!(G2_CYRILLIC_END.chars().count(), 48);
        for set in [SERBIAN_CYRILLIC, RUSSIAN, UKRAINIAN, GREEK, HEBREW] {
            assert_eq!(set.chars().count(), 95, "{set}");
        }
    }

    /// Hamming 24/18, the check bits found by trying them all.
    fn triplet(value: u32) -> [u8; 3] {
        let data = (value & 1) << 2
            | (value >> 1 & 0x7) << 4
            | (value >> 4 & 0x7F) << 8
            | (value >> 11 & 0x7F) << 16;
        (0..64_u32)
            .map(|c| {
                data | c & 3
                    | (c >> 2 & 1) << 3
                    | (c >> 3 & 1) << 7
                    | (c >> 4 & 1) << 15
                    | (c >> 5) << 23
            })
            .map(|word| [word as u8, (word >> 8) as u8, (word >> 16) as u8])
            .find(|bytes| {
                let word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]);
                let checks = (1..=23)
                    .filter(|p| word >> (p - 1) & 1 == 1)
                    .fold(0, |all, p| all ^ p);
                checks == 0x1F && word.count_ones() % 2 == 1
            })
            .unwrap()
    }

    /// The data unit of one teletext packet of magazine 8.
    fn unit(row: u8, body: [u8; COLUMNS]) -> Vec<u8> {
        let mut out = vec![0x03, 44, 0xE8, 0xE4];
        let packet = [encode_8_4(row << 3 & 8), encode_8_4(row >> 1)];
        out.extend(packet.iter().chain(&body).map(|b| b.reverse_bits()));
        out
    }

    fn odd(byte: u8) -> u8 {
        if byte.count_ones() % 2 == 1 {
            byte
        } else {
            byte | 0x80
        }
    }

    /// The header of page `page` of magazine 8, a subtitle page sent whole.
    fn header(page: u8, national: u8) -> Vec<u8> {
        let mut body = [odd(b' '); COLUMNS];
        let controls = (national >> 2 & 1) << 1 | (national >> 1 & 1) << 2 | (national & 1) << 3;
        let fields = [page & 15, page >> 4, 0, 8, 0, 8, 0, controls];
        for (byte, field) in body.iter_mut().zip(fields) {
            *byte = encode_8_4(field);
        }
        unit(0, body)
    }

    fn row(number: u8, text: &[u8]) -> Vec<u8> {
        let mut body = [odd(b' '); COLUMNS];
        for (byte, c) in body.iter_mut().zip(text) {
            *byte = odd(*c);
        }
        unit(number, body)
    }

    fn pes(units: &[Vec<u8>]) -> Vec<u8> {
        [&[0x10][..], &units.concat()].concat()
    }

    const FRENCH_OPTION: u8 = 4;

    fn cue(start_ms: u64, end_ms: u64, text: &str) -> SubtitleCue {
        SubtitleCue {
            start_ms,
            end_ms,
            text: text.into(),
        }
    }

    #[test]
    fn a_page_is_the_text_of_its_boxes_until_the_next_one() {
        let mut d = Decoder::new(Some((8, 0x88)), Some("fra"));
        let first = [
            header(0x88, FRENCH_OPTION),
            row(20, b"no box\x0B\x0B\x07\x0D#t#  l@\x0A\x0A gone"),
            row(22, b"  \x0B\x0B\x03<Oui> & non\x0A\x0A"),
        ];
        d.push(1_000, &pes(&first));
        // Sent again, then another page of the magazine, then the clearing page.
        d.push(2_000, &pes(&first));
        d.push(3_000, &pes(&[header(0x01, 0), row(5, b"\x0B\x0Bnews")]));
        d.push(4_500, &pes(&[header(0x88, FRENCH_OPTION)]));
        // The last page has no end: it stays a few seconds.
        d.push(
            9_000,
            &pes(&[header(0x88, FRENCH_OPTION), row(22, b"\x0B\x0BFin")]),
        );
        assert_eq!(
            d.finish(),
            [
                cue(1_000, 4_500, "été là\n<Oui> & non"),
                cue(9_000, 13_000, "Fin")
            ]
        );
    }

    #[test]
    fn the_page_is_found_by_its_subtitle_flag_when_the_stream_does_not_name_it() {
        let mut d = Decoder::new(None, None);
        d.push(0, &pes(&[header(0x50, 0), row(20, b"\x0B\x0BHello #1")]));
        assert_eq!(d.finish(), [cue(0, 4_000, "Hello £1")]);
    }

    #[test]
    fn enhancement_packets_put_accents_and_alphabets() {
        // Row 20: an acute accent over the A of column 2, then `œ` at column 3.
        let place = |address: u32, mode: u32, data: u32| triplet(address | mode << 6 | data << 11);
        let mut body = [0; COLUMNS];
        body[0] = encode_8_4(0);
        let triplets = [
            place(40 + 20, 0x04, 0),
            place(2, 0x12, u32::from(b'A')),
            place(3, 0x0F, 0x7A),
            place(63, 0x1F, 0),
        ];
        for (to, from) in body[1..].as_chunks_mut::<3>().0.iter_mut().zip(triplets) {
            *to = from;
        }
        let mut d = Decoder::new(Some((8, 0x88)), None);
        let text = row(20, b"\x0B\x0BAoX");
        d.push(0, &pes(&[header(0x88, 0), text, unit(26, body)]));
        // The same page in the Polish region, the Cyrillic one, then one that does not exist.
        for (at, region) in [(5_000, 1), (8_000, 4), (11_000, 5)] {
            let mut body = [0; COLUMNS];
            body[0] = encode_8_4(0);
            body[1..4].copy_from_slice(&triplet(region << 10));
            let units = [header(0x88, 0), unit(28, body), row(20, b"\x0B\x0B[#|")];
            d.push(at, &pes(&units));
        }
        assert_eq!(
            d.finish(),
            [
                cue(0, 5_000, "A\u{301}œX"),
                cue(5_000, 8_000, "Ƶ#ś"),
                cue(8_000, 11_000, "Ћ#ж")
            ]
        );
    }

    #[test]
    fn the_language_of_the_track_gives_the_alphabet() {
        let read = |language: &str, national: u8, text: &[u8]| {
            let mut d = Decoder::new(Some((8, 0x88)), Some(language));
            let text = [b"\x0B\x0B", text].concat();
            d.push(0, &pes(&[header(0x88, national), row(20, &text)]));
            d.finish().pop().map(|c| c.text).unwrap_or_default()
        };
        assert_eq!(read("rus", 4, b"Priwet, moj drug!"), "Привет, мой друг!");
        assert_eq!(read("ukr", 5, b"Y&S"), "ІїС");
        assert_eq!(read("mkd", 0, b"NJ@"), "НЈЧ");
        // Serbian is sent in both alphabets.
        assert_eq!(read("srp", 0, b"NJ@"), "НЈЧ");
        assert_eq!(read("srp", 5, b"NJ@"), "NJČ");
        assert_eq!(read("ell", 7, b"Jak^"), "Καλή");
        // A Latin page of a Russian channel, and the Baltic alphabets of the same region.
        assert_eq!(read("rus", 0, b"Hello"), "Hello");
        assert_eq!(read("est", 2, b"["), "Ä");
        assert_eq!(read("est", 0, b"Tere"), "Tere");
        assert_eq!(read("ara", 7, b"AB"), "");
        // On screen the full stop is on the left, where the line ends.
        assert_eq!(read("heb", 5, b".mely"), "שלום.");
    }

    #[test]
    fn hebrew_rows_are_put_in_reading_order() {
        for (row, text) in [
            ("םולש", "שלום"),
            (".םולש", "שלום."),
            ("?25 ןב התא", "אתה בן 25?"),
            ("(25%) הנש", "שנה (25%)"),
            ("12:30 העשב 3 2", "2 3 בשעה 12:30"),
            ("!New York-ב", "ב-New York!"),
            ("Hello there", "Hello there"),
            ("- ןכ", "כן -"),
        ] {
            assert_eq!(reading_order(row), text, "{row}");
        }
    }

    #[test]
    fn a_page_is_put_together_only_when_it_changes_and_not_without_end() {
        let mut d = Decoder::new(Some((8, 0x88)), None);
        d.push(0, &pes(&[header(0x88, 0), row(20, b"\x0B\x0BHi")]));
        // The same header without C4 (erase): the rows stay.
        let mut fields = [odd(b' '); COLUMNS];
        for (byte, field) in fields.iter_mut().zip([8, 8, 0, 0, 0, 8, 0, 0]) {
            *byte = encode_8_4(field);
        }
        let again = pes(&[unit(0, fields)]);
        for at in 1..1_000 {
            d.push(at, &again);
        }
        assert_eq!(d.pages_left, MAX_PAGES - 1);
        d.pages_left = 1;
        let page = |text: &[u8]| pes(&[header(0x88, 0), row(20, text)]);
        for (at, text) in [(2_000, b"\x0B\x0BNo"), (3_000, b"\x0B\x0BOh")] {
            d.push(at, &page(text));
        }
        assert_eq!(d.finish(), [cue(0, 2_000, "Hi"), cue(2_000, 6_000, "No")]);
    }

    #[test]
    fn damaged_units_are_left_out() {
        let good = pes(&[header(0x88, 0), row(20, b"\x0B\x0BHi")]);
        for cut in 0..good.len() {
            let mut d = Decoder::new(None, None);
            d.push(0, &good[..cut]);
            assert!(d.finish().is_empty());
        }
    }
}
