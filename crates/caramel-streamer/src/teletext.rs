//! Teletext subtitles of TV recordings (ETSI EN 300 706, carried as EN 300 472 says) read as
//! text cues (`CAR-379`).
//!
//! A teletext page is a grid of 25 rows of 40 characters. A subtitle page is sent when its
//! text changes, often again in between, and its text is what lies inside "boxes": the rest
//! of the page is transparent. Colours and places are dropped, as for every text subtitle.
//!
//! Read: the Latin alphabets, with their national variants and the accents of the X/26
//! packets. A page in Cyrillic, Greek, Arabic or Hebrew gives no cue.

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

/// The alphabet of a page (EN 300 706 table 32): `region` is the upper four bits of the
/// character set code, `national` its three lower bits, from the page header.
fn alphabet(region: u8, national: u8) -> Option<&'static str> {
    Some(match (region, national) {
        (1, 0) => POLISH,
        (0 | 2, 0) => ENGLISH,
        (0 | 1 | 2 | 4, 1) => GERMAN,
        (0..=2, 2) => SWEDISH,
        (4, 2) => ESTONIAN,
        (0..=2, 3) => ITALIAN,
        (4, 3) => LATVIAN,
        (0..=2, 4) => FRENCH,
        (0 | 2, 5) => SPANISH,
        (3, 5) => SERBIAN,
        (0 | 1 | 4, 6) => CZECH,
        (2 | 6, 6) => TURKISH,
        (3, 7) => ROMANIAN,
        _ => return None,
    })
}

/// The character set region a channel of this language uses without saying so, since the TV
/// sets sold in the country already have it. `None` for an alphabet not read here.
fn home_region(language: Option<&str>) -> Option<u8> {
    match language {
        Some("pol") => Some(1),
        Some("tur") => Some(2),
        Some("hrv" | "scr" | "slv" | "bos" | "ron" | "rum") => Some(3),
        Some("est" | "lav" | "lit") => Some(4),
        Some(
            "rus" | "ukr" | "bul" | "bel" | "mkd" | "mac" | "ell" | "gre" | "ara" | "heb" | "fas"
            | "per",
        ) => None,
        _ => Some(0),
    }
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
    /// A basic Latin character and the mark over it.
    Marked(u8, Option<char>),
}

/// Reads one teletext subtitle page out of a stream.
pub(crate) struct Decoder {
    /// Magazine (1 to 8) and page; the first subtitle page seen when unknown.
    page: Option<(u8, u8)>,
    /// The region the channel's language says, used when no packet names one.
    home: Option<u8>,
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
            home: home_region(language),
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
                0x0F => g2(data).map(Overlay::Char),
                0x10 if data == b'*' => Some(Overlay::Char('@')),
                0x09 | 0x10 => Some(Overlay::Marked(data, None)),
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
        let national = match self.designation.or(self.region) {
            Some(region) => alphabet(region, self.national),
            // Not every option of a home region exists: the others are those of region 0.
            None => self.home.and_then(|home| {
                alphabet(home, self.national).or_else(|| alphabet(0, self.national))
            }),
        };
        let Some(national) = national else {
            return String::new();
        };
        let letter = |code: u8| match NATIONAL_CODES.iter().position(|c| *c == code) {
            Some(at) => national.chars().nth(at).unwrap_or(' '),
            None if code == 0x7F => '■',
            None => char::from(code),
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
                    letter(code)
                };
                let mut mark = None;
                match self.overlays[number][column] {
                    Some(Overlay::Char(over)) => c = over,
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
                lines.push(line);
            }
        }
        lines.join("\n")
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
        // The same page in the Polish region, then in the Cyrillic one, which is not read.
        for (at, region) in [(5_000, 1), (8_000, 4)] {
            let mut body = [0; COLUMNS];
            body[0] = encode_8_4(0);
            body[1..4].copy_from_slice(&triplet(region << 10));
            let units = [header(0x88, 0), unit(28, body), row(20, b"\x0B\x0B[#|")];
            d.push(at, &pes(&units));
        }
        assert_eq!(
            d.finish(),
            [cue(0, 5_000, "A\u{301}œX"), cue(5_000, 8_000, "Ƶ#ś")]
        );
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
