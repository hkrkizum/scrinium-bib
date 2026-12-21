//! Offline comparison of a pasted example with formatted CSL output.

const INPUT_LIMIT: usize = 4096;
const TOKEN_LIMIT: usize = 160;

/// Return the closer of the citation and bibliography matches, from 0 to 100.
/// This ranks formatting similarities, not publication compliance. Compare at
/// most 4096 characters and 160 structural tokens from each input.
pub fn score(example: &str, citation: &str, bibliography: &str) -> u8 {
    let example = Sample::new(example);
    if example.text.is_empty() {
        return 0;
    }
    example
        .compare(&Sample::new(citation))
        .max(example.compare(&Sample::new(bibliography)))
}

struct Sample {
    text: String,
    shape: Vec<char>,
}

impl Sample {
    fn new(input: &str) -> Self {
        let text = normalize(input);
        let shape = tokens(&text);
        Self { text, shape }
    }

    fn compare(&self, other: &Self) -> u8 {
        if other.text.is_empty() {
            return 0;
        }
        if self.text == other.text {
            return 100;
        }
        let (a, b) = (&self.shape, &other.shape);
        // For short numeric citations the enclosure matters more than how
        // many references were cited. Keep ranges distinct from lists.
        let score = match (numeric(a), numeric(b)) {
            (Some(x), Some(y)) if x == y => 80 + closeness(a, b) * 17 / 100,
            (Some('^'), Some('N')) | (Some('N'), Some('^')) => 75,
            (Some(_), Some(_)) => 25,
            (Some(_), None) | (None, Some(_)) => 0,
            (None, None) => {
                if a.iter().all(|c| *c == 'W') || b.iter().all(|c| *c == 'W') {
                    // Do not treat two pieces of unstructured prose as a match.
                    return 0;
                }
                // Compare both field shapes and their separators. The second
                // comparison reduces sensitivity to author and title lengths.
                let marks = |shape: &[char]| {
                    shape
                        .iter()
                        .copied()
                        .filter(|c| !c.is_alphanumeric())
                        .collect::<Vec<_>>()
                };
                let combined = (closeness(a, b) * 3 + closeness(&marks(a), &marks(b))) / 4;
                let weight = if label(a) == label(b) { 97 } else { 78 };
                combined * weight / 100
            }
        };
        score as u8
    }
}

fn numeric(shape: &[char]) -> Option<char> {
    if shape.contains(&'N')
        && shape
            .iter()
            .all(|c| matches!(c, 'N' | '^' | '(' | ')' | '[' | ']' | ',' | ';' | '-' | '.'))
    {
        shape.first().copied()
    } else {
        None
    }
}

fn label(shape: &[char]) -> Option<char> {
    match shape {
        [left @ ('[' | '('), 'N', ..] => Some(*left),
        ['N', '.', ..] => Some('.'),
        ['^', ..] => Some('^'),
        _ => None,
    }
}

fn normalize(input: &str) -> String {
    let mut text = String::new();
    let mut space = false;
    let mut raised = false;
    for ch in input.chars().take(INPUT_LIMIT) {
        if ch.is_whitespace() {
            space = !text.is_empty();
            continue;
        }
        if space {
            text.push(' ');
            space = false;
        }
        let next = match ch {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(ch as u32 - 0xfee0).unwrap_or(ch),
            '\u{3001}' => ',',
            '\u{3002}' => '.',
            '\u{3010}' => '[',
            '\u{3011}' => ']',
            '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{207b}' => '-',
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            _ => ch,
        };
        if let Some(digit) =
            "\u{2070}\u{b9}\u{b2}\u{b3}\u{2074}\u{2075}\u{2076}\u{2077}\u{2078}\u{2079}"
                .chars()
                .position(|d| d == next)
        {
            if !raised {
                text.push('^');
            }
            text.push(char::from(b'0' + digit as u8));
            raised = true;
        } else {
            text.extend(next.to_lowercase());
            raised = false;
        }
    }
    text.replace("<sup>", "^").replace("</sup>", "")
}

// Preserve punctuation verbatim. Replace changing data by a single symbol
// for a word run, an initial, a number, a year, or a formatting convention.
fn tokens(mut rest: &str) -> Vec<char> {
    let mut shape = Vec::new();
    while let Some(ch) = rest.chars().next() {
        if shape.len() == TOKEN_LIMIT {
            break;
        }
        let (token, bytes) = if rest.starts_with("https://") || rest.starts_with("http://") {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let link = &rest[..end];
            let kind = if link.contains("doi.org/") { 'D' } else { 'U' };
            (kind, link.trim_end_matches(['.', ',', ';']).len())
        } else if rest.starts_with("et al.") {
            ('E', 6)
        } else if ch.is_ascii_digit() {
            let n = rest.bytes().take_while(u8::is_ascii_digit).count();
            if n == 4 && matches!(ch, '1' | '2') {
                let suffix = rest.as_bytes().get(n).is_some_and(u8::is_ascii_lowercase);
                ('Y', n + usize::from(suffix))
            } else {
                ('N', n)
            }
        } else if ch.is_alphabetic() {
            let n = rest
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(rest.len());
            let token = match &rest[..n] {
                "doi" => 'F',
                "pmid" | "pmcid" => 'P',
                _ if n == 1 => 'I',
                _ => 'W',
            };
            (token, n)
        } else {
            (ch, ch.len_utf8())
        };
        rest = &rest[bytes..];
        if !token.is_whitespace() && !(token == 'W' && shape.last() == Some(&'W')) {
            shape.push(token);
        }
    }
    shape
}

// Levenshtein similarity. A single bounded row suffices for both comparisons.
fn closeness(a: &[char], b: &[char]) -> usize {
    if a == b {
        return 100;
    }
    let mut row = [0; TOKEN_LIMIT + 1];
    for (index, value) in row[..=b.len()].iter_mut().enumerate() {
        *value = index;
    }
    for (i, left) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (row[j].min(above) + 1).min(diagonal + usize::from(left != right));
            diagonal = above;
        }
    }
    100 - row[b.len()] * 100 / a.len().max(b.len())
}
