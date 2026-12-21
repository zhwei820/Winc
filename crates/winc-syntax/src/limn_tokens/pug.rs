//! 给 Vue 中 `<template lang="pug">` 的内容着色。limn 把这段内容整段当作普通文字，每行一个范围。

use std::ops::Range;

use crate::TokenKind;

/// 跨行保留的状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    /// 缩进更深的行属于注释或文本块时，块首行的缩进和块的类别。
    block: Option<(usize, Block)>,
    /// 属性列表跨行未闭合时，标签所在行的缩进。
    attrs: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    Comment,
    /// `p.`、`script.` 之后的纯文本。
    Text,
}

const KEYWORDS: &[&str] = &[
    "if", "else", "unless", "each", "for", "while", "case", "when", "default", "mixin", "include",
    "extends", "block", "append", "prepend", "doctype", "yield",
];

impl State {
    /// 按行给 `span` 着色，依次给出覆盖整个范围的子范围。不从行首开始的部分不着色。
    pub(crate) fn each(
        &mut self,
        source: &str,
        span: Range<usize>,
        mut emit: impl FnMut(Range<usize>, Option<TokenKind>) -> bool,
    ) -> bool {
        let bytes = source.as_bytes();
        let mut start = span.start;
        while start < span.end {
            let end =
                memchr::memchr(b'\n', &bytes[start..span.end]).map_or(span.end, |i| start + i + 1);
            let mut line = Line {
                s: bytes,
                i: start,
                end: start,
                out: Vec::new(),
            };
            if start == 0 || bytes[start - 1] == b'\n' {
                line.end = end;
                while line.end > start && matches!(bytes[line.end - 1], b'\n' | b'\r') {
                    line.end -= 1;
                }
                self.line(&mut line);
            }
            let mut plain = start;
            for (a, b, kind) in line.out {
                if (plain < a && !emit(plain..a, None)) || !emit(a..b, Some(kind)) {
                    return false;
                }
                plain = b;
            }
            if plain < end && !emit(plain..end, None) {
                return false;
            }
            start = end;
        }
        true
    }

    fn line(&mut self, l: &mut Line) {
        let start = l.i;
        l.skip_space();
        if l.i == l.end {
            return;
        }
        let indent = l.i - start;
        if let Some(tag_indent) = self.attrs.take() {
            if l.attributes() {
                self.tail(l, tag_indent);
            } else {
                self.attrs = Some(tag_indent);
            }
            return;
        }
        match self.block {
            Some((block, kind)) if indent > block => {
                if kind == Block::Comment {
                    l.push(l.i, l.end, TokenKind::Comment);
                }
                return;
            }
            _ => self.block = None,
        }
        let rest = &l.s[l.i..l.end];
        match rest[0] {
            b'/' if rest.starts_with(b"//") => {
                l.push(l.i, l.end, TokenKind::Comment);
                self.block = Some((indent, Block::Comment));
            }
            b'|' | b'<' => {}
            b'-' | b'=' => l.push(l.i, l.i + 1, TokenKind::Operator),
            b'!' if rest.starts_with(b"!=") => l.push(l.i, l.i + 2, TokenKind::Operator),
            b'+' if rest.get(1).is_some_and(|&b| is_name(b)) => {
                let a = l.i;
                l.i += 1;
                l.take_while(is_name);
                l.push(a, l.i, TokenKind::Function);
                if l.peek() == Some(b'(') {
                    l.i += 1;
                    l.arguments();
                }
                self.tail(l, indent);
            }
            b':' if rest.get(1).is_some_and(|&b| is_name(b)) => {
                let a = l.i;
                l.i += 1;
                l.take_while(is_name);
                l.push(a, l.i, TokenKind::Decorator);
                self.block = Some((indent, Block::Text));
            }
            b if b.is_ascii_alphabetic() => {
                let a = l.i;
                l.take_while(is_name);
                let word = &l.s[a..l.i];
                let keyword = KEYWORDS.iter().any(|k| k.as_bytes() == word)
                    && l.peek().is_none_or(|b| b.is_ascii_whitespace());
                if keyword {
                    l.push(a, l.i, TokenKind::Keyword);
                    l.skip_space();
                    let b = l.i;
                    l.take_while(is_name);
                    match (word, &l.s[b..l.i]) {
                        (b"else", b"if") => l.push(b, l.i, TokenKind::Keyword),
                        (b"mixin", name) if !name.is_empty() => l.push(b, l.i, TokenKind::Function),
                        _ => {}
                    }
                } else {
                    l.push(a, l.i, TokenKind::Tag);
                    self.tail(l, indent);
                }
            }
            b'.' | b'#' => self.tail(l, indent),
            _ => {}
        }
    }

    /// 标签名之后的类名、id、属性列表，以及行尾的文本块、块展开和代码。
    fn tail(&mut self, l: &mut Line, indent: usize) {
        loop {
            match (l.peek(), l.s.get(l.i + 1).copied()) {
                (Some(b'.' | b'#'), Some(b)) if is_name(b) => {
                    let a = l.i;
                    l.i += 1;
                    l.take_while(is_name);
                    l.push(a, l.i, TokenKind::Attribute);
                }
                (Some(b'('), _) => {
                    l.i += 1;
                    if !l.attributes() {
                        self.attrs = Some(indent);
                        return;
                    }
                }
                (Some(b'&'), _) if l.s[l.i..l.end].starts_with(b"&attributes") => {
                    l.push(l.i, l.i + 11, TokenKind::Keyword);
                    l.i += 11;
                }
                _ => break,
            }
        }
        match l.peek() {
            Some(b'.') if l.s[l.i + 1..l.end].iter().all(u8::is_ascii_whitespace) => {
                self.block = Some((indent, Block::Text));
            }
            Some(b':') if l.s.get(l.i + 1) == Some(&b' ') => {
                l.i += 1;
                l.skip_space();
                let a = l.i;
                l.take_while(is_name);
                if a < l.i {
                    l.push(a, l.i, TokenKind::Tag);
                    self.tail(l, indent);
                }
            }
            Some(b'=') => l.push(l.i, l.i + 1, TokenKind::Operator),
            Some(b'!') if l.s.get(l.i + 1) == Some(&b'=') => {
                l.push(l.i, l.i + 2, TokenKind::Operator)
            }
            _ => {}
        }
    }
}

struct Line<'a> {
    s: &'a [u8],
    i: usize,
    end: usize,
    out: Vec<(usize, usize, TokenKind)>,
}

impl Line<'_> {
    fn peek(&self) -> Option<u8> {
        (self.i < self.end).then(|| self.s[self.i])
    }

    fn push(&mut self, a: usize, b: usize, kind: TokenKind) {
        let b = b.min(self.end);
        if a < b {
            self.out.push((a, b, kind));
        }
    }

    fn take_while(&mut self, f: impl Fn(u8) -> bool) {
        while self.peek().is_some_and(&f) {
            self.i += 1;
        }
    }

    fn skip_space(&mut self) {
        self.take_while(|b| b == b' ' || b == b'\t');
    }

    /// 从 `(` 之后着色属性，返回属性列表是否在本行闭合。
    fn attributes(&mut self) -> bool {
        while let Some(b) = self.peek() {
            match b {
                b')' => {
                    self.i += 1;
                    return true;
                }
                b'"' | b'\'' | b'`' => self.value(),
                b if b.is_ascii_whitespace() || b == b',' => self.i += 1,
                _ => {
                    let a = self.i;
                    self.take_while(|b| !b.is_ascii_whitespace() && !b",=!()\"'`".contains(&b));
                    if a == self.i {
                        self.i += 1;
                        continue;
                    }
                    self.push(a, self.i, TokenKind::Attribute);
                    self.skip_space();
                    let op = if self.s[self.i..self.end].starts_with(b"!=") {
                        2
                    } else {
                        usize::from(self.peek() == Some(b'='))
                    };
                    if op > 0 {
                        self.push(self.i, self.i + op, TokenKind::Operator);
                        self.i += op;
                        self.skip_space();
                        self.value();
                    }
                }
            }
        }
        false
    }

    /// mixin 调用的参数，到 `)` 或行尾为止。
    fn arguments(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b')' => {
                    self.i += 1;
                    return;
                }
                b if b.is_ascii_whitespace() || b == b',' => self.i += 1,
                _ => {
                    let a = self.i;
                    self.value();
                    if a == self.i {
                        self.i += 1;
                    }
                }
            }
        }
    }

    /// 属性值：带引号的字符串，或到空白、逗号、`)` 为止的表达式。
    fn value(&mut self) {
        let a = self.i;
        match self.peek() {
            Some(quote @ (b'"' | b'\'' | b'`')) => {
                self.i += 1;
                while let Some(b) = self.peek() {
                    self.i += if b == b'\\' { 2 } else { 1 };
                    if b == quote {
                        break;
                    }
                }
                self.i = self.i.min(self.end);
                self.push(a, self.i, TokenKind::String);
            }
            _ => {
                let mut depth = 0usize;
                while let Some(b) = self.peek() {
                    match b {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' if depth == 0 => break,
                        b')' | b']' | b'}' => depth -= 1,
                        b',' if depth == 0 => break,
                        b if b.is_ascii_whitespace() && depth == 0 => break,
                        _ => {}
                    }
                    self.i += 1;
                }
                let word = &self.s[a..self.i];
                if !word.is_empty() && word.iter().all(|b| b.is_ascii_digit() || *b == b'.') {
                    self.push(a, self.i, TokenKind::Number);
                } else if matches!(word, b"true" | b"false" | b"null" | b"undefined") {
                    self.push(a, self.i, TokenKind::Builtin);
                }
            }
        }
    }
}

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}
