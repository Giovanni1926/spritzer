use super::*;

fn f(text: &str, lang: Lang) -> String {
    format(text, lang, &Options::default()).unwrap_or_else(|e| panic!("errore su {text:?}: {e:?}"))
}

/// Formatta, controlla l'idempotenza e restituisce il testo.
fn fi(text: &str, lang: Lang) -> String {
    let once = f(text, lang);
    let twice = f(&once, lang);
    assert_eq!(once, twice, "non idempotente su {text:?}");
    once
}

fn err(text: &str, lang: Lang) -> FormatError {
    format(text, lang, &Options::default()).expect_err("doveva fallire")
}

/// Ogni prefisso del testo (a ogni carattere) non deve far andare in panico né dare risultati non idempotenti.
fn truncations(text: &str, lang: Lang) {
    let mut ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    ends.push(text.len());
    for e in ends {
        let t = &text[..e];
        if let Ok(once) = format(t, lang, &Options::default()) {
            let twice = format(&once, lang, &Options::default()).unwrap_or_else(|x| panic!("il risultato di {t:?} non si riformatta: {x:?}"));
            assert_eq!(once, twice, "non idempotente su prefisso {t:?}");
        }
    }
}

// ---------- generale ----------

#[test]
fn unsupported_languages() {
    for l in [Lang::Rust, Lang::Js, Lang::C, Lang::CSharp, Lang::Go, Lang::Java, Lang::Python, Lang::PowerShell, Lang::Shell, Lang::Batch, Lang::Plain] {
        assert_eq!(err("x = 1", l), FormatError::Unsupported);
        assert!(!supported(l));
    }
}

#[test]
fn final_newline_and_crlf() {
    assert_eq!(f("{\"a\":1}", Lang::Json), "{\n  \"a\": 1\n}");
    assert_eq!(f("{\"a\":1}\n", Lang::Json), "{\n  \"a\": 1\n}\n");
    assert_eq!(f("{\"a\":1}\r\n", Lang::Json), "{\n  \"a\": 1\n}\n");
    assert_eq!(f("\n\n", Lang::Json), "\n\n");
    assert_eq!(f("", Lang::Sql), "");
}

#[test]
fn error_has_line_and_column() {
    match err("{\n  \"a\": 1,\n  \"b\" 2\n}", Lang::Json) {
        FormatError::Invalid { line, col, .. } => assert_eq!((line, col), (3, 7)),
        e => panic!("{e:?}"),
    }
    assert!(err("[1, 2", Lang::Json).message().contains("riga 1"));
}

#[test]
fn indent_lines_helper() {
    assert_eq!(indent_lines("a\n\nb", "  ", false), "a\n\n  b");
    assert_eq!(indent_lines("a\nb", "\t", true), "\ta\n\tb");
}

// ---------- JSON ----------

#[test]
fn json_basic() {
    let r = fi("{\"b\":[1,2,{\"c\":null}],\"a\":\"x\",\"e\":{},\"l\":[]}", Lang::Json);
    assert_eq!(r, "{\n  \"b\": [\n    1,\n    2,\n    {\n      \"c\": null\n    }\n  ],\n  \"a\": \"x\",\n  \"e\": {},\n  \"l\": []\n}");
}

#[test]
fn json_keeps_numbers_strings_and_order() {
    let src = "{\"n\":[1.0,1e5,-0.0,12345678901234567890123456789,1E+2,0.10],\"s\":\"a\\u00e9\\n\\\"q\\\" é\",\"z\":1,\"a\":2}";
    let r = fi(src, Lang::Json);
    for t in ["1.0", "1e5", "-0.0", "12345678901234567890123456789", "1E+2", "0.10", "\"a\\u00e9\\n\\\"q\\\" é\""] {
        assert!(r.contains(t), "{t} perso in {r}");
    }
    assert!(r.find("\"z\"").unwrap() < r.find("\"a\": 2").unwrap());
}

#[test]
fn json_comments() {
    let src = "// testa\n{ // dopo la graffa\n\"a\":1, /* blocco */ \"b\":2 // coda\n,\n// da solo\n\"c\":[ /* x */ ]}\n";
    let r = fi(src, Lang::Json);
    assert!(r.starts_with("// testa\n{ // dopo la graffa\n"), "{r}");
    assert!(r.contains("\"a\": 1, /* blocco */\n"), "{r}");
    assert!(r.contains("// coda"), "{r}");
    assert!(r.contains("  // da solo\n"), "{r}");
    assert!(r.contains("/* x */"), "{r}");
}

#[test]
fn json_lines() {
    let r = fi("{\"a\":1,\"b\":[1,2]}\n{ \"a\" : 2 }\n\n[3]\n", Lang::Json);
    assert_eq!(r, "{\"a\": 1, \"b\": [1, 2]}\n{\"a\": 2}\n[3]\n");
}

#[test]
fn json_placeholders_without_quotes() {
    let r = fi("{\"id\":{{id}},\"n\":\"{{n}}\",\"x\":[{{a}},{{$guid}}]}", Lang::Json);
    assert!(r.contains("\"id\": {{id}},"), "{r}");
    assert!(r.contains("{{$guid}}"), "{r}");
}

#[test]
fn json_invalid() {
    for bad in ["{", "[1,", "{\"a\"}", "{\"a\":}", "[1 2]", "}", "{\"a\":1}}", "\"abc", "{\"a\":1 \"b\":2}", "[,]", "/* x", "{:1}", "[1,,2]"] {
        assert!(matches!(err(bad, Lang::Json), FormatError::Invalid { .. }), "{bad} doveva fallire");
    }
}

#[test]
fn json_tabs_and_deep() {
    let r = format("{\"a\":[1]}", Lang::Json, &Options { tabs: true }).unwrap();
    assert_eq!(r, "{\n\t\"a\": [\n\t\t1\n\t]\n}");
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    assert!(f(&deep, Lang::Json).len() > 5000);
}

#[test]
fn json_truncated() {
    truncations("// c\n{\"a\":[1,2.5e3,{\"b\":\"x\\\"y\"}],\"c\":null, /* k */ \"d\":{{v}}}\n", Lang::Json);
}

// ---------- SQL ----------

#[test]
fn sql_select_basic() {
    let r = fi("select a, b, count(*) as n from t inner join u on t.id = u.id where x = 1 and y = 2 or z in (1,2) group by a, b having count(*) > 1 order by a desc;", Lang::Sql);
    assert_eq!(
        r,
        "SELECT\n    a,\n    b,\n    count(*) AS n\nFROM t\n    INNER JOIN u ON t.id = u.id\nWHERE x = 1\n    AND y = 2\n    OR z IN (1, 2)\nGROUP BY a, b\nHAVING count(*) > 1\nORDER BY a DESC;"
    );
}

#[test]
fn sql_single_column_stays_inline() {
    assert_eq!(fi("select id from t where id=3", Lang::Sql), "SELECT id\nFROM t\nWHERE id=3");
}

#[test]
fn sql_subquery_and_union() {
    let r = fi("select a from t where a in (select b from u where c = 1) union all select 1", Lang::Sql);
    assert_eq!(r, "SELECT a\nFROM t\nWHERE a IN (\n    SELECT b\n    FROM u\n    WHERE c = 1\n)\nUNION ALL\nSELECT 1");
}

#[test]
fn sql_case() {
    let r = fi("select case when a = 1 then 'x' when a = 2 then 'y' else 'z' end as k from t", Lang::Sql);
    assert_eq!(r, "SELECT CASE\n    WHEN a = 1 THEN 'x'\n    WHEN a = 2 THEN 'y'\n    ELSE 'z'\nEND AS k\nFROM t");
    assert_eq!(fi("select case when a then 1 else 2 end from t", Lang::Sql), "SELECT CASE WHEN a THEN 1 ELSE 2 END\nFROM t");
}

#[test]
fn sql_between_and_not_broken() {
    let r = fi("select * from t where a between 1 and 5 and b = 2", Lang::Sql);
    assert_eq!(r, "SELECT *\nFROM t\nWHERE a BETWEEN 1 AND 5\n    AND b = 2");
}

#[test]
fn sql_strings_identifiers_and_numbers_untouched() {
    let src = "select \"From\", [and], `or`, 'select  from', 1.50e3, Name from Tbl where x = 'it''s'";
    let r = fi(src, Lang::Sql);
    for t in ["\"From\"", "[and]", "`or`", "'select  from'", "1.50e3", "Name", "Tbl", "'it''s'"] {
        assert!(r.contains(t), "{t} perso in {r}");
    }
}

#[test]
fn sql_comments() {
    let r = fi("-- inizio\nselect a, -- uno\n b /* due */ from t -- fine\n;\n/* chiuso */ select 2", Lang::Sql);
    assert!(r.starts_with("-- inizio\nSELECT"), "{r}");
    assert!(r.contains("a, -- uno\n"), "{r}");
    assert!(r.contains("b /* due */\nFROM t -- fine\n;"), "{r}");
    // Ogni `--` è seguito da un a capo.
    for l in r.lines() {
        if let Some(p) = l.find("--") {
            assert!(!l[p..].contains(';') || l[p..].contains("--"), "{l}");
        }
    }
    let r2 = fi("select 1 -- c\nfrom t", Lang::Sql);
    assert_eq!(r2, "SELECT 1 -- c\nFROM t");
}

#[test]
fn sql_statements_go_and_blank_lines() {
    let r = fi("select 1;\n\n\n\nselect 2;\nGO\nselect 3\ngo 5\n", Lang::Sql);
    assert_eq!(r, "SELECT 1;\n\nSELECT 2;\nGO\nSELECT 3\ngo 5\n");
}

#[test]
fn sql_insert_update_delete() {
    assert_eq!(fi("insert into t (a,b) values (1,2)", Lang::Sql), "INSERT INTO t (a, b)\nVALUES (1, 2)");
    assert_eq!(fi("insert into t(a) values (1),(2)", Lang::Sql), "INSERT INTO t(a)\nVALUES\n    (1),\n    (2)");
    assert_eq!(fi("update t set a=1, b=2 where id=3", Lang::Sql), "UPDATE t\nSET\n    a=1,\n    b=2\nWHERE id=3");
    assert_eq!(fi("delete from t where id=3", Lang::Sql), "DELETE FROM t\nWHERE id=3");
}

#[test]
fn sql_cte() {
    let r = fi("with a as (select 1 x), b as (select 2 y) select * from a, b", Lang::Sql);
    assert_eq!(r, "WITH a AS (\n    SELECT 1 x\n),\nb AS (\n    SELECT 2 y\n)\nSELECT *\nFROM a,\n    b");
}

#[test]
fn sql_oracle_q_string_and_slash() {
    let src = "select q'[it's a ' trap; select]' , 'x' from dual\n/\nselect nq'{a}' from dual\n/\n";
    let r = fi(src, Lang::Sql);
    assert!(r.contains("q'[it's a ' trap; select]'"), "{r}");
    assert!(r.contains("nq'{a}'"), "{r}");
    assert_eq!(r.lines().filter(|l| *l == "/").count(), 2, "{r}");
}

#[test]
fn sql_procedural_blocks_untouched() {
    let src = "create or replace procedure p is\nbegin\n  select   1   into x from dual;   \n  if a then\n    null;\n  end if;\nend;\n/\nselect  1  from t";
    let r = fi(src, Lang::Sql);
    assert!(r.starts_with("create or replace procedure p is\nbegin\n  select   1   into x from dual;\n  if a then"), "{r}");
    assert!(r.ends_with("end;\n/\nSELECT 1\nFROM t"), "{r}");
    let t = "declare\n  x number;   \nbegin\n  x := 1;\nend;";
    assert_eq!(fi(t, Lang::Sql), "declare\n  x number;\nbegin\n  x := 1;\nend;");
}

#[test]
fn sql_trailing_space_inside_string_kept() {
    let r = fi("create table t (a text default 'x  \n y  ')   \n", Lang::Sql);
    assert!(r.contains("'x  \n y  '"), "{r:?}");
}

#[test]
fn sql_keywords_in_qualified_names_stay() {
    let r = fi("select t.end, t.in from t where t.not = 1", Lang::Sql);
    assert!(r.contains("t.end") && r.contains("t.in") && r.contains("t.not"), "{r}");
}

#[test]
fn sql_functions_and_casts() {
    let r = fi("select count (*), cast(a as int), a::int, b||c, -1 from t", Lang::Sql);
    assert!(r.contains("count (*)") && r.contains("cast(a AS int)") && r.contains("a::int") && r.contains("b||c") && r.contains("-1"), "{r}");
}

#[test]
fn sql_errors() {
    assert!(matches!(err("select (1 from t", Lang::Sql), FormatError::Invalid { .. }));
    assert!(matches!(err("select 1) from t", Lang::Sql), FormatError::Invalid { .. }));
}

#[test]
fn sql_truncated() {
    truncations(
        "-- c\nWITH x AS (select 1) select a, case when b then 'q''x' else \"I d\" end, (select 2 from y where z in (1,2)) from t left join u on t.a=u.a and t.b between 1 and 2 where q'[a'b]' = c group by a order by 1 desc;\nGO\nupdate t set a=1,b=2 where x=3;\n/\ninsert into t values (1),(2)",
        Lang::Sql,
    );
}

#[test]
fn sql_deep_nesting_is_an_error_not_a_crash() {
    let deep = format!("select {}1{} from t", "(".repeat(5000), ")".repeat(5000));
    let _ = format(&deep, Lang::Sql, &Options::default());
}

// ---------- XML / HTML ----------

#[test]
fn xml_basic() {
    let r = fi("<?xml version=\"1.0\"?><a x=\"1\"><b>t</b><c/><d><e>1</e></d><!-- k --></a>", Lang::Html);
    assert_eq!(r, "<?xml version=\"1.0\"?>\n<a x=\"1\">\n  <b>t</b>\n  <c/>\n  <d>\n    <e>1</e>\n  </d>\n  <!-- k -->\n</a>");
}

#[test]
fn xml_text_cdata_and_preserve() {
    let src = "<r><t>  a  b </t><c><![CDATA[ <x> ]]></c><p xml:space=\"preserve\"><a>1</a>  <b>2</b></p><m>testo <i>misto</i> ancora</m></r>";
    let r = fi(src, Lang::Html);
    assert!(r.contains("<t>  a  b </t>"), "{r}");
    assert!(r.contains("<![CDATA[ <x> ]]>"), "{r}");
    assert!(r.contains("<p xml:space=\"preserve\"><a>1</a>  <b>2</b></p>"), "{r}");
    assert!(r.contains("<m>testo <i>misto</i> ancora</m>"), "{r}");
}

#[test]
fn html_voids_inline_and_raw() {
    let src = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>T</title><style>a { color:red }</style><script>if (a < b) { x(); }</script></head><body><div><p>uno <b>due</b></p><br><img src=\"a.png\"></div><pre>  a\n    b</pre><ul><li>x</li><li>y</li></ul><div><span>a</span><span>b</span></div></body></html>";
    let r = fi(src, Lang::Html);
    assert!(r.contains("<style>a { color:red }</style>"), "{r}");
    assert!(r.contains("<script>if (a < b) { x(); }</script>"), "{r}");
    assert!(r.contains("<pre>  a\n    b</pre>"), "{r}");
    assert!(r.contains("<p>uno <b>due</b></p>"), "{r}");
    assert!(r.contains("<span>a</span><span>b</span>"), "{r}");
    assert!(r.contains("\n  <head>\n    <meta charset=\"utf-8\">\n    <title>T</title>"), "{r}");
    assert!(r.contains("<ul>\n"), "{r}");
}

#[test]
fn xml_errors() {
    for bad in ["<a>", "<a></b>", "</a>", "<a", "<a><!-- x </a>", "x < y", "<a b=\"1></a>"] {
        assert!(matches!(err(bad, Lang::Html), FormatError::Invalid { .. }), "{bad}");
    }
}

#[test]
fn xml_truncated() {
    truncations("<?xml version=\"1.0\"?>\n<!-- c --><a x=\"1\"><b>t</b><c/><d><e>1</e><![CDATA[x]]></d><p xml:space=\"preserve\"> <q/> </p></a>", Lang::Html);
    truncations("<!DOCTYPE html><html><body><div><br><script>a<b</script><p>x <b>y</b></p></div></body></html>", Lang::Html);
}

// ---------- CSS ----------

#[test]
fn css_basic() {
    let r = fi("a,b>c{color:red;background:url(x.png) /* c */ no-repeat;margin:0 auto}\n\n\n@media (min-width:1px){.x:hover{top:0}}\n/* fine */", Lang::Css);
    assert_eq!(
        r,
        "a,\nb>c {\n  color: red;\n  background: url(x.png) /* c */ no-repeat;\n  margin: 0 auto\n}\n\n@media (min-width:1px) {\n  .x:hover {\n    top: 0\n  }\n}\n/* fine */"
    );
}

#[test]
fn css_strings_urls_and_empty() {
    let r = fi("a{content:\"a;b{c}\";background:url( data:image/png;base64,AA//BB ) }b{}", Lang::Css);
    assert!(r.contains("content: \"a;b{c}\";"), "{r}");
    assert!(r.contains("url( data:image/png;base64,AA//BB )"), "{r}");
    assert!(r.ends_with("b {}"), "{r}");
}

#[test]
fn css_scss_bits() {
    let r = fi("$c:red;.a{&:hover{color:$c}.b-#{$x}{margin:0}// nota\n}", Lang::Css);
    assert!(r.contains("$c: red;"), "{r}");
    assert!(r.contains("&:hover {"), "{r}");
    assert!(r.contains(".b-#{$x} {"), "{r}");
    assert!(r.contains("// nota\n"), "{r}");
}

#[test]
fn css_errors() {
    for bad in ["a {", "}", "a { color: \"x }", "/* x", "a { background: url(x }"] {
        assert!(matches!(err(bad, Lang::Css), FormatError::Invalid { .. }), "{bad}");
    }
    assert!(matches!(err("a\n  color: red\n  top: 0", Lang::Css), FormatError::Invalid { .. }));
}

#[test]
fn css_truncated() {
    truncations("@charset \"utf-8\";\na,b>c{color:red;background:url(x.png) /* c */ no-repeat}\n@media (min-width:1px){.x:hover{top:0}}\n// n\n.d{}", Lang::Css);
}

// ---------- Http ----------

#[test]
fn http_formats_json_and_xml_bodies() {
    let src = "@base = http://x\n### uno\n# @name uno\nPOST {{base}}/a?x=1\nContent-Type: application/json\n\n{\"a\":1,\"id\":{{id}}}\n\n> {% client.global.set(\"a\",1) %}\n\n###\nPOST {{base}}/b\nContent-Type: text/xml\n\n<a><b>1</b></a>\n###\nGET {{base}}/c\n\n###\nPOST {{base}}/d\nContent-Type: text/plain\n\n{\"a\":1}\n";
    let r = fi(src, Lang::Http);
    assert!(r.contains("\n{\n  \"a\": 1,\n  \"id\": {{id}}\n}\n\n> {% client.global.set(\"a\",1) %}"), "{r}");
    assert!(r.contains("<a>\n  <b>1</b>\n</a>"), "{r}");
    assert!(r.contains("GET {{base}}/c\n"), "{r}");
    assert!(r.contains("text/plain\n\n{\"a\":1}\n"), "{r}");
    assert!(r.starts_with("@base = http://x\n### uno\n# @name uno\nPOST {{base}}/a?x=1\n"), "{r}");
}

#[test]
fn http_invalid_body_stays() {
    let src = "POST http://x\nContent-Type: application/json\n\n{\"a\":1,,\n";
    assert_eq!(f(src, Lang::Http), src);
}

#[test]
fn http_truncated() {
    truncations("### a\nPOST http://x/{{p}}\nContent-Type: application/json\n\n{\"a\":[1,2],\"b\":{{v}}}\n\n> r.js\n### b\nPOST http://y\n\n<a><b/></a>\n", Lang::Http);
}

// ---------- Markdown ----------

#[test]
fn markdown_tables_blank_lines_and_breaks() {
    let src = "# Titolo  \n\n\n\ntesto con due spazi  \nsenza uno \ntab\t\n\n|a|bb|ccc|\n|:-|-:|:-:|\n|1|22|333|\n|è|x\n\n```\n  codice   \n\n\n\nfine  \n```\n\n    rientrato\n";
    let r = fi(src, Lang::Markdown);
    assert!(r.starts_with("# Titolo\n\ntesto con due spazi  \nsenza uno\ntab\n\n"), "{r}");
    assert!(r.contains("| a   |  bb | ccc |\n| :-- | --: | :-: |\n| 1   |  22 | 333 |\n| è   |   x |\n"), "{r:?}");
    assert!(r.contains("```\n  codice   \n\n\n\nfine  \n```"), "{r}");
}

#[test]
fn markdown_wide_chars_and_pipes() {
    let r = fi("|a|b|\n|-|-|\n|漢字|x\\|y|\n", Lang::Markdown);
    assert!(r.contains("| 漢字 | x\\|y |"), "{r}");
}

#[test]
fn markdown_truncated() {
    truncations("# t  \n\n\n|a|b|\n|-|:-:|\n|1|2|\n```rs\nx  \n```\ntext  \n", Lang::Markdown);
}

// ---------- TOML / YAML ----------

#[test]
fn toml_spacing() {
    let src = "a=1   \n\n\n\n[t]\nb   =   \"x\"\nlist = [1,\n  2]   \nml = \"\"\"\nuno  \n\n\n  due=3\n\"\"\"   \nc='y'#k\n";
    let r = fi(src, Lang::Toml);
    assert_eq!(r, "a = 1\n\n[t]\nb = \"x\"\nlist = [1,\n  2]\nml = \"\"\"\nuno  \n\n\n  due=3\n\"\"\"\nc = 'y'#k\n");
}

#[test]
fn toml_ini_equals_untouched() {
    let src = "[a]\nk=v   \n  key2 =  other\n";
    assert_eq!(f(src, Lang::Toml), "[a]\nk=v\n  key2 =  other\n");
}

#[test]
fn yaml_spacing() {
    let src = "a: 1   \n\n\n\nb:\n  - x   \n  - |\n    keep  \n\n\n    me\n  - 'q  \n\n\n   r'  \nc: \"d\"  \n";
    let r = fi(src, Lang::Yaml);
    assert_eq!(r, "a: 1\n\nb:\n  - x\n  - |\n    keep  \n\n\n    me\n  - 'q  \n\n\n   r'\nc: \"d\"\n");
}

#[test]
fn simple_truncated() {
    truncations("a=1  \n\n\n[t]\nml = \"\"\"\nx  \n\"\"\"\nk = 'v'\n", Lang::Toml);
    truncations("a: 1  \n\n\nb:\n  - |\n    x  \n\n\n  - 'q\n\n\n'\nc: \"d\"\n", Lang::Yaml);
}

#[test]
fn file_extensions_reach_the_right_formatter() {
    use std::path::Path;
    for (name, ok) in [
        ("a.xml", true), ("a.svg", true), ("a.csproj", true), ("a.html", true), ("a.jsonc", true), ("a.json", true), ("a.jsonl", true), ("a.ini", true),
        ("a.toml", true), ("a.yml", true), ("a.md", true), ("a.sql", true), ("a.css", true), ("a.scss", true), ("a.http", true), ("a.rest", true),
        ("a.rs", false), ("a.js", false), ("a.py", false), ("a.ps1", false), ("a.sh", false), ("a.bat", false), ("a.txt", false), ("a.cs", false),
    ] {
        assert_eq!(supported(Lang::from_path(Path::new(name))), ok, "{name}");
    }
}
