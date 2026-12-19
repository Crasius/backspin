//! A reader for Valve's `KeyValues` text format (VDF), enough for `libraryfolders.vdf`: quoted and
//! bare tokens, nested blocks, `//` comments, the escapes `\\`, `\"`, `\n` and `\t`, and
//! `[$PLATFORM]` conditionals (skipped). Nesting is bounded so a hostile file cannot overflow the
//! stack.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::iter::Peekable;
use std::str::Chars;

/// Deeper blocks are an error; `libraryfolders.vdf` nests three levels.
const MAX_DEPTH: usize = 32;

/// A value: a string or a block of key and value pairs in file order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Vdf {
    Text(String),
    Block(Vec<(String, Vdf)>),
}

impl Vdf {
    /// The first value under `key`, compared without case like Steam does.
    pub(crate) fn get(&self, key: &str) -> Option<&Vdf> {
        self.entries().iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    pub(crate) fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Block(_) => None,
        }
    }

    pub(crate) fn entries(&self) -> &[(String, Vdf)] {
        match self {
            Self::Block(entries) => entries,
            Self::Text(_) => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VdfError {
    UnexpectedEnd,
    UnexpectedBrace,
    UnterminatedString,
    TooDeep,
}

/// The top-level pairs of a VDF document, as one block.
pub(crate) fn parse(text: &str) -> Result<Vdf, VdfError> {
    let mut lexer = Lexer { chars: text.chars().peekable() };
    block(&mut lexer, 0, Until::End).map(Vdf::Block)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    End,
    Close,
}

fn block(
    lexer: &mut Lexer<'_>,
    depth: usize,
    until: Until,
) -> Result<Vec<(String, Vdf)>, VdfError> {
    if depth > MAX_DEPTH {
        return Err(VdfError::TooDeep);
    }
    let mut entries = Vec::new();
    loop {
        let key = match lexer.next_token()? {
            None if until == Until::End => return Ok(entries),
            Some(Token::Close) if until == Until::Close => return Ok(entries),
            None => return Err(VdfError::UnexpectedEnd),
            Some(Token::Open | Token::Close) => return Err(VdfError::UnexpectedBrace),
            Some(Token::Text(key)) => key,
        };
        let value = match lexer.next_token()? {
            Some(Token::Text(text)) => Vdf::Text(text),
            Some(Token::Open) => Vdf::Block(block(lexer, depth + 1, Until::Close)?),
            Some(Token::Close) => return Err(VdfError::UnexpectedBrace),
            None => return Err(VdfError::UnexpectedEnd),
        };
        entries.push((key, value));
    }
}

enum Token {
    Text(String),
    Open,
    Close,
}

struct Lexer<'a> {
    chars: Peekable<Chars<'a>>,
}

impl Lexer<'_> {
    fn next_token(&mut self) -> Result<Option<Token>, VdfError> {
        loop {
            while self.chars.next_if(|c| c.is_whitespace()).is_some() {}
            let Some(c) = self.chars.next() else { return Ok(None) };
            match c {
                '{' => return Ok(Some(Token::Open)),
                '}' => return Ok(Some(Token::Close)),
                '"' => return self.quoted().map(|text| Some(Token::Text(text))),
                '[' => self.skip_past(']'),
                '/' if self.chars.peek() == Some(&'/') => self.skip_past('\n'),
                first => return Ok(Some(Token::Text(self.bare(first)))),
            }
        }
    }

    fn quoted(&mut self) -> Result<String, VdfError> {
        let mut text = String::new();
        loop {
            match self.chars.next().ok_or(VdfError::UnterminatedString)? {
                '"' => return Ok(text),
                '\\' => match self.chars.next().ok_or(VdfError::UnterminatedString)? {
                    'n' => text.push('\n'),
                    't' => text.push('\t'),
                    escaped @ ('\\' | '"') => text.push(escaped),
                    other => {
                        text.push('\\');
                        text.push(other);
                    }
                },
                c => text.push(c),
            }
        }
    }

    fn bare(&mut self, first: char) -> String {
        let mut text = String::from(first);
        while let Some(c) = self.chars.next_if(|&c| !c.is_whitespace() && !"{}\"".contains(c)) {
            text.push(c);
        }
        text
    }

    fn skip_past(&mut self, end: char) {
        for c in self.chars.by_ref() {
            if c == end {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: Option<&Vdf>) -> Option<&str> {
        value.and_then(Vdf::as_text)
    }

    #[test]
    fn library_folders_parse_with_escapes_comments_and_nesting() {
        let doc = r#"
            // written by Steam
            "libraryfolders"
            {
                "0"
                {
                    "path"      "C:\\Program Files (x86)\\Steam"
                    "label"     ""
                    "apps"      { "228980" "1234" "730" "38000000000" }
                }
                "1" { path D:\\Games\\Steam  "say" "\"hi\"\tthere" }
            }
        "#;
        let root = parse(doc).unwrap();
        let folders = root.get("LibraryFolders").unwrap();
        let first = folders.get("0").unwrap();
        assert_eq!(text(first.get("path")), Some(r"C:\Program Files (x86)\Steam"));
        assert_eq!(text(first.get("label")), Some(""));
        assert_eq!(text(first.get("apps").and_then(|a| a.get("730"))), Some("38000000000"));
        let second = folders.get("1").unwrap();
        assert_eq!(text(second.get("path")), Some(r"D:\\Games\\Steam"), "bare tokens keep \\");
        assert_eq!(text(second.get("say")), Some("\"hi\"\tthere"));
    }

    #[test]
    fn conditionals_are_skipped() {
        let root = parse(r#""a" "1" [$WIN32] "b" { "c" "2" [$OSX] }"#).unwrap();
        assert_eq!(text(root.get("a")), Some("1"));
        assert_eq!(text(root.get("b").and_then(|b| b.get("c"))), Some("2"));
    }

    #[test]
    fn broken_documents_are_errors_not_panics() {
        assert_eq!(parse(r#""a" { "b" "c""#), Err(VdfError::UnexpectedEnd));
        assert_eq!(parse(r#""a""#), Err(VdfError::UnexpectedEnd));
        assert_eq!(parse(r#""a" "b" }"#), Err(VdfError::UnexpectedBrace));
        assert_eq!(parse(r#"{ "a" "b" }"#), Err(VdfError::UnexpectedBrace));
        assert_eq!(parse(r#""a" "unterminated"#), Err(VdfError::UnterminatedString));
        assert_eq!(parse(r#""a" "\"#), Err(VdfError::UnterminatedString));
        let deep = format!("{}{}", "\"k\" {".repeat(40), "}".repeat(40));
        assert_eq!(parse(&deep), Err(VdfError::TooDeep));
        assert_eq!(parse(""), Ok(Vdf::Block(Vec::new())));
    }
}
