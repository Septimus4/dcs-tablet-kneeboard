//! Reader for the Lua table literals DCS writes inside a .miz
//! (`mission = { ... }`, `dictionary = { ... }`).
//!
//! Data only: strings, numbers, booleans, nil and tables. Nothing is
//! executed. A table whose keys are exactly 1..n becomes a list; any other
//! table becomes a map with string keys (numbers are written as text).

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

static NIL: Value = Value::Nil;

impl Value {
    /// `v["key"]`, or Nil. Works on lists with a numeric key ("1" is the first item).
    pub fn get(&self, key: &str) -> &Value {
        match self {
            Value::Map(m) => m.get(key).unwrap_or(&NIL),
            Value::List(l) => key
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| l.get(i))
                .unwrap_or(&NIL),
            _ => &NIL,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn bool(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    pub fn is_nil(&self) -> bool {
        matches!(self, Value::Nil)
    }

    /// The items of a list, or the values of a map ordered by numeric key
    /// (DCS sometimes writes sparse arrays).
    pub fn items(&self) -> Vec<&Value> {
        match self {
            Value::List(l) => l.iter().collect(),
            Value::Map(m) => {
                let mut v: Vec<(&String, &Value)> = m.iter().collect();
                v.sort_by(|a, b| match (a.0.parse::<i64>(), b.0.parse::<i64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    _ => a.0.cmp(b.0),
                });
                v.into_iter().map(|(_, v)| v).collect()
            }
            _ => Vec::new(),
        }
    }
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lua: {}", self.0)
    }
}

impl std::error::Error for Error {}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn err<T>(&self, what: &str) -> Result<T, Error> {
        Err(Error(format!("{what} at byte {}", self.i)))
    }

    fn skip(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"--") {
                self.i += 2;
                if let Some(level) = self.long_bracket_level() {
                    let _ = self.long_string(level);
                } else {
                    while self.i < self.s.len() && self.s[self.i] != b'\n' {
                        self.i += 1;
                    }
                }
                continue;
            }
            break;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.s.get(self.i).copied()
    }

    fn expect(&mut self, c: u8) -> Result<(), Error> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            self.err(&format!("'{}' expected", c as char))
        }
    }

    /// At `[[` or `[==[`: the number of `=`.
    fn long_bracket_level(&self) -> Option<usize> {
        if self.s.get(self.i) != Some(&b'[') {
            return None;
        }
        let mut j = self.i + 1;
        while self.s.get(j) == Some(&b'=') {
            j += 1;
        }
        (self.s.get(j) == Some(&b'[')).then_some(j - self.i - 1)
    }

    fn long_string(&mut self, level: usize) -> Result<String, Error> {
        self.i += level + 2;
        let close: Vec<u8> = std::iter::once(b']')
            .chain(std::iter::repeat_n(b'=', level))
            .chain(std::iter::once(b']'))
            .collect();
        let start = self.i;
        let Some(pos) = self.s[start..]
            .windows(close.len())
            .position(|w| w == close.as_slice())
        else {
            return self.err("unterminated long string");
        };
        self.i = start + pos + close.len();
        let mut body = &self.s[start..start + pos];
        if body.first() == Some(&b'\n') {
            body = &body[1..];
        }
        Ok(String::from_utf8_lossy(body).into_owned())
    }

    fn string(&mut self, quote: u8) -> Result<String, Error> {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return self.err("unterminated string");
            };
            self.i += 1;
            if c == quote {
                return Ok(String::from_utf8_lossy(&out).into_owned());
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let Some(&e) = self.s.get(self.i) else {
                return self.err("bad escape");
            };
            self.i += 1;
            match e {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                b'a' => out.push(7),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'v' => out.push(11),
                b'0'..=b'9' => {
                    let mut n: u32 = (e - b'0') as u32;
                    for _ in 0..2 {
                        match self.s.get(self.i) {
                            Some(d) if d.is_ascii_digit() => {
                                n = n * 10 + (d - b'0') as u32;
                                self.i += 1;
                            }
                            _ => break,
                        }
                    }
                    out.push(n.min(255) as u8);
                }
                other => out.push(other), // \\ \" \' and escaped newline
            }
        }
    }

    fn name(&mut self) -> Option<&'a str> {
        let start = self.i;
        let first = *self.s.get(start)?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let mut j = start + 1;
        while j < self.s.len() && (self.s[j].is_ascii_alphanumeric() || self.s[j] == b'_') {
            j += 1;
        }
        self.i = j;
        std::str::from_utf8(&self.s[start..j]).ok()
    }

    fn number(&mut self) -> Option<f64> {
        let start = self.i;
        let mut j = start;
        if self.s.get(j) == Some(&b'-') {
            j += 1;
        }
        if self.s[j..].starts_with(b"0x") || self.s[j..].starts_with(b"0X") {
            let hs = j + 2;
            let mut k = hs;
            while k < self.s.len() && self.s[k].is_ascii_hexdigit() {
                k += 1;
            }
            let v = i64::from_str_radix(std::str::from_utf8(&self.s[hs..k]).ok()?, 16).ok()? as f64;
            self.i = k;
            return Some(if self.s[start] == b'-' { -v } else { v });
        }
        while j < self.s.len()
            && (self.s[j].is_ascii_digit()
                || self.s[j] == b'.'
                || self.s[j] == b'e'
                || self.s[j] == b'E'
                || ((self.s[j] == b'-' || self.s[j] == b'+')
                    && matches!(self.s.get(j - 1), Some(b'e') | Some(b'E'))))
        {
            j += 1;
        }
        let text = std::str::from_utf8(&self.s[start..j]).ok()?;
        let v = text.parse::<f64>().ok()?;
        self.i = j;
        Some(v)
    }

    fn value(&mut self) -> Result<Value, Error> {
        match self.peek() {
            Some(b'{') => self.table(),
            Some(q @ (b'"' | b'\'')) => Ok(Value::Str(self.string(q)?)),
            Some(b'[') => match self.long_bracket_level() {
                Some(level) => Ok(Value::Str(self.long_string(level)?)),
                None => self.err("value expected"),
            },
            Some(c) if c.is_ascii_digit() || c == b'-' || c == b'.' => match self.number() {
                Some(n) => Ok(Value::Num(n)),
                None => self.err("bad number"),
            },
            Some(_) => {
                let at = self.i;
                match self.name() {
                    Some("true") => Ok(Value::Bool(true)),
                    Some("false") => Ok(Value::Bool(false)),
                    Some("nil") => Ok(Value::Nil),
                    _ => {
                        self.i = at;
                        self.err("value expected")
                    }
                }
            }
            None => self.err("unexpected end"),
        }
    }

    fn key_text(v: &Value) -> String {
        match v {
            Value::Str(s) => s.clone(),
            Value::Num(n) if n.fract() == 0.0 => format!("{}", *n as i64),
            Value::Num(n) => format!("{n}"),
            Value::Bool(b) => b.to_string(),
            _ => String::new(),
        }
    }

    fn table(&mut self) -> Result<Value, Error> {
        self.expect(b'{')?;
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        let mut n = 0usize;
        let mut all_positional = true;
        loop {
            match self.peek() {
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return self.err("unterminated table"),
                _ => {}
            }
            if self.peek() == Some(b'[') && self.long_bracket_level().is_none() {
                self.i += 1;
                let key = self.value()?;
                self.expect(b']')?;
                self.expect(b'=')?;
                let v = self.value()?;
                map.insert(Self::key_text(&key), v);
            } else {
                let at = self.i;
                let named = match self.name() {
                    Some(w) if !matches!(w, "true" | "false" | "nil") => {
                        if self.peek() == Some(b'=') {
                            self.i += 1;
                            Some(w.to_string())
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                match named {
                    Some(k) => {
                        let v = self.value()?;
                        map.insert(k, v);
                    }
                    None => {
                        self.i = at;
                        n += 1;
                        let v = self.value()?;
                        map.insert(n.to_string(), v);
                    }
                }
            }
            match self.peek() {
                Some(b',') | Some(b';') => self.i += 1,
                Some(b'}') => {}
                _ => return self.err("',' or '}' expected"),
            }
        }
        // 1..n keys → list
        let len = map.len();
        if len > 0 {
            for k in 1..=len {
                if !map.contains_key(&k.to_string()) {
                    all_positional = false;
                    break;
                }
            }
        } else {
            all_positional = false;
        }
        if all_positional {
            let mut list = Vec::with_capacity(len);
            for k in 1..=len {
                list.push(map.remove(&k.to_string()).unwrap_or(Value::Nil));
            }
            Ok(Value::List(list))
        } else {
            Ok(Value::Map(map))
        }
    }
}

/// `name = value` statements (one or more) → map of name to value.
pub fn parse_assignments(text: &str) -> Result<BTreeMap<String, Value>, Error> {
    let mut r = Reader {
        s: text.as_bytes(),
        i: 0,
    };
    let mut out = BTreeMap::new();
    loop {
        r.skip();
        if r.i >= r.s.len() {
            return Ok(out);
        }
        let Some(name) = r.name() else {
            return r.err("assignment expected");
        };
        r.expect(b'=')?;
        let v = r.value()?;
        out.insert(name.to_string(), v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_maps_strings() {
        let t = parse_assignments(r#"x = { [1] = "a\n\"b\"", [2] = 2.5, k = true, ["n"] = -3, }"#)
            .unwrap();
        let x = &t["x"];
        assert_eq!(x.get("1").str(), Some("a\n\"b\""));
        assert_eq!(x.get("2").num(), Some(2.5));
        assert!(x.get("k").bool());
        assert_eq!(x.get("n").num(), Some(-3.0));
        let t = parse_assignments("y = { 1, 2, 3 } -- comment\nz = {[1] = {}, }").unwrap();
        assert_eq!(
            t["y"],
            Value::List(vec![Value::Num(1.0), Value::Num(2.0), Value::Num(3.0)])
        );
        assert_eq!(t["z"].items().len(), 1);
        let t = parse_assignments(
            "s = [==[\nlong ]] string]==] w = 1e3 h = 0x10 e = \"caf\\195\\169\"",
        )
        .unwrap();
        assert_eq!(t["s"].str(), Some("long ]] string"));
        assert_eq!(t["w"].num(), Some(1000.0));
        assert_eq!(t["h"].num(), Some(16.0));
        assert_eq!(t["e"].str(), Some("café"));
    }

    #[test]
    fn sparse_lists_stay_maps_in_order() {
        let t = parse_assignments("a = { [2] = 'b', [10] = 'c', [1] = 'a', }").unwrap();
        let v: Vec<_> = t["a"].items().iter().filter_map(|v| v.str()).collect();
        assert_eq!(v, ["a", "b", "c"]);
    }
}
