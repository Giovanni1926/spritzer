//! SOAP nell'API explorer: una richiesta SOAP è un `POST` con `Content-Type: text/xml` e
//! `SOAPAction` (1.1) o `application/soap+xml; action="…"` (1.2) e una busta `Envelope` nel
//! corpo. Nessun metadato in più nel file `.http`: la versione si riconosce dagli header.
//!
//! Qui: versione dagli header, header per 1.1/1.2, busta di un'operazione, lettura del WSDL
//! (operazioni, `soapAction`, indirizzo del servizio, namespace, parametri) con roxmltree.

use crate::entity::http_file::{Request, header, set_header};

const NS_WSDL: &str = "http://schemas.xmlsoap.org/wsdl/";
const NS_SOAP11: &str = "http://schemas.xmlsoap.org/wsdl/soap/";
const NS_SOAP12: &str = "http://schemas.xmlsoap.org/wsdl/soap12/";
const NS_XSD: &str = "http://www.w3.org/2001/XMLSchema";
pub const ENV11: &str = "http://schemas.xmlsoap.org/soap/envelope/";
pub const ENV12: &str = "http://www.w3.org/2003/05/soap-envelope";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    V11,
    V12,
}

impl Version {
    pub fn label(self) -> &'static str {
        match self {
            Version::V11 => "SOAP 1.1",
            Version::V12 => "SOAP 1.2",
        }
    }
}

/// Versione SOAP della richiesta, dagli header (`None` = non è SOAP).
pub fn version(headers: &[(String, String)]) -> Option<Version> {
    let ct = header(headers, "Content-Type").unwrap_or("").to_ascii_lowercase();
    if ct.contains("application/soap+xml") {
        Some(Version::V12)
    } else if header(headers, "SOAPAction").is_some() {
        Some(Version::V11)
    } else {
        None
    }
}

/// Azione SOAP scritta negli header (senza virgolette).
pub fn action(headers: &[(String, String)]) -> Option<String> {
    if let Some(a) = header(headers, "SOAPAction") {
        return Some(a.trim().trim_matches('"').to_string());
    }
    let ct = header(headers, "Content-Type")?;
    let i = ct.to_ascii_lowercase().find("action=")?;
    let rest = &ct[i + 7..];
    let v = rest.split(';').next().unwrap_or("").trim().trim_matches('"');
    Some(v.to_string())
}

/// Imposta gli header SOAP per la versione e l'azione (toglie quelli dell'altra versione).
pub fn set_headers(headers: &mut Vec<(String, String)>, v: Version, action: &str) {
    match v {
        Version::V11 => {
            set_header(headers, "Content-Type", Some("text/xml; charset=utf-8"));
            set_header(headers, "SOAPAction", Some(&format!("\"{action}\"")));
        }
        Version::V12 => {
            let ct = if action.is_empty() {
                "application/soap+xml; charset=utf-8".to_string()
            } else {
                format!("application/soap+xml; charset=utf-8; action=\"{action}\"")
            };
            set_header(headers, "Content-Type", Some(&ct));
            set_header(headers, "SOAPAction", None);
        }
    }
}

/// Cambia versione a una richiesta SOAP: header e namespace della busta nel corpo.
pub fn switch_version(r: &mut Request, v: Version) {
    let act = action(&r.headers).unwrap_or_default();
    set_headers(&mut r.headers, v, &act);
    let (from, to) = match v {
        Version::V11 => (ENV12, ENV11),
        Version::V12 => (ENV11, ENV12),
    };
    r.body = r.body.replace(from, to);
}

/// Busta di un'operazione: `<tns:Op>` con un elemento `?` per parametro.
pub fn envelope(v: Version, op: &Operation) -> String {
    let env = match v {
        Version::V11 => ENV11,
        Version::V12 => ENV12,
    };
    let q = |name: &str| if op.qualified { format!("tns:{name}") } else { name.to_string() };
    let mut s = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<soap:Envelope xmlns:soap=\"{env}\" xmlns:tns=\"{}\">\n  <soap:Header/>\n  <soap:Body>\n", op.ns);
    if op.params.is_empty() {
        s.push_str(&format!("    <tns:{}/>\n", op.element));
    } else {
        s.push_str(&format!("    <tns:{}>\n", op.element));
        for p in &op.params {
            s.push_str(&format!("      <{0}>?</{0}>\n", q(p)));
        }
        s.push_str(&format!("    </tns:{}>\n", op.element));
    }
    s.push_str("  </soap:Body>\n</soap:Envelope>");
    s
}

/// Applica un'operazione alla richiesta: metodo POST, URL del servizio, header e busta.
pub fn apply(r: &mut Request, v: Version, op: &Operation) {
    r.method = "POST".into();
    if !op.address.is_empty() {
        r.url = op.address.clone();
    }
    set_headers(&mut r.headers, v, &op.action);
    r.body = envelope(v, op);
}

/// Operazione di un servizio, letta dal WSDL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub name: String,
    pub action: String,
    /// Versioni per cui il WSDL ha un binding con questa operazione.
    pub versions: Vec<Version>,
    /// Indirizzo del servizio (`soap:address location`).
    pub address: String,
    /// Elemento radice del corpo (document/literal: l'elemento del messaggio; rpc: l'operazione).
    pub element: String,
    /// Namespace dell'elemento.
    pub ns: String,
    /// Nomi dei parametri (figli dell'elemento).
    pub params: Vec<String>,
    /// I parametri vanno qualificati col namespace (`elementFormDefault="qualified"`).
    pub qualified: bool,
}

/// Nome locale di un QName (`tns:Add` → `Add`).
fn local(q: &str) -> &str {
    q.rsplit(':').next().unwrap_or(q)
}

/// Legge un WSDL 1.1: operazioni dei binding SOAP 1.1 e 1.2 (una voce per nome).
pub fn parse_wsdl(xml: &str) -> Result<Vec<Operation>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("WSDL non valido: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "definitions" {
        return Err("non è un WSDL 1.1 (manca <definitions>)".into());
    }
    let tns = root.attribute("targetNamespace").unwrap_or("").to_string();
    let wsdl = |n: &roxmltree::Node, name: &str| n.tag_name().name() == name && n.tag_name().namespace() == Some(NS_WSDL);
    let soap_ns = |n: &roxmltree::Node| match n.tag_name().namespace() {
        Some(NS_SOAP11) => Some(Version::V11),
        Some(NS_SOAP12) => Some(Version::V12),
        _ => None,
    };
    // Indirizzo di ogni binding (service/port).
    let mut address: Vec<(String, Version, String)> = Vec::new();
    for port in root.descendants().filter(|n| wsdl(n, "port")) {
        let binding = local(port.attribute("binding").unwrap_or("")).to_string();
        for a in port.children().filter(|n| n.tag_name().name() == "address") {
            if let Some(v) = soap_ns(&a) {
                address.push((binding.clone(), v, a.attribute("location").unwrap_or("").to_string()));
            }
        }
    }
    // Schemi: elementi globali → (namespace, figli, qualificati).
    let schemas: Vec<roxmltree::Node> = root.descendants().filter(|n| n.tag_name().name() == "schema" && n.tag_name().namespace() == Some(NS_XSD)).collect();
    let element_info = |name: &str| -> Option<(String, Vec<String>, bool)> {
        for s in &schemas {
            let Some(el) = s.children().find(|n| n.tag_name().name() == "element" && n.attribute("name") == Some(name)) else { continue };
            let ns = s.attribute("targetNamespace").unwrap_or(&tns).to_string();
            let qualified = s.attribute("elementFormDefault") == Some("qualified");
            // Figli dell'elemento (tipo anonimo) o del complexType nominato.
            let ty = el.attribute("type").map(local);
            let ct = match ty {
                Some(t) => s.children().find(|n| n.tag_name().name() == "complexType" && n.attribute("name") == Some(t)),
                None => el.children().find(|n| n.tag_name().name() == "complexType"),
            };
            let params = ct
                .map(|c| {
                    c.descendants()
                        .filter(|n| n.tag_name().name() == "element" && n.tag_name().namespace() == Some(NS_XSD))
                        .filter_map(|n| n.attribute("name").or_else(|| n.attribute("ref").map(local)).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            return Some((ns, params, qualified));
        }
        None
    };
    // Messaggi: nome → parti (nome, element?).
    let message_parts = |msg: &str| -> Vec<(String, Option<String>)> {
        root.children()
            .find(|n| wsdl(n, "message") && n.attribute("name") == Some(msg))
            .map(|m| {
                m.children()
                    .filter(|p| wsdl(p, "part"))
                    .map(|p| (p.attribute("name").unwrap_or("").to_string(), p.attribute("element").map(|e| local(e).to_string())))
                    .collect()
            })
            .unwrap_or_default()
    };
    // Operazione del portType → messaggio di input.
    let input_message = |op: &str| -> Option<String> {
        root.children()
            .filter(|n| wsdl(n, "portType"))
            .flat_map(|pt| pt.children())
            .find(|n| wsdl(n, "operation") && n.attribute("name") == Some(op))
            .and_then(|o| o.children().find(|n| wsdl(n, "input")))
            .and_then(|i| i.attribute("message"))
            .map(|m| local(m).to_string())
    };

    let mut ops: Vec<Operation> = Vec::new();
    for b in root.children().filter(|n| wsdl(n, "binding")) {
        let bname = b.attribute("name").unwrap_or("");
        let Some(version) = b.children().find_map(|n| (n.tag_name().name() == "binding").then(|| soap_ns(&n)).flatten()) else { continue };
        let rpc = b.children().any(|n| n.tag_name().name() == "binding" && n.attribute("style") == Some("rpc"));
        let addr = address.iter().find(|(bn, v, _)| bn == bname && *v == version).map(|a| a.2.clone()).unwrap_or_default();
        for o in b.children().filter(|n| wsdl(n, "operation")) {
            let name = o.attribute("name").unwrap_or("").to_string();
            let action = o.children().find(|n| n.tag_name().name() == "operation" && soap_ns(n).is_some()).and_then(|n| n.attribute("soapAction")).unwrap_or("").to_string();
            if let Some(existing) = ops.iter_mut().find(|e| e.name == name) {
                if !existing.versions.contains(&version) {
                    existing.versions.push(version);
                }
                if existing.address.is_empty() {
                    existing.address = addr.clone();
                }
                continue;
            }
            let parts = input_message(&name).map(|m| message_parts(&m)).unwrap_or_default();
            let (element, ns, params, qualified) = match parts.first() {
                Some((_, Some(el))) if !rpc => match element_info(el) {
                    Some((ns, params, q)) => (el.clone(), ns, params, q),
                    None => (el.clone(), tns.clone(), Vec::new(), true),
                },
                _ => (name.clone(), tns.clone(), parts.iter().map(|p| p.0.clone()).collect(), false),
            };
            ops.push(Operation { name, action, versions: vec![version], address: addr.clone(), element, ns, params, qualified });
        }
    }
    if ops.is_empty() {
        return Err("il WSDL non contiene operazioni SOAP".into());
    }
    Ok(ops)
}

/// Indirizzo del WSDL proposto per un URL di servizio (`…/calc.asmx` → `…/calc.asmx?WSDL`).
pub fn wsdl_url(service: &str) -> String {
    let s = service.trim();
    if s.is_empty() || s.to_ascii_lowercase().contains("wsdl") {
        return s.to_string();
    }
    format!("{}?WSDL", s.split('?').next().unwrap_or(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALC: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<wsdl:definitions xmlns:soap="http://schemas.xmlsoap.org/wsdl/soap/" xmlns:tns="http://tempuri.org/" xmlns:s="http://www.w3.org/2001/XMLSchema" xmlns:soap12="http://schemas.xmlsoap.org/wsdl/soap12/" targetNamespace="http://tempuri.org/" xmlns:wsdl="http://schemas.xmlsoap.org/wsdl/">
  <wsdl:types>
    <s:schema elementFormDefault="qualified" targetNamespace="http://tempuri.org/">
      <s:element name="Add">
        <s:complexType>
          <s:sequence>
            <s:element minOccurs="1" maxOccurs="1" name="intA" type="s:int" />
            <s:element minOccurs="1" maxOccurs="1" name="intB" type="s:int" />
          </s:sequence>
        </s:complexType>
      </s:element>
      <s:element name="AddResponse"><s:complexType><s:sequence><s:element name="AddResult" type="s:int" /></s:sequence></s:complexType></s:element>
    </s:schema>
  </wsdl:types>
  <wsdl:message name="AddSoapIn"><wsdl:part name="parameters" element="tns:Add" /></wsdl:message>
  <wsdl:message name="AddSoapOut"><wsdl:part name="parameters" element="tns:AddResponse" /></wsdl:message>
  <wsdl:portType name="CalculatorSoap">
    <wsdl:operation name="Add"><wsdl:input message="tns:AddSoapIn" /><wsdl:output message="tns:AddSoapOut" /></wsdl:operation>
  </wsdl:portType>
  <wsdl:binding name="CalculatorSoap" type="tns:CalculatorSoap">
    <soap:binding transport="http://schemas.xmlsoap.org/soap/http" />
    <wsdl:operation name="Add"><soap:operation soapAction="http://tempuri.org/Add" style="document" /></wsdl:operation>
  </wsdl:binding>
  <wsdl:binding name="CalculatorSoap12" type="tns:CalculatorSoap">
    <soap12:binding transport="http://schemas.xmlsoap.org/soap/http" />
    <wsdl:operation name="Add"><soap12:operation soapAction="http://tempuri.org/Add" style="document" /></wsdl:operation>
  </wsdl:binding>
  <wsdl:service name="Calculator">
    <wsdl:port name="CalculatorSoap" binding="tns:CalculatorSoap"><soap:address location="http://www.dneonline.com/calculator.asmx" /></wsdl:port>
    <wsdl:port name="CalculatorSoap12" binding="tns:CalculatorSoap12"><soap12:address location="http://www.dneonline.com/calculator.asmx" /></wsdl:port>
  </wsdl:service>
</wsdl:definitions>"#;

    #[test]
    fn reads_calculator_wsdl() {
        let ops = parse_wsdl(CALC).unwrap();
        assert_eq!(ops.len(), 1);
        let add = &ops[0];
        assert_eq!(add.name, "Add");
        assert_eq!(add.action, "http://tempuri.org/Add");
        assert_eq!(add.versions, vec![Version::V11, Version::V12]);
        assert_eq!(add.address, "http://www.dneonline.com/calculator.asmx");
        assert_eq!((add.element.as_str(), add.ns.as_str()), ("Add", "http://tempuri.org/"));
        assert_eq!(add.params, vec!["intA", "intB"]);
        assert!(add.qualified);
        let env = envelope(Version::V11, add);
        assert!(env.contains(ENV11) && env.contains("<tns:Add>") && env.contains("<tns:intA>?</tns:intA>"));
        assert!(parse_wsdl("<a/>").is_err());
        assert!(parse_wsdl("non xml").is_err());
    }

    #[test]
    fn versions_from_headers() {
        let mut h = Vec::new();
        assert_eq!(version(&h), None);
        set_headers(&mut h, Version::V11, "urn:x");
        assert_eq!(version(&h), Some(Version::V11));
        assert_eq!(action(&h).as_deref(), Some("urn:x"));
        set_headers(&mut h, Version::V12, "urn:x");
        assert_eq!(version(&h), Some(Version::V12));
        assert_eq!(h.len(), 1, "SOAPAction tolto in 1.2");
        assert_eq!(action(&h).as_deref(), Some("urn:x"));
    }

    #[test]
    fn apply_and_switch() {
        let ops = parse_wsdl(CALC).unwrap();
        let mut r = Request::new();
        apply(&mut r, Version::V11, &ops[0]);
        assert_eq!((r.method.as_str(), r.url.as_str()), ("POST", "http://www.dneonline.com/calculator.asmx"));
        switch_version(&mut r, Version::V12);
        assert!(r.body.contains(ENV12) && !r.body.contains(ENV11));
        assert_eq!(version(&r.headers), Some(Version::V12));
        assert_eq!(wsdl_url("http://h/calc.asmx?x=1"), "http://h/calc.asmx?WSDL");
        assert_eq!(wsdl_url("http://h/calc.asmx?wsdl"), "http://h/calc.asmx?wsdl");
    }
}
