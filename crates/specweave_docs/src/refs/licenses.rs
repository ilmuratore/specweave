//! The class of an SPDX license expression: permissive or copyleft.
//!
//! The lists are closed: a license that is not in them is not recognized, and an expression that
//! contains one has no class, so its entry is not indexed. Weak copyleft licenses (LGPL, MPL, EPL)
//! count as copyleft, because a clean room keeps their code away from the implementer as well.

/// Licenses that allow reading and reusing the code under their terms without a clean room.
const PERMISSIVE: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-1-Clause",
    "BSD-2-Clause",
    "BSD-2-Clause-Patent",
    "BSD-3-Clause",
    "BSD-3-Clause-Clear",
    "BSD-4-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "Linux-OpenIB",
    "MIT",
    "MIT-0",
    "NCSA",
    "PostgreSQL",
    "Unlicense",
    "X11",
    "Zlib",
];

/// Copyleft licenses, including the deprecated SPDX forms still found in file headers.
const COPYLEFT: &[&str] = &[
    "AGPL-3.0",
    "AGPL-3.0-only",
    "AGPL-3.0-or-later",
    "CDDL-1.0",
    "CDDL-1.1",
    "EPL-1.0",
    "EPL-2.0",
    "EUPL-1.2",
    "GPL-1.0",
    "GPL-1.0+",
    "GPL-1.0-only",
    "GPL-1.0-or-later",
    "GPL-2.0",
    "GPL-2.0+",
    "GPL-2.0-only",
    "GPL-2.0-or-later",
    "GPL-3.0",
    "GPL-3.0+",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "LGPL-2.0",
    "LGPL-2.0+",
    "LGPL-2.0-only",
    "LGPL-2.0-or-later",
    "LGPL-2.1",
    "LGPL-2.1+",
    "LGPL-2.1-only",
    "LGPL-2.1-or-later",
    "LGPL-3.0",
    "LGPL-3.0+",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "MPL-1.1",
    "MPL-2.0",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LicenseClass {
    Permissive,
    Copyleft,
}

impl LicenseClass {
    pub fn as_str(self) -> &'static str {
        match self {
            LicenseClass::Permissive => "permissive",
            LicenseClass::Copyleft => "copyleft",
        }
    }
}

/// The class of an SPDX expression, or `None` if it is malformed or names a license that is not
/// recognized. `A OR B` is permissive when either side is, because the code may be used under that
/// side; `A AND B` is copyleft when either side is. An exception (`WITH`) does not change the class
/// of the license it applies to.
pub fn license_class(expression: &str) -> Option<LicenseClass> {
    let tokens = tokenize(expression);
    let mut parser = Parser {
        tokens: &tokens,
        position: 0,
    };
    let class = parser.or()?;
    (parser.position == tokens.len()).then_some(class)
}

fn tokenize(expression: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, character) in expression.char_indices() {
        if character == '(' || character == ')' || character.is_whitespace() {
            if let Some(begin) = start.take() {
                tokens.push(&expression[begin..index]);
            }
            if !character.is_whitespace() {
                tokens.push(&expression[index..index + 1]);
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(begin) = start {
        tokens.push(&expression[begin..]);
    }
    tokens
}

struct Parser<'a> {
    tokens: &'a [&'a str],
    position: usize,
}

impl Parser<'_> {
    fn peek_is(&self, keyword: &str) -> bool {
        self.tokens
            .get(self.position)
            .is_some_and(|token| token.eq_ignore_ascii_case(keyword))
    }

    fn next(&mut self) -> Option<&str> {
        let token = self.tokens.get(self.position).copied();
        self.position += 1;
        token
    }

    fn or(&mut self) -> Option<LicenseClass> {
        let mut class = self.and()?;
        while self.peek_is("OR") {
            self.position += 1;
            class = class.min(self.and()?);
        }
        Some(class)
    }

    fn and(&mut self) -> Option<LicenseClass> {
        let mut class = self.license()?;
        while self.peek_is("AND") {
            self.position += 1;
            class = class.max(self.license()?);
        }
        Some(class)
    }

    fn license(&mut self) -> Option<LicenseClass> {
        let token = self.next()?;
        let class = if token == "(" {
            let class = self.or()?;
            (self.next()? == ")").then_some(class)?
        } else {
            known_class(token)?
        };
        if self.peek_is("WITH") {
            self.position += 1;
            let exception = self.next()?;
            if exception == "(" || exception == ")" {
                return None;
            }
        }
        Some(class)
    }
}

fn known_class(license: &str) -> Option<LicenseClass> {
    let matches = |list: &[&str]| list.iter().any(|known| known.eq_ignore_ascii_case(license));
    if matches(PERMISSIVE) {
        Some(LicenseClass::Permissive)
    } else if matches(COPYLEFT) {
        Some(LicenseClass::Copyleft)
    } else {
        None
    }
}
