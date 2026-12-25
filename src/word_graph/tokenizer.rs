pub const STOPWORDS: &[&str] = &[
    "the", "and", "is", "a", "in", "to", "of", "for", "that", "it", "as", "on", "by",
    "with", "be", "was", "are", "or", "an", "from", "this", "at", "which", "have",
    "has", "had", "do", "does", "did", "not", "no", "can", "could", "will", "would",
    "should", "may", "might", "must", "shall", "been", "being", "am", "i", "you",
    "he", "she", "we", "they", "him", "her", "us", "them", "my", "your", "his",
    "her", "its", "our", "their", "what", "when", "where", "why", "how", "all",
    "each", "every", "both", "few", "more", "some", "such", "no", "nor", "only",
    "own", "same", "so", "than", "too", "very", "just", "can", "now", "but",
];

const MIN_WORD_LENGTH: usize = 3;

pub fn tokenize(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| {
            word.len() >= MIN_WORD_LENGTH && !STOPWORDS.contains(&word)
        })
        .map(|word| word.to_string())
        .collect();
    tokens.sort();
    tokens.dedup();
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tokenize_extracts_words() {
        let text = "Hello world, this is a test!";
        let tokens = tokenize(text);
        assert!(tokens.contains(&"hello".to_string()));
        assert!(tokens.contains(&"world".to_string()));
        assert!(tokens.contains(&"test".to_string()));
    }

    #[test]
    fn test_tokenize_filters_stopwords() {
        let text = "the and is a to for";
        let tokens = tokenize(text);
        assert!(tokens.is_empty());
    }

    #[test]
    fn test_tokenize_enforces_min_length() {
        let text = "ab abc abcd";
        let tokens = tokenize(text);
        assert!(!tokens.contains(&"ab".to_string()));
        assert!(tokens.contains(&"abc".to_string()));
        assert!(tokens.contains(&"abcd".to_string()));
    }

    #[test]
    fn test_tokenize_lowercases() {
        let text = "HELLO Hello hello";
        let tokens = tokenize(text);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0], "hello");
    }
}
