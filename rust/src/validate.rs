//! Request validation with the original's exact messages (Pydantic v2 + the app's own validators).

use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

pub const REQUIRED: &str = "Field required";
pub const NOT_STR: &str = "Input should be a valid string";
pub const NOT_LIST: &str = "Input should be a valid list";
pub const NOT_INT: &str = "Input should be a valid integer, unable to parse string as an integer";
pub const BLANK: &str = "can't be blank";
pub const INVALID: &str = "is invalid";

/// Field -> messages, in the order the errors were found (rendered as `{"errors": {...}}`).
#[derive(Default)]
pub struct Errors(pub Vec<(String, Vec<String>)>);

impl Errors {
    pub fn add(&mut self, field: &str, msg: &str) {
        match self.0.iter_mut().find(|(f, _)| f == field) {
            Some((_, msgs)) => msgs.push(msg.to_string()),
            None => self.0.push((field.to_string(), vec![msg.to_string()])),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        for (f, msgs) in &self.0 {
            m.insert(f.clone(), Value::Array(msgs.iter().map(|s| Value::String(s.clone())).collect()));
        }
        let mut root = Map::new();
        root.insert("errors".into(), Value::Object(m));
        Value::Object(root)
    }
}

/// Body shape problems are reported the way Ninja reports them: a JSON `null` body is a missing
/// `data` param, anything that is not an object has no wrapper key, and a wrapper that is not an
/// object has none of its fields (Ninja schemas read attributes from any object).
pub enum Inner<'a> {
    Fields(&'a Map<String, Value>),
    NoFields,
}

pub fn unwrap_body<'a>(body: &'a Value, key: &str, errs: &mut Errors) -> Option<Inner<'a>> {
    let obj = match body {
        Value::Null => {
            errs.add("data", REQUIRED);
            return None;
        }
        Value::Object(o) => o,
        _ => {
            errs.add(key, REQUIRED);
            return None;
        }
    };
    match obj.get(key) {
        None => {
            errs.add(key, REQUIRED);
            None
        }
        Some(Value::Object(inner)) => Some(Inner::Fields(inner)),
        Some(Value::Null) => {
            errs.add(key, "Input should be a valid dictionary or object to extract fields from");
            None
        }
        Some(_) => Some(Inner::NoFields),
    }
}

pub fn get<'a>(inner: &Inner<'a>, field: &str) -> Option<&'a Value> {
    match inner {
        Inner::Fields(m) => m.get(field),
        Inner::NoFields => None,
    }
}

/// A required `str` field. Returns the string when it is present and a string.
pub fn req_str(inner: &Inner, field: &str, errs: &mut Errors) -> Option<String> {
    match get(inner, field) {
        None => {
            errs.add(field, REQUIRED);
            None
        }
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            errs.add(field, NOT_STR);
            None
        }
    }
}

/// `str | None` with a `None` default: absent and null are both `None`.
pub enum OptStr {
    Unset,
    Null,
    Str(String),
}

pub fn opt_str(inner: &Inner, field: &str, errs: &mut Errors) -> Option<OptStr> {
    match get(inner, field) {
        None => Some(OptStr::Unset),
        Some(Value::Null) => Some(OptStr::Null),
        Some(Value::String(s)) => Some(OptStr::Str(s.clone())),
        Some(_) => {
            errs.add(field, NOT_STR);
            None
        }
    }
}

/// `list[str]` with an EMPTY default. `Ok(None)` means not sent.
pub fn tag_list(inner: &Inner, errs: &mut Errors) -> Result<Option<Vec<String>>, ()> {
    match get(inner, "tagList") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            let mut ok = true;
            for (i, it) in items.iter().enumerate() {
                match it {
                    Value::String(s) => out.push(s.clone()),
                    _ => {
                        errs.add(&i.to_string(), NOT_STR);
                        ok = false;
                    }
                }
            }
            if ok {
                Ok(Some(out))
            } else {
                Err(())
            }
        }
        Some(_) => {
            errs.add("tagList", NOT_LIST);
            Err(())
        }
    }
}

/// Fields of the user update: `Email | None | EMPTY` run through `none_to_blank`.
pub fn update_str(inner: &Inner, field: &str, errs: &mut Errors) -> Result<Option<String>, ()> {
    match get(inner, field) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(String::new())),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => {
            errs.add("str", NOT_STR);
            errs.add("_Empty", "Input should be a valid dictionary or instance of _Empty");
            Err(())
        }
    }
}

/// Pydantic's lax `int` from a query/path string: surrounding whitespace allowed, and a
/// fractional part only when it is zero (`"1.0"` is 1, `"1.5"` is an error).
pub fn parse_int(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if let Ok(n) = s.parse::<i64>() {
        return Some(n);
    }
    let (int_part, frac) = s.split_once('.')?;
    if frac.is_empty() || !frac.bytes().all(|b| b == b'0') {
        return None;
    }
    int_part.parse::<i64>().ok()
}

/// The checks `email-validator` makes without a DNS lookup, and its normalisation
/// (lowercase domain, NFC). Returns `None` when the address is invalid.
pub fn normalize_email(v: &str) -> Option<String> {
    let v: String = v.nfc().collect();
    let (local, domain) = v.rsplit_once('@')?;
    if local.is_empty() || local.chars().count() > 64 || local.contains('@') {
        return None;
    }
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return None;
    }
    let atext = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c) || (c as u32) > 127;
    if !local.chars().all(atext) {
        return None;
    }
    let domain = domain.to_lowercase();
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') {
        return None;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    for l in &labels {
        if l.is_empty() || l.chars().count() > 63 || l.starts_with('-') || l.ends_with('-') {
            return None;
        }
        if !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || ((c as u32) > 127 && c.is_alphanumeric())) {
            return None;
        }
    }
    let tld = labels.last()?;
    if tld.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    const SPECIAL_USE: [&str; 6] = ["arpa", "invalid", "local", "localhost", "onion", "test"];
    if SPECIAL_USE.iter().any(|s| domain == *s || domain.ends_with(&format!(".{s}"))) {
        return None;
    }
    Some(format!("{local}@{domain}"))
}

/// Django's `slugify`: NFKD, drop non-ASCII, lowercase, keep `\w`, whitespace and `-`,
/// collapse runs of whitespace/hyphens to one hyphen, strip `-` and `_` at the ends.
pub fn slugify(title: &str) -> String {
    let ascii: String = title.nfkd().filter(|c| c.is_ascii()).collect::<String>().to_lowercase();
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1f');
    let kept: String = ascii.chars().filter(|&c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || is_space(c)).collect();
    let mut out = String::with_capacity(kept.len());
    let mut in_run = false;
    for c in kept.chars() {
        if c == '-' || is_space(c) {
            if !in_run {
                out.push('-');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out.trim_matches(|c| c == '-' || c == '_').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_like_django() {
        assert_eq!(slugify("Ærø Øl – Café ☕ probe"), "r-l-cafe-probe");
        assert_eq!(slugify("  Hello,  World!_ "), "hello-world");
        assert_eq!(slugify("Test Article case"), "test-article-case");
    }

    #[test]
    fn email_rules() {
        assert_eq!(normalize_email("X_p@Example.COM").as_deref(), Some("X_p@example.com"));
        assert!(normalize_email("a@b").is_none());
        assert!(normalize_email("ab@localhost").is_none());
        assert!(normalize_email("ab@exa mple.com").is_none());
        assert!(normalize_email("ea_dup_case@").is_none());
        assert!(normalize_email("not-an-email").is_none());
        assert_eq!(normalize_email("ä@exämple.com").as_deref(), Some("ä@exämple.com"));
    }

    #[test]
    fn ints_like_pydantic() {
        assert_eq!(parse_int(" 1"), Some(1));
        assert_eq!(parse_int("1.0"), Some(1));
        assert_eq!(parse_int("1.5"), None);
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("abc"), None);
    }
}
