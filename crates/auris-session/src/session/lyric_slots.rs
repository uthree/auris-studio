//! How a lyric's moras share notes.
//!
//! A mora is a unit of the language, not of the melody. Two of them need no note of their own:
//! a held long vowel — ー, or a vowel repeating the one before it as in さあ — may be sung as
//! the end of the previous note, and a sokuon っ is the rest after a note rather than a note.
//! Everything else takes a note, so a phrase fits any note count between "every mora but っ
//! on its own note" and "every long vowel held as well". Nothing here guesses: a phrase that
//! fits neither way is reported, and a grouping is only ever written when it is asked for.

use auris_vocal::{JapaneseDictionary, split_kana_lyric, split_kana_moras, spoken_kana_lyric};

use super::lyrics::read_lyrics;
use serde::Serialize;

/// Separates notes in a grouped reading: `さあ|い|こ|う` sings さあ on one note.
pub const NOTE_SEPARATOR: char = '|';

/// What a mora asks of the melody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoraSlot {
    /// Needs a note of its own.
    Note,
    /// A held long vowel: a note of its own, or the end of the previous note.
    Hold,
    /// A sokuon: no note, but a rest after the previous note.
    Rest,
}

const PLAIN_VOWELS: [&str; 5] = ["a", "i", "u", "e", "o"];

/// Classifies each mora. `word_starts` lists moras that begin a word; a repeated vowel there
/// is the next word's first sound (きみに いま), never a held vowel.
pub(crate) fn mora_slots(moras: &[(&str, &[String])], word_starts: &[usize]) -> Vec<MoraSlot> {
    moras
        .iter()
        .enumerate()
        .map(|(at, (text, phonemes))| {
            if at == 0 {
                return MoraSlot::Note;
            }
            if *phonemes == ["ʔ"] {
                return MoraSlot::Rest;
            }
            let repeated = matches!(phonemes, [vowel] if PLAIN_VOWELS.contains(&vowel.as_str())
                && moras[at - 1].1.last() == Some(vowel))
                && !word_starts.contains(&at);
            if *text == "ー" || repeated {
                MoraSlot::Hold
            } else {
                MoraSlot::Note
            }
        })
        .collect()
}

/// Whether each mora is the second half of a heavy syllable: a held long vowel, っ, ん, or
/// い after あ or お inside a word (あい, おい; うい and えい are too often two words or a long vowel to tell). Such a mora cannot start a foot.
pub(crate) fn dependent_moras(
    moras: &[(&str, &[String])],
    slots: &[MoraSlot],
    word_starts: &[usize],
) -> Vec<bool> {
    moras
        .iter()
        .enumerate()
        .map(|(at, (_, phonemes))| {
            if at == 0 || word_starts.contains(&at) {
                return false;
            }
            let diphthong = matches!(phonemes, [i] if i == "i")
                && moras[at - 1].1.last().is_some_and(|v| v == "a" || v == "o");
            slots[at] != MoraSlot::Note || *phonemes == ["ɴ"] || diphthong
        })
        .collect()
}

/// Mora counts of the phrase's two-mora feet (拍, the タクト of 中道 1980).
///
/// Japanese verse and song are counted in pairs of moras: 7-5 is four beats of two moras
/// each, with the odd mora held or followed by a rest (ふる|いけ|や・). The pairing starts
/// afresh at every word group, never pairs across a heavy syllable (かた|かっ|た, not
/// かた|か|った), and leaves a mora alone where pairing it would split the next syllable.
/// A lone mora is where a melody puts its pickup, held note or rest.
pub(crate) fn feet(dependent: &[bool], word_starts: &[usize]) -> Vec<usize> {
    let mut sizes = Vec::new();
    let mut at = 0;
    let starts_group = |at: usize| word_starts.contains(&at);
    while at < dependent.len() {
        let pairs = at + 1 < dependent.len()
            && !starts_group(at + 1)
            && (dependent[at + 1]
                || at + 2 >= dependent.len()
                || starts_group(at + 2)
                || !dependent[at + 2]);
        let size = if pairs { 2 } else { 1 };
        sizes.push(size);
        at += size;
    }
    sizes
}

/// The fewest and most notes a phrase can be sung on.
pub(crate) fn note_range(slots: &[MoraSlot]) -> (usize, usize) {
    let most = slots.iter().filter(|s| **s != MoraSlot::Rest).count();
    let holds = slots.iter().filter(|s| **s == MoraSlot::Hold).count();
    (most - holds, most)
}

/// Group sizes laying the phrase on `notes` notes, or `None` outside [`note_range`]. Long
/// vowels join their notes from the end of the phrase first, where a held note is usual.
pub(crate) fn note_groups(slots: &[MoraSlot], notes: usize) -> Option<Vec<usize>> {
    let (fewest, most) = note_range(slots);
    if slots.is_empty() || notes < fewest || notes > most {
        return None;
    }
    let mut merge = most - notes;
    let mut joins: Vec<bool> = slots.iter().map(|s| *s == MoraSlot::Rest).collect();
    for at in (0..slots.len()).rev() {
        if merge == 0 {
            break;
        }
        if slots[at] == MoraSlot::Hold {
            joins[at] = true;
            merge -= 1;
        }
    }
    let mut sizes = Vec::new();
    for join in joins {
        match sizes.last_mut() {
            Some(size) if join => *size += 1,
            _ => sizes.push(1),
        }
    }
    Some(sizes)
}

/// Spells `sizes` as a grouped reading, with a space before each word that starts a note so
/// that the particle rule still knows where words end.
pub(crate) fn grouped_reading(texts: &[&str], sizes: &[usize], word_starts: &[usize]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for size in sizes {
        if at > 0 {
            out.push(NOTE_SEPARATOR);
            if word_starts.contains(&at) {
                out.push(' ');
            }
        }
        for text in &texts[at..at + size] {
            out.push_str(text);
        }
        at += size;
    }
    out
}

/// Zero-based mora indices where whitespace-separated words begin in a kana reading.
pub(crate) fn explicit_word_starts(reading: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut offset = 0usize;
    for chunk in reading.split_whitespace() {
        let Some(moras) = split_kana_moras(chunk) else {
            return Vec::new();
        };
        if !moras.is_empty() {
            starts.push(offset);
            offset += moras.len();
        }
    }
    starts
}

/// A kana reading's moras, pronounced the way the dictionary hears the written text.
///
/// Kana spells a long o as おう and a long e as えい — りょうて, せんせい — and 言う as いう,
/// though they are said *ryoote*, *sensee* and *yuu*. Kana alone cannot always tell: the う of
/// 行こう is held, that of 憩う is not, and both are いこう. The written text can, so the reading
/// is aligned with the dictionary's, mora by mora, and wherever the two run together the
/// dictionary's pronunciation is sung, as long as the kana can be read that way
/// ([`sings_as`](auris_vocal::sings_as)). Where they part — a deliberate reading, or a word the
/// dictionary misreads — the reading is sung as [`spoken_kana_lyric`] reads it, and only there:
/// one such word says nothing about the rest of the line. The text of each mora stays as
/// spelt.
pub(crate) fn spoken_reading(
    text: &str,
    reading: &str,
    dictionary: Option<&JapaneseDictionary>,
) -> Option<Vec<(String, Vec<String>)>> {
    let mut moras = spoken_kana_lyric(reading, dictionary)?;
    let Some(heard) = dictionary.and_then(|d| read_lyrics(text, Some(d)).ok()) else {
        return Some(moras);
    };
    let heard: Vec<Vec<String>> = heard
        .into_iter()
        .flat_map(|phrase| phrase.moras)
        .map(|mora| mora.phonemes)
        .collect();
    let plain = split_kana_lyric(reading)?;
    let word_starts = explicit_word_starts(reading);
    let pairs = align_moras(&plain, &heard);
    for (at, &pair) in pairs.iter().enumerate() {
        let Some(with) = pair else { continue };
        // A mora that happens to match inside words that differ proves nothing; a neighbour
        // matched alongside it says both are in the same word.
        let beside = (at > 0 && with > 0 && pairs[at - 1] == Some(with - 1))
            || pairs.get(at + 1) == Some(&Some(with + 1));
        let written = plain[at].0.as_str();
        // A space right before は/へ explicitly marks a word start (e.g. "わたしは はしる"),
        // so keep its written reading there; elsewhere trust the kanji text's particle reading.
        let explicit_word_start = at > 0 && word_starts.contains(&at);
        let dictionary_particle = at > 0
            && !explicit_word_start
            && ((written == "は" && heard[with].as_slice() == ["w", "a"])
                || (written == "へ" && heard[with].as_slice() == ["e"]));
        if beside && (matches!(written, "う" | "い") || dictionary_particle) {
            moras[at].1.clone_from(&heard[with]);
        }
    }
    Some(moras)
}

/// The heard mora each spelt one is, where a spelling and a hearing agree: the longest common
/// subsequence of the two. All `None` where the two are too long to compare.
fn align_moras(plain: &[(String, Vec<String>)], heard: &[Vec<String>]) -> Vec<Option<usize>> {
    /// Cells of the comparison table: lyrics a person would sing are far below it.
    const MOST_CELLS: usize = 16_000_000;
    let mut pairs = vec![None; plain.len()];
    let width = heard.len() + 1;
    if (plain.len() + 1).saturating_mul(width) > MOST_CELLS {
        return pairs;
    }
    let agrees = |at: usize, with: usize| {
        let (written, spelt) = &plain[at];
        let previous = with.checked_sub(1).map(|before| heard[before].as_slice());
        auris_vocal::sings_as(written, spelt, &heard[with], previous)
    };
    // lengths[at * width + with]: the most pairs left from those two positions on.
    let mut lengths = vec![0u32; (plain.len() + 1) * width];
    for at in (0..plain.len()).rev() {
        for with in (0..heard.len()).rev() {
            let skip = lengths[(at + 1) * width + with].max(lengths[at * width + with + 1]);
            lengths[at * width + with] = match agrees(at, with) {
                true => skip.max(lengths[(at + 1) * width + with + 1] + 1),
                false => skip,
            };
        }
    }
    let (mut at, mut with) = (0, 0);
    while at < plain.len() && with < heard.len() {
        let here = lengths[at * width + with];
        if agrees(at, with) && here == lengths[(at + 1) * width + with + 1] + 1 {
            pairs[at] = Some(with);
            at += 1;
            with += 1;
        } else if here == lengths[(at + 1) * width + with] {
            at += 1;
        } else {
            with += 1;
        }
    }
    pairs
}

/// One note of a grouped reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoteGroup {
    /// The kana sung on this note.
    pub(crate) text: String,
    /// Its phonemes; a final っ contributes none, because it is the rest that follows.
    pub(crate) phonemes: Vec<String>,
    /// Whether the note ends in っ and so needs a rest after it.
    pub(crate) rest_after: bool,
}

/// A grouped reading with every space between two kana of one group made a cut as well.
///
/// [`grouped_reading`] writes a space only straight after a '|', where it marks a word. A space
/// *inside* a group is therefore never one it wrote: composers put one between lines or words
/// and leave the '|' out (`…|で き|…`), meaning two notes. Reading that as two moras on one
/// note refused thirty such calls in a week; it is read as the cut it was meant to be, with
/// the space kept so the word still starts there.
fn separate_spaced_notes(reading: &str) -> String {
    reading
        .split(NOTE_SEPARATOR)
        .map(|piece| {
            let inner = piece.trim();
            let lead = &piece[..piece.len() - piece.trim_start().len()];
            let tail = &piece[piece.trim_end().len()..];
            let words: Vec<&str> = inner.split_whitespace().collect();
            format!("{lead}{}{tail}", words.join(&format!("{NOTE_SEPARATOR} ")))
        })
        .collect::<Vec<_>>()
        .join(&NOTE_SEPARATOR.to_string())
}

/// Reads a reading containing [`NOTE_SEPARATOR`] into one group per note.
///
/// A space between two kana of one group is a cut too (see `separate_spaced_notes`).
///
/// The phrase is read whole — ー needs the vowel before it and は needs its words — and then
/// cut where the separators are. Only a held long vowel or a final っ may share a note, so a
/// grouping can never hide two sung moras on one note.
pub(crate) fn read_note_groups(
    text: &str,
    reading: &str,
    dictionary: Option<&JapaneseDictionary>,
) -> Result<Vec<NoteGroup>, String> {
    if let Some(at) = reading
        .split(NOTE_SEPARATOR)
        .position(|piece| piece.trim().is_empty())
    {
        return Err(format!(
            "Note group {} of the reading is empty; put kana between every '|'",
            at + 1
        ));
    }
    let spaced = separate_spaced_notes(reading);
    let pieces: Vec<&str> = spaced.split(NOTE_SEPARATOR).collect();
    let whole: String = pieces.concat();
    let moras = spoken_reading(text, whole.trim(), dictionary)
        .filter(|moras| !moras.is_empty())
        .ok_or("The grouped reading must be kana")?;
    let mut sizes = Vec::with_capacity(pieces.len());
    let mut before = 0;
    for end in 1..=pieces.len() {
        let prefix = split_kana_moras(pieces[..end].concat().trim())
            .ok_or("The grouped reading must be kana")?;
        let counted = prefix.len();
        // A cut inside きょ reads き on its own, which the whole phrase never does.
        let whole_prefix = moras.get(..counted).map(|m| m.iter().map(|(t, _)| t));
        if counted == before || whole_prefix.is_none_or(|texts| !texts.eq(prefix.iter())) {
            return Err(format!(
                "Note group {end} of the reading cuts a mora in two; keep small kana with their base"
            ));
        }
        sizes.push(counted - before);
        before = counted;
    }
    if before != moras.len() {
        return Err("The grouped reading could not be cut into notes".into());
    }
    let borrowed: Vec<(&str, &[String])> = moras
        .iter()
        .map(|(text, phonemes)| (text.as_str(), phonemes.as_slice()))
        .collect();
    let slots = mora_slots(&borrowed, &[]);
    let mut groups = Vec::with_capacity(sizes.len());
    let mut at = 0;
    for (index, size) in sizes.into_iter().enumerate() {
        let range = at..at + size;
        at += size;
        let text: String = moras[range.clone()]
            .iter()
            .map(|(t, _)| t.as_str())
            .collect();
        if slots[range.start] == MoraSlot::Rest {
            return Err(format!(
                "Note group {} \"{text}\" starts with っ; っ is the rest after a note, so write it at the end of the previous group",
                index + 1
            ));
        }
        let shared = &slots[range.start + 1..range.end];
        let rest_after = shared.last() == Some(&MoraSlot::Rest);
        let held = &shared[..shared.len() - usize::from(rest_after)];
        // ん or a bare vowel after the first mora (さん, あい) is sung on the same note in pop
        // singing, as long as it is the only extra sung mora; the singer splits it from there.
        let tail = range.start + 1;
        let tucked = |at: usize| auris_vocal::tucks_under_previous(&moras[at].0);
        let ok = held.iter().enumerate().all(|(offset, slot)| {
            *slot == MoraSlot::Hold || (offset == 0 && tucked(tail) && held.len() == 1)
        });
        if !ok {
            return Err(format!(
                "Note group {} \"{text}\" puts {size} moras on one note; only a held long vowel (ー, or a repeated vowel as in さあ), one ん or one bare vowel after the first mora (さん, あい) and a final っ may share a note",
                index + 1
            ));
        }
        groups.push(NoteGroup {
            text,
            phonemes: moras[range]
                .iter()
                .flat_map(|(_, phonemes)| phonemes.iter())
                .filter(|phoneme| *phoneme != "ʔ")
                .cloned()
                .collect(),
            rest_after,
        });
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots_of(kana: &str) -> Vec<MoraSlot> {
        let moras = auris_vocal::split_kana_lyric(kana).unwrap();
        let borrowed: Vec<(&str, &[String])> = moras
            .iter()
            .map(|(t, p)| (t.as_str(), p.as_slice()))
            .collect();
        mora_slots(&borrowed, &[])
    }

    #[test]
    fn long_vowels_hold_and_sokuon_rests() {
        use MoraSlot::*;
        assert_eq!(slots_of("さあ"), [Note, Hold]);
        assert_eq!(slots_of("こーひー"), [Note, Hold, Note, Hold]);
        assert_eq!(slots_of("まって"), [Note, Rest, Note]);
        // A different vowel is a new sound, not a held one.
        assert_eq!(slots_of("かお"), [Note, Note]);
        // ん is sung on a note of its own.
        assert_eq!(slots_of("さん"), [Note, Note]);
    }

    /// The kana's feet joined with '|', words starting at the given moras.
    fn feet_of(kana: &str, word_starts: &[usize]) -> String {
        let moras = auris_vocal::split_kana_lyric(kana).unwrap();
        let borrowed: Vec<(&str, &[String])> = moras
            .iter()
            .map(|(t, p)| (t.as_str(), p.as_slice()))
            .collect();
        let slots = mora_slots(&borrowed, word_starts);
        let dependent = dependent_moras(&borrowed, &slots, word_starts);
        let mut at = 0;
        feet(&dependent, word_starts)
            .into_iter()
            .map(|size| {
                let foot: String = borrowed[at..at + size].iter().map(|(t, _)| *t).collect();
                at += size;
                foot
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn feet_pair_moras_without_splitting_a_syllable() {
        // 中道's examples: 古池や leaves its last mora alone, 固かった is three feet.
        assert_eq!(feet_of("ふるいけや", &[]), "ふる|いけ|や");
        assert_eq!(feet_of("かたかった", &[]), "かた|かっ|た");
        // ジングルベル is felt in feet, not moras.
        assert_eq!(feet_of("じんぐるべる", &[]), "じん|ぐる|べる");
        // A heavy syllable is never split: こ stays alone rather than pair with わ of わい.
        assert_eq!(feet_of("こわい", &[]), "こ|わい");
        assert_eq!(feet_of("こーひー", &[]), "こー|ひー");
        // Pairing starts again at each word: きみを まって, not きみ|をま|って.
        assert_eq!(feet_of("きみをまって", &[0, 3]), "きみ|を|まっ|て");
        // Without the boundary the same kana pairs straight through.
        assert_eq!(feet_of("きみをまって", &[]), "きみ|を|まっ|て");
        assert_eq!(feet_of("さくらさいた", &[0, 3]), "さく|ら|さい|た");
    }

    #[test]
    fn a_repeated_vowel_that_starts_a_word_is_not_held() {
        let moras = auris_vocal::split_kana_lyric("きみにいま").unwrap();
        let borrowed: Vec<(&str, &[String])> = moras
            .iter()
            .map(|(t, p)| (t.as_str(), p.as_slice()))
            .collect();
        assert_eq!(mora_slots(&borrowed, &[0, 3])[3], MoraSlot::Note);
        assert_eq!(mora_slots(&borrowed, &[])[3], MoraSlot::Hold);
    }

    #[test]
    fn groups_cover_exactly_the_range_and_merge_from_the_end() {
        // さあ いっしょに ゆこー: 9 moras, っ rests, two holds.
        let slots = slots_of("さあいっしょにゆこー");
        assert_eq!(note_range(&slots), (6, 8));
        assert_eq!(note_groups(&slots, 8).unwrap(), [1, 1, 2, 1, 1, 1, 1, 1]);
        assert_eq!(note_groups(&slots, 7).unwrap(), [1, 1, 2, 1, 1, 1, 2]);
        assert_eq!(note_groups(&slots, 6).unwrap(), [2, 2, 1, 1, 1, 2]);
        assert!(note_groups(&slots, 5).is_none());
        assert!(note_groups(&slots, 9).is_none());
        let moras = auris_vocal::split_kana_moras("さあいっしょにゆこー").unwrap();
        let texts: Vec<&str> = moras.iter().map(String::as_str).collect();
        assert_eq!(
            grouped_reading(&texts, &[2, 2, 1, 1, 1, 2], &[2]),
            "さあ| いっ|しょ|に|ゆ|こー"
        );
    }

    #[test]
    fn a_grouped_reading_puts_holds_on_one_note_and_drops_the_closure() {
        let groups = read_note_groups("", "さあ| いっ|しょ|に", None).unwrap();
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[0].phonemes, ["s", "a", "a"]);
        assert!(!groups[0].rest_after);
        assert_eq!(groups[1].text, "いっ");
        assert_eq!(groups[1].phonemes, ["i"]);
        assert!(groups[1].rest_after);
    }

    #[test]
    fn a_reading_sings_the_long_vowels_the_dictionary_hears() {
        let Some(folder) = std::env::var_os("AURIS_JAPANESE_DICTIONARY") else {
            return;
        };
        let dictionary = JapaneseDictionary::load(std::path::Path::new(&folder)).unwrap();
        let sung = |text: &str, reading: &str| -> Vec<Vec<String>> {
            spoken_reading(text, reading, Some(&dictionary))
                .unwrap()
                .into_iter()
                .map(|(_, phonemes)| phonemes)
                .collect()
        };
        // 両手 is リョーテ and 先生 is センセー, however the reading spells them.
        assert_eq!(sung("両手で", "りょうてで")[1], ["o"]);
        assert_eq!(sung("先生", "せんせい")[3], ["e"]);
        // 思う really ends in u.
        assert_eq!(sung("思う", "おもう")[2], ["ɯ"]);
        // A reading that differs elsewhere is deliberate there and nowhere else.
        assert_eq!(sung("両手で", "りょうてに")[1], ["o"]);
        assert_eq!(sung("両手で", "りょうてに")[3], ["n", "i"]);
        // The dictionary misreads 灯り as ともり; もう and 行こう are still heard.
        let line = sung(
            "街の灯りもう見えて\n行こう",
            "まちのあかりもうみえて\nいこう",
        );
        assert_eq!(line[3..6].concat().concat(), "akaɾi");
        assert_eq!(line[7], ["o"]);
        assert_eq!(line[13], ["o"]);
        // The written text outranks what bare kana sounds like, in both directions.
        assert_eq!(sung("憩う", "いこう")[2], ["ɯ"]);
        assert_eq!(sung("寄り添う", "よりそう")[3], ["ɯ"]);
        assert_eq!(sung("会おう", "あおう")[2], ["o"]);
        assert_eq!(sung("目を見て言うよ", "めをみていうよ")[4], ["j", "ɯ"]);
        // The space in the reading still says はしる is a verb, whatever the dictionary hears.
        assert_eq!(sung("私は はしる", "わたしは はしる")[4], ["h", "a"]);
        // Without spaces in the reading, kanji text still identifies particle は.
        assert_eq!(sung("今日は晴れた", "きょうははれた")[2], ["w", "a"]);
        assert_eq!(sung("今日は晴れた", "きょうははれた")[3], ["h", "a"]);
        // Another reading of a word is sung as given.
        assert_eq!(sung("永遠", "とわ"), [["t", "o"], ["w", "a"]]);
        // Without a dictionary there is nothing to ask.
        assert_eq!(
            spoken_reading("両手", "りょうて", None).unwrap()[1].1,
            ["ɯ"]
        );
        // A grouped reading may then hold that vowel on one note.
        let groups = read_note_groups("両手で", "りょう|て|で", Some(&dictionary)).unwrap();
        assert_eq!(groups[0].phonemes, ["ɾʲ", "o", "o"]);
    }

    #[test]
    fn a_moraic_nasal_or_a_bare_vowel_may_ride_on_the_note_before_it() {
        let groups = read_note_groups("", "さん|ぽ", None).unwrap();
        assert_eq!(groups[0].text, "さん");
        assert_eq!(groups[0].phonemes.len(), 3, "{:?}", groups[0].phonemes);
        let groups = read_note_groups("", "あい|たい", None).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].phonemes, ["t", "a", "i"]);
        // One tucked mora only: a third sung mora still needs a note of its own.
        assert!(read_note_groups("", "さんい|く", None).is_err());
    }

    #[test]
    fn a_space_inside_a_group_cuts_it_like_a_bar() {
        // The shape composers wrote: lines run together with a space and no '|'.
        let texts = |reading: &str| -> Vec<String> {
            read_note_groups("", reading, None)
                .unwrap()
                .into_iter()
                .map(|group| group.text)
                .collect()
        };
        assert_eq!(
            texts("そ|こ|で き|え|て"),
            ["そ", "こ", "で", "き", "え", "て"]
        );
        // A space straight after a bar marks a word and changes nothing.
        assert_eq!(texts("さあ| いっ|しょ|に"), ["さあ", "いっ", "しょ", "に"]);
        // A held vowel still shares its note across the new cut.
        assert_eq!(texts("こー ひー|を"), ["こー", "ひー", "を"]);
        assert_eq!(separate_spaced_notes("で き| よ"), "で| き| よ");
    }

    #[test]
    fn a_grouped_reading_refuses_to_hide_sung_moras() {
        assert!(
            read_note_groups("", "さく|ら", None)
                .unwrap_err()
                .contains("2 moras")
        );
        assert!(
            read_note_groups("", "ま|って", None)
                .unwrap_err()
                .contains("starts with っ")
        );
        assert!(
            read_note_groups("", "き|ょう", None)
                .unwrap_err()
                .contains("cuts a mora")
        );
        assert!(
            read_note_groups("", "さ||く", None)
                .unwrap_err()
                .contains("empty")
        );
    }
}
