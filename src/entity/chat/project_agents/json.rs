//! Lettore JSON che ricorda dove sta ogni valore: serve per dire la riga di un errore e per
//! riscrivere il file toccando solo ciò che cambia.

const DEPTH: usize = 32;

#[derive(Debug)]
pub struct Node {
    pub start: usize,
    pub end: usize,
    pub value: Value,
}

#[derive(Debug)]
pub enum Value {
    /// `null`.
    Null,
    /// Numero, `true` o `false`: nel file degli agenti non servono.
    Other,
    String(String),
    Array(Vec<Node>),
    Object(Vec<Member>),
}

#[derive(Debug)]
pub struct Member {
    pub key: String,
    pub key_start: usize,
    pub value: Node,
}

#[derive(Debug)]
pub struct Error {
    pub at: usize,
    pub reason: String,
}

pub fn parse(text: &str) -> Result<Node, Error> {
    let mut p = Parser { text, at: 0 };
    let node = p.value(0)?;
    p.blank();
    if p.at < text.len() {
        return Err(p.error("testo dopo la fine"));
    }
    Ok(node)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn error(&self, reason: &str) -> Error {
        Error { at: self.at, reason: reason.to_string() }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn blank(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.blank();
        let ok = self.peek() == Some(c);
        if ok {
            self.at += 1;
        }
        ok
    }

    fn value(&mut self, depth: usize) -> Result<Node, Error> {
        if depth > DEPTH {
            return Err(self.error("troppo annidato"));
        }
        self.blank();
        let start = self.at;
        let value = match self.peek() {
            Some(b'{') => {
                self.at += 1;
                let mut members = Vec::new();
                if !self.eat(b'}') {
                    loop {
                        self.blank();
                        let key_start = self.at;
                        let key = self.string()?;
                        if !self.eat(b':') {
                            return Err(self.error("manca «:»"));
                        }
                        members.push(Member { key, key_start, value: self.value(depth + 1)? });
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return Err(self.error("manca «,» o «}»"));
                        }
                    }
                }
                Value::Object(members)
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                if !self.eat(b']') {
                    loop {
                        items.push(self.value(depth + 1)?);
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return Err(self.error("manca «,» o «]»"));
                        }
                    }
                }
                Value::Array(items)
            }
            Some(b'"') => Value::String(self.string()?),
            _ => self.word()?,
        };
        Ok(Node { start, end: self.at, value })
    }

    fn word(&mut self) -> Result<Value, Error> {
        let rest = &self.text[self.at..];
        let len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).unwrap_or(rest.len());
        let word = &rest[..len];
        let value = match word {
            "null" => Value::Null,
            "true" | "false" => Value::Other,
            w if w.parse::<f64>().is_ok_and(f64::is_finite) && w.starts_with(|c: char| c == '-' || c.is_ascii_digit()) => Value::Other,
            _ => return Err(self.error("valore non riconosciuto")),
        };
        self.at += len;
        Ok(value)
    }

    fn string(&mut self) -> Result<String, Error> {
        if self.peek() != Some(b'"') {
            return Err(self.error("serve un testo fra virgolette"));
        }
        let start = self.at;
        let bytes = self.text.as_bytes();
        let mut i = start + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'"' => {
                    // Le sequenze di escape e i controlli li giudica serde_json.
                    let s = serde_json::from_str::<String>(&self.text[start..=i]).map_err(|_| self.error("testo non valido"))?;
                    self.at = i + 1;
                    return Ok(s);
                }
                _ => i += 1,
            }
        }
        Err(self.error("testo senza virgolette di chiusura"))
    }
}
