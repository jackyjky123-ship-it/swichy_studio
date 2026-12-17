//! Sentence-aware script chunking for the Gemini TTS endpoint.
//!
//! The Interactions API performs best on short prompts, so scripts longer than
//! [`DEFAULT_MAX_CHUNK_CHARS`] are split on sentence boundaries. Vocal tags such
//! as `<short pause>` are atomic tokens and are never split across chunks. All
//! characters from the original script are preserved, in order, when chunks are
//! concatenated.

/// Maximum characters per synthesis request chunk.
pub const DEFAULT_MAX_CHUNK_CHARS: usize = 1200;

/// Vocal tags recognized by the Speech modal.
pub const VOCAL_TAGS: [&str; 4] = ["<short pause>", "<laugh>", "<sigh>", "<gasp>"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    text: String,
    is_tag: bool,
    is_ws: bool,
    is_terminator: bool,
}

impl Token {
    fn char_len(&self) -> usize {
        self.text.chars().count()
    }
}

fn is_sentence_terminator(ch: char) -> bool {
    matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | '\n' | '…')
}

fn is_closing_char(ch: char) -> bool {
    matches!(
        ch,
        '"' | '\'' | ')' | ']' | '}' | '”' | '’' | '»' | '」' | '』'
    )
}

fn is_tag_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == ' ' || ch == '_' || ch == '-'
}

/// Split the script into atomic tokens: each char is a token except `<...>`
/// vocal-style tags which become single tag tokens.
fn tokenize(script: &str) -> Vec<Token> {
    let chars: Vec<char> = script.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|c| *c == '>') {
                let end = i + 1 + rel_end;
                let inner: String = chars[i + 1..end].iter().collect();
                let inner_trimmed = inner.trim();
                let looks_like_tag = !inner_trimmed.is_empty()
                    && inner_trimmed.len() <= 32
                    && inner_trimmed.chars().all(is_tag_char);
                if looks_like_tag {
                    let text: String = chars[i..=end].iter().collect();
                    tokens.push(Token {
                        text,
                        is_tag: true,
                        is_ws: false,
                        is_terminator: false,
                    });
                    i = end + 1;
                    continue;
                }
            }
        }

        let ch = chars[i];
        tokens.push(Token {
            text: ch.to_string(),
            is_tag: false,
            is_ws: ch.is_whitespace(),
            is_terminator: is_sentence_terminator(ch),
        });
        i += 1;
    }
    tokens
}

fn tokens_text(tokens: &[Token]) -> String {
    let mut out = String::new();
    for token in tokens {
        out.push_str(&token.text);
    }
    out
}

fn tokens_char_len(tokens: &[Token]) -> usize {
    tokens.iter().map(Token::char_len).sum()
}

/// Group tokens into sentences, keeping trailing whitespace, closing quotes and
/// immediately following vocal tags attached to the sentence.
fn split_sentences(tokens: &[Token]) -> Vec<Vec<Token>> {
    let mut sentences: Vec<Vec<Token>> = Vec::new();
    let mut current: Vec<Token> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let token = &tokens[i];
        current.push(token.clone());
        i += 1;

        if !token.is_tag && token.is_terminator {
            while i < tokens.len() {
                let next = &tokens[i];
                let attach = next.is_tag
                    || next.is_ws
                    || (!next.is_tag && next.text.chars().count() == 1 && {
                        let ch = next.text.chars().next().unwrap_or(' ');
                        is_closing_char(ch)
                    });
                if !attach {
                    break;
                }
                current.push(next.clone());
                i += 1;
            }
            sentences.push(std::mem::take(&mut current));
        }
    }

    if !current.is_empty() {
        sentences.push(current);
    }
    sentences
}

/// Split an oversized sentence into pieces <= `max_chars`, preferring word
/// boundaries (after whitespace). Tags remain intact; if there is no whitespace
/// at all we hard-split at token boundaries.
fn split_oversized_sentence(sentence: &[Token], max_chars: usize) -> Vec<Vec<Token>> {
    let max_chars = max_chars.max(1);
    let mut pieces: Vec<Vec<Token>> = Vec::new();
    let mut current: Vec<Token> = Vec::new();
    let mut current_len = 0usize;

    for token in sentence {
        let token_len = token.char_len();
        while current_len + token_len > max_chars && !current.is_empty() {
            if let Some(ws_idx) = current.iter().rposition(|t| t.is_ws) {
                // Split after the last whitespace so the next piece starts cleanly.
                let tail = current.split_off(ws_idx + 1);
                if !current.is_empty() {
                    pieces.push(std::mem::take(&mut current));
                    current = tail;
                    current_len = tokens_char_len(&current);
                } else {
                    current = tail;
                    current_len = tokens_char_len(&current);
                    break;
                }
            } else {
                // Hard split fallback at token boundary (never inside a tag).
                pieces.push(std::mem::take(&mut current));
                current_len = 0;
            }
        }

        current_len += token_len;
        current.push(token.clone());
    }

    if !current.is_empty() {
        pieces.push(current);
    }
    if pieces.is_empty() {
        pieces.push(Vec::new());
    }
    pieces
}

/// Split a script into chunks of at most `max_chars` characters.
///
/// - Scripts that already fit are returned as a single unchanged chunk.
/// - Longer scripts split on sentence boundaries first, then at word
///   boundaries for oversized single sentences, and finally hard-split as a
///   last resort.
/// - Concatenating the returned chunks reproduces the original script exactly.
pub fn chunk_script_with_limit(script: &str, max_chars: usize) -> Vec<String> {
    if script.trim().is_empty() {
        return Vec::new();
    }
    let max_chars = max_chars.max(1);
    if script.chars().count() <= max_chars {
        return vec![script.to_string()];
    }

    let tokens = tokenize(script);
    let sentences = split_sentences(&tokens);

    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;

    for sentence in sentences {
        let pieces: Vec<Vec<Token>> = if tokens_char_len(&sentence) <= max_chars {
            vec![sentence]
        } else {
            split_oversized_sentence(&sentence, max_chars)
        };

        for piece in pieces {
            let piece_len = tokens_char_len(&piece);
            let piece_text = tokens_text(&piece);
            if piece_text.is_empty() {
                continue;
            }
            if current_len > 0 && current_len + piece_len > max_chars {
                chunks.push(std::mem::take(&mut current));
                current_len = 0;
            }
            current.push_str(&piece_text);
            current_len += piece_len;
        }
    }

    if !current.is_empty() {
        chunks.push(current);
    }

    if chunks.is_empty() {
        chunks.push(script.to_string());
    }
    chunks
}

/// Split a script into chunks of at most [`DEFAULT_MAX_CHUNK_CHARS`] chars.
pub fn chunk_script(script: &str) -> Vec<String> {
    chunk_script_with_limit(script, DEFAULT_MAX_CHUNK_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_script_is_returned_verbatim_as_one_chunk() {
        let script = "Hello world! This is <short pause> a test.";
        let chunks = chunk_script(script);
        assert_eq!(chunks, vec![script.to_string()]);

        assert!(chunk_script("   ").is_empty());
        assert!(chunk_script("").is_empty());
    }

    #[test]
    fn long_script_splits_on_sentence_boundaries_in_order() {
        let sentence = "This is a fairly long sentence that should stay together for clarity. ";
        let script = sentence.repeat(24); // ~1920 chars > 1200
        assert!(script.chars().count() > DEFAULT_MAX_CHUNK_CHARS);

        let chunks = chunk_script(&script);
        assert!(chunks.len() >= 2);
        assert_eq!(chunks.concat(), script);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= DEFAULT_MAX_CHUNK_CHARS));

        // Every chunk except the final (partial trailing space) ends on a sentence boundary.
        for chunk in &chunks[..chunks.len() - 1] {
            let trimmed = chunk.trim_end();
            assert!(
                trimmed.ends_with('.') || trimmed.ends_with('!') || trimmed.ends_with('?'),
                "chunk did not end at sentence boundary: {chunk:?}"
            );
        }
    }

    #[test]
    fn vocal_tags_are_never_broken_across_chunks() {
        let mut script = String::new();
        for i in 0..60 {
            script.push_str(&format!(
                "Sentence number {i} with a beat <short pause> and a reaction <laugh>, \
                 then maybe a sigh <sigh> and surprise <gasp>. "
            ));
        }
        assert!(script.chars().count() > 1200);

        let chunks = chunk_script(&script);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.concat(), script);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= DEFAULT_MAX_CHUNK_CHARS));

        for tag in VOCAL_TAGS {
            let total_in_script = script.matches(tag).count();
            let total_in_chunks: usize = chunks.iter().map(|c| c.matches(tag).count()).sum();
            assert_eq!(
                total_in_chunks, total_in_script,
                "tag {tag} was split or lost across chunks"
            );
        }
        for chunk in &chunks {
            // No dangling partial tag at a chunk edge.
            assert!(!chunk.trim_end().ends_with('<'));
            assert!(!chunk.trim_start().starts_with('>'));
        }
    }

    #[test]
    fn very_long_single_sentence_falls_back_to_word_boundaries() {
        let word = "supercalifragilistic ";
        let script = word.repeat(120); // ~2520 chars, no sentence terminators
        assert!(script.chars().count() > 1200);

        let chunks = chunk_script(&script);
        assert!(chunks.len() >= 2);
        assert_eq!(chunks.concat(), script);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= DEFAULT_MAX_CHUNK_CHARS));
        for chunk in &chunks[..chunks.len() - 1] {
            assert!(
                chunk.ends_with(' '),
                "word-boundary split should end after whitespace: {chunk:?}"
            );
        }
    }

    #[test]
    fn unbroken_character_run_hard_splits_at_safe_token_boundary() {
        let script = "a".repeat(2500);
        let chunks = chunk_script(&script);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks.concat(), script);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= DEFAULT_MAX_CHUNK_CHARS));
    }

    #[test]
    fn long_sentence_with_long_tag_keeps_tag_intact() {
        let script = format!("{}<short pause>{}", "word ".repeat(240), "tail ".repeat(20));
        let chunks = chunk_script(&script);
        assert_eq!(chunks.concat(), script);
        let tag_count: usize = chunks
            .iter()
            .map(|c| c.matches("<short pause>").count())
            .sum();
        assert_eq!(tag_count, 1);
    }

    #[test]
    fn sentence_split_handles_unicode_punctuation() {
        let script = "这是一个测试句子。".repeat(150);
        let chunks = chunk_script(&script);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.concat(), script);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= DEFAULT_MAX_CHUNK_CHARS));
    }
}
