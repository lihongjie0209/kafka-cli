//! Java-compatible pattern operations without a JVM or silent budget failures.
use crate::error::{Error, Result};

#[cfg(test)]
#[path = "java_pattern_utf16_tests.rs"]
mod utf16_tests;

#[derive(Clone, Debug)]
pub struct JavaPattern(java_regex::Regex);

impl JavaPattern {
    pub fn new(expression: &str) -> Result<Self> {
        // Compile-time bounds protect the recursive upstream parser. Runtime
        // step/depth exhaustion is reported by the additive checked APIs.
        if expression.len() > 65_536 {
            return Err(Error::Usage(
                "regular expression exceeds 65536-byte limit".into(),
            ));
        }
        let mut depth = 0_usize;
        let mut escaped = false;
        let mut quoted = false;
        let mut class = false;
        for character in expression.chars() {
            if escaped {
                if character == 'Q' && !class {
                    quoted = true;
                }
                if character == 'E' {
                    quoted = false;
                }
                escaped = false;
                continue;
            }
            if character == '\\' {
                escaped = true;
                continue;
            }
            if quoted {
                continue;
            }
            if character == '[' {
                class = true;
            }
            if character == ']' {
                class = false;
            }
            if !class {
                if character == '(' {
                    depth += 1;
                }
                if character == ')' {
                    depth = depth.saturating_sub(1);
                }
                if depth > 128 {
                    return Err(Error::Usage(
                        "regular expression exceeds 128 nested-group limit".into(),
                    ));
                }
            }
        }
        java_regex::Regex::new(expression)
            .map(Self)
            .map_err(|error| Error::Usage(error.to_string()))
    }

    pub fn is_match(&self, input: &str) -> Result<bool> {
        self.0
            .try_matches(input)
            .map_err(|error| Error::Usage(error.into()))
    }

    pub fn split(&self, input: &str, limit: i32) -> Result<Vec<String>> {
        self.0
            .try_split(input, limit)
            .map_err(|error| Error::Usage(error.into()))
    }

    /// Parse the built-in reader's header fields without encoding surrogate
    /// halves before literal separators/null markers have been evaluated.
    pub fn split_header_fields(
        &self,
        headers: &str,
        key_separator: &str,
        null_marker: Option<&str>,
        ignore_error: bool,
    ) -> Result<Vec<(String, Option<String>)>> {
        if null_marker == Some(headers) {
            return Ok(Vec::new());
        }
        let input = headers.encode_utf16().collect::<Vec<_>>();
        let separator = key_separator.encode_utf16().collect::<Vec<_>>();
        let marker = null_marker.map(|value| value.encode_utf16().collect::<Vec<_>>());
        self.0
            .try_split_utf16(&input, 0)
            .map_err(|error| Error::Usage(error.into()))?
            .into_iter()
            .map(|pair| {
                let index = if separator.is_empty() {
                    Some(0)
                } else {
                    pair.windows(separator.len())
                        .position(|window| window == separator)
                };
                match index {
                    Some(index) => {
                        let key = &pair[..index];
                        if marker.as_deref() == Some(key) {
                            return Err(Error::Usage("header key cannot equal null.marker".into()));
                        }
                        let value = &pair[index + separator.len()..];
                        Ok((
                            java_regex::java_utf8_from_utf16(key),
                            (marker.as_deref() != Some(value))
                                .then(|| java_regex::java_utf8_from_utf16(value)),
                        ))
                    }
                    None if ignore_error => Ok((java_regex::java_utf8_from_utf16(&pair), None)),
                    None => Err(Error::Usage(format!(
                        "no header key separator found in pair '{}'",
                        java_regex::java_utf8_from_utf16(&pair)
                    ))),
                }
            })
            .collect()
    }

    pub fn find(&self, input: &str) -> Result<Vec<java_regex::MatchInfo>> {
        self.0
            .try_find(input)
            .map_err(|error| Error::Usage(error.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_backrefs_lookarounds_and_class_intersections() {
        for (pattern, input, matched) in [
            (r"(a+)\1", "aaaa", true),
            (r"(?=events).*", "events", true),
            (r"[a-z&&[^aeiou]]+", "bcdf", true),
            (r"a++a", "aa", false),
            (r"(?<word>a)\k<word>", "aa", true),
            (r"\Q[a]+\E", "[a]+", true),
        ] {
            assert_eq!(
                JavaPattern::new(pattern).unwrap().is_match(input).unwrap(),
                matched,
                "{pattern}"
            );
        }
    }

    #[test]
    fn java_split_skips_zero_width_leading_match_and_trailing_empty() {
        assert_eq!(
            JavaPattern::new(":").unwrap().split("a::b:", 0).unwrap(),
            ["a", "", "b"]
        );
        assert_eq!(
            JavaPattern::new("").unwrap().split("ab", 0).unwrap(),
            ["a", "b"]
        );
    }

    #[test]
    fn resource_limit_is_error_instead_of_no_match() {
        let pattern = JavaPattern::new("(a+)+b").unwrap();
        assert!(pattern.is_match(&"a".repeat(40)).is_err());
        assert!(JavaPattern::new(&format!("{}a{}", "(".repeat(129), ")".repeat(129))).is_err());
    }

    fn base_oracle_cases() -> Vec<(&'static str, &'static str, i32)> {
        let patterns = [
            r".*",
            r"",
            r"a+",
            r"(?=a).*",
            r"(?<=a)b",
            r"(a+)\1",
            r"a++a",
            r"(?>a+)a",
            r"[a-z&&[^aeiou]]+",
            r"(?i)abc",
            r"(?iu)ä",
            r"(?U)\w+",
            r"(?<word>a)\k<word>",
            r"\Q[a]+\E",
            r"\R",
            r"\h+",
            r"(?s).+",
            r"(?m)^a$",
            r"\p{javaLowerCase}+",
            r"\p{IsGreek}+",
            r"\d+",
            r"(?U)\d+",
            r"(?=.)",
            r"a|b",
            r"[",
            r"(",
            r"a{,1}",
            r"(?invalid)a",
            r"\k<missing>",
        ];
        let inputs = [
            "",
            "a",
            "aa",
            "ab",
            "aaaa",
            "bcdf",
            "ABC",
            "Ä",
            "αβ",
            "١٢",
            "[a]+",
            "a\nb",
            "a\r\nb",
            "a b",
            " a  b ",
            "🙂a🙂",
        ];
        patterns
            .iter()
            .flat_map(|pattern| {
                inputs
                    .iter()
                    .flat_map(move |input| [0, -1, 2].map(|limit| (*pattern, *input, limit)))
            })
            .collect()
    }

    #[test]
    #[ignore = "requires Java and javac; production matching is entirely Rust"]
    fn real_java_pattern_and_split_oracle() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let directory = tempfile::tempdir().unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/JavaPatternOracle.java");
        assert!(
            Command::new("javac")
                .arg("-d")
                .arg(directory.path())
                .arg(source)
                .status()
                .unwrap()
                .success()
        );
        let cases = base_oracle_cases();
        let mut child = Command::new("java")
            .arg("-cp")
            .arg(directory.path())
            .arg("JavaPatternOracle")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut requests = Vec::new();
        for (pattern, text, limit) in &cases {
            writeln!(
                &mut requests,
                "{}\t{}\t{limit}",
                STANDARD.encode(pattern),
                STANDARD.encode(text)
            )
            .unwrap();
        }
        let writer = std::thread::spawn(move || input.write_all(&requests).unwrap());
        let output = child.wait_with_output().unwrap();
        writer.join().unwrap();
        assert!(output.status.success());
        let output = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<_> = output.lines().collect();
        assert_eq!(lines.len(), cases.len());
        let count = lines.len();
        let mut differences = Vec::new();
        for ((pattern, text, limit), expected) in cases.into_iter().zip(lines) {
            let actual = JavaPattern::new(pattern).map_or_else(
                |_| "COMPILE_ERROR".into(),
                |pattern| {
                    let pieces = pattern.split(text, limit).unwrap();
                    let values: Vec<_> =
                        pieces.iter().map(|piece| STANDARD.encode(piece)).collect();
                    format!(
                        "{}\t{}\t{}",
                        pattern.is_match(text).unwrap(),
                        pieces.len(),
                        values.join(",")
                    )
                },
            );
            if actual != expected {
                differences.push(format!(
                    "{pattern:?}/{text:?}/{limit}: native={actual:?} java={expected:?}"
                ));
            }
        }
        assert!(differences.is_empty(), "{}", differences.join("\n"));
        eprintln!("Java Pattern oracle passed {count} matching/split cases");
    }
}
