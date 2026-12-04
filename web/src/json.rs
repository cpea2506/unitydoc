//! A small reader for the JSON that unitydoc's pages hand to the browser code: the search index and
//! the sidebar lists. They hold only arrays, objects, strings and whole numbers.
//!
//! A general JSON library would also carry decimal-number parsing and formatting, which these
//! files never need and which would make the downloaded code noticeably bigger.

/// The text is not JSON of the expected shape.
#[derive(Debug)]
pub struct Invalid;

type Result<T> = core::result::Result<T, Invalid>;

pub struct Reader<'a> {
    text: &'a str,
    position: usize,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Reader {
            text,
            position: 0,
        }
    }

    /// Check that nothing but white space follows.
    pub fn finish(mut self) -> Result<()> {
        self.skip_space();

        if self.position == self.text.len() {
            Ok(())
        } else {
            Err(Invalid)
        }
    }

    /// A non-negative whole number.
    pub fn number(&mut self) -> Result<usize> {
        self.skip_space();

        let start = self.position;

        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }

        self.text[start..self.position].parse().map_err(|_| Invalid)
    }

    pub fn string(&mut self) -> Result<String> {
        self.expect(b'"')?;

        let mut text = String::new();

        loop {
            // Copy the plain stretch up to the next quote or backslash in one go.
            let plain_end = self.text[self.position..].find(['"', '\\']).ok_or(Invalid)?;

            text.push_str(&self.text[self.position..self.position + plain_end]);
            self.position += plain_end;

            if self.next_byte()? == b'"' {
                return Ok(text);
            }

            text.push(self.escape()?);
        }
    }

    /// `[` item `,` item ... `]`. `read_item` must read exactly one value.
    pub fn array(&mut self, mut read_item: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        self.expect(b'[')?;

        if self.peek_after_space() == Some(b']') {
            self.position += 1;

            return Ok(());
        }

        loop {
            read_item(self)?;

            match self.next_after_space()? {
                b',' => {}
                b']' => return Ok(()),
                _ => return Err(Invalid),
            }
        }
    }

    /// `{` "key" `:` value ... `}`. `read_value` is given the key and must read one value.
    pub fn object(
        &mut self,
        mut read_value: impl FnMut(&str, &mut Self) -> Result<()>,
    ) -> Result<()> {
        self.expect(b'{')?;

        if self.peek_after_space() == Some(b'}') {
            self.position += 1;

            return Ok(());
        }

        loop {
            let key = self.string()?;

            self.expect(b':')?;
            read_value(&key, self)?;

            match self.next_after_space()? {
                b',' => {}
                b'}' => return Ok(()),
                _ => return Err(Invalid),
            }
        }
    }

    /// The comma between the values of a fixed-size array.
    pub fn comma(&mut self) -> Result<()> {
        self.expect(b',')
    }

    pub fn expect(&mut self, wanted: u8) -> Result<()> {
        if self.next_after_space()? == wanted {
            Ok(())
        } else {
            Err(Invalid)
        }
    }

    /// Read past one value of any kind.
    pub fn skip_value(&mut self) -> Result<()> {
        match self.peek_after_space().ok_or(Invalid)? {
            b'"' => self.string().map(|_| ()),
            b'[' => self.array(Self::skip_value),
            b'{' => self.object(|_, reader| reader.skip_value()),
            _ => {
                // A number, `true`, `false` or `null`: everything up to the next delimiter.
                let start = self.position;

                while self.peek().is_some_and(|byte| {
                    !matches!(byte, b',' | b']' | b'}') && !byte.is_ascii_whitespace()
                }) {
                    self.position += 1;
                }

                if self.position == start {
                    Err(Invalid)
                } else {
                    Ok(())
                }
            }
        }
    }

    /// The character after a backslash.
    fn escape(&mut self) -> Result<char> {
        Ok(match self.next_byte()? {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => self.unicode_escape()?,
            _ => return Err(Invalid),
        })
    }

    /// `XXXX` after `\u`, joined with a following `\uXXXX` when the first is half of a pair.
    /// A half that has no partner becomes the replacement character.
    fn unicode_escape(&mut self) -> Result<char> {
        let first = self.hex4()?;

        if !(0xD800..0xDC00).contains(&first) {
            return Ok(char::from_u32(first).unwrap_or(char::REPLACEMENT_CHARACTER));
        }

        if self.text[self.position..].starts_with("\\u") {
            let saved = self.position;

            self.position += 2;

            let second = self.hex4()?;

            if (0xDC00..0xE000).contains(&second) {
                let combined = 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00);

                return Ok(char::from_u32(combined).unwrap_or(char::REPLACEMENT_CHARACTER));
            }

            self.position = saved;
        }

        Ok(char::REPLACEMENT_CHARACTER)
    }

    fn hex4(&mut self) -> Result<u32> {
        let digits = self.text.get(self.position..self.position + 4).ok_or(Invalid)?;

        self.position += 4;

        u32::from_str_radix(digits, 16).map_err(|_| Invalid)
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.position).copied()
    }

    fn peek_after_space(&mut self) -> Option<u8> {
        self.skip_space();
        self.peek()
    }

    fn next_byte(&mut self) -> Result<u8> {
        let byte = self.peek().ok_or(Invalid)?;

        self.position += 1;

        Ok(byte)
    }

    fn next_after_space(&mut self) -> Result<u8> {
        self.skip_space();
        self.next_byte()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.position += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(text: &str) -> Vec<String> {
        let mut found = Vec::new();

        Reader::new(text)
            .array(|reader| {
                found.push(reader.string()?);
                Ok(())
            })
            .unwrap();

        found
    }

    #[test]
    fn reads_strings_the_way_a_full_json_parser_does() {
        for original in [
            "plain",
            "quote \" and backslash \\ and slash /",
            "tab\t newline\n return\r",
            "control \u{1} \u{1f}",
            "unicode: é 日本 😀",
            "",
        ] {
            let json = serde_json::to_string(&[original]).unwrap();

            assert_eq!(strings(&json), [original], "{json}");
        }
    }

    #[test]
    fn joins_surrogate_pairs_and_replaces_lone_halves() {
        assert_eq!(strings(r#"["😀"]"#), ["😀"]);
        assert_eq!(strings(r#"["\ud83dx"]"#), ["\u{fffd}x"]);
        assert_eq!(strings(r#"["\ude00"]"#), ["\u{fffd}"]);
    }

    #[test]
    fn reads_objects_numbers_and_skips_unknown_values() {
        let json = r#" { "skip": [1, "a", {"x": null, "y": true}], "n": 42, "s": ["a", "b"] } "#;
        let mut number = 0;
        let mut names = Vec::new();
        let mut reader = Reader::new(json);

        reader
            .object(|key, reader| match key {
                "n" => {
                    number = reader.number()?;
                    Ok(())
                }
                "s" => reader.array(|reader| {
                    names.push(reader.string()?);
                    Ok(())
                }),
                _ => reader.skip_value(),
            })
            .unwrap();

        assert!(reader.finish().is_ok());
        assert_eq!(number, 42);
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn reads_empty_arrays_and_objects() {
        let mut reader = Reader::new("[]");

        assert!(reader.array(|_| Err(Invalid)).is_ok());
        assert!(Reader::new("{}").object(|_, _| Err(Invalid)).is_ok());
    }

    #[test]
    fn rejects_text_that_is_not_the_expected_shape() {
        assert!(Reader::new("[1,").array(|reader| reader.number().map(|_| ())).is_err());
        assert!(Reader::new("[1.5]").array(|reader| reader.number().map(|_| ())).is_err());
        assert!(Reader::new("[-1]").array(|reader| reader.number().map(|_| ())).is_err());
        assert!(
            Reader::new("[\"unterminated]").array(|reader| reader.string().map(|_| ())).is_err()
        );

        let mut trailing = Reader::new("[] extra");

        trailing.array(|_| Ok(())).unwrap();
        assert!(trailing.finish().is_err());
    }
}
