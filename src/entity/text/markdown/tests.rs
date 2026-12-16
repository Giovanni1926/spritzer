use super::*;

fn blocks_of(src: &str) -> Vec<Block> {
    parse(src).into_iter().map(|n| n.block).collect()
}

fn para_text(b: &Block) -> String {
    match b {
        Block::Paragraph(t) => plain(t),
        other => panic!("atteso paragrafo, trovato {other:?}"),
    }
}

#[test]
fn headings_and_paragraphs() {
    let b = blocks_of("# Titolo\n\nRiga uno\nriga due\n\n### Sotto ###\n#nontitolo");
    assert_eq!(b.len(), 4);
    assert!(matches!(&b[0], Block::Heading { level: 1, content, anchor } if plain(content) == "Titolo" && anchor == "titolo"));
    assert_eq!(para_text(&b[1]), "Riga uno riga due");
    assert!(matches!(&b[2], Block::Heading { level: 3, content, .. } if plain(content) == "Sotto"));
    assert_eq!(para_text(&b[3]), "#nontitolo");
}

#[test]
fn setext_headings_and_anchors() {
    let b = blocks_of("Grande\n===\n\nMedio\n---\n\n## Medio\n## Perché, sì!");
    assert!(matches!(&b[0], Block::Heading { level: 1, content, .. } if plain(content) == "Grande"));
    assert!(matches!(&b[1], Block::Heading { level: 2, anchor, .. } if anchor == "medio"));
    assert!(matches!(&b[2], Block::Heading { anchor, .. } if anchor == "medio-1"), "ancora duplicata");
    assert!(matches!(&b[3], Block::Heading { anchor, .. } if anchor == "perché-sì"));
}

#[test]
fn source_lines_are_tracked() {
    let n = parse("# A\n\npar\nancora\n\n- x\n- y\n\n```\nc\n```\n| a |\n|---|\n| 1 |");
    let lines: Vec<usize> = n.iter().map(|n| n.line).collect();
    assert_eq!(lines, vec![0, 2, 5, 8, 11]);
    let Block::List { items, .. } = &n[2].block else { panic!() };
    assert_eq!(items[1].line, 6);
    let Block::Table(t) = &n[4].block else { panic!() };
    assert_eq!(t.row_lines, vec![13]);
}

fn items(b: &Block) -> (&Option<u32>, &[Item]) {
    match b {
        Block::List { start, items } => (start, items),
        other => panic!("atteso elenco, trovato {other:?}"),
    }
}

#[test]
fn nested_and_numbered_lists() {
    let b = blocks_of("- uno\n- due\n  continua\n  - annidato\n    1. profondo\n\n3. terzo\n4) quarto");
    assert_eq!(b.len(), 2);
    let (start, list) = items(&b[0]);
    assert_eq!(*start, None);
    assert_eq!(list.len(), 2);
    assert_eq!(para_text(&list[0].body[0].block), "uno");
    assert_eq!(para_text(&list[1].body[0].block), "due continua");
    let (_, sub) = items(&list[1].body[1].block);
    assert_eq!(para_text(&sub[0].body[0].block), "annidato");
    let (s2, deep) = items(&sub[0].body[1].block);
    assert_eq!(*s2, Some(1));
    assert_eq!(para_text(&deep[0].body[0].block), "profondo");
    let (s3, num) = items(&b[1]);
    assert_eq!(*s3, Some(3));
    assert_eq!(num.len(), 2);
}

#[test]
fn sloppy_nested_list_and_loose_items() {
    let b = blocks_of("1. primo\n  - sotto\n\n2. secondo\n\n   altro paragrafo\n");
    assert_eq!(b.len(), 1);
    let (_, list) = items(&b[0]);
    assert_eq!(list.len(), 2);
    assert!(matches!(list[0].body[1].block, Block::List { .. }));
    assert_eq!(list[1].body.len(), 2, "paragrafo rientrato dopo una riga vuota resta nell'elemento");
}

#[test]
fn task_lists() {
    let b = blocks_of("- [ ] da fare\n- [x] fatto\n- [X] anche\n- normale [ ]");
    let (_, list) = items(&b[0]);
    let tasks: Vec<Option<bool>> = list.iter().map(|i| i.task).collect();
    assert_eq!(tasks, vec![Some(false), Some(true), Some(true), None]);
    assert_eq!(para_text(&list[0].body[0].block), "da fare");
}

#[test]
fn code_blocks_quotes_rules() {
    let b = blocks_of("```rust\nfn main() {\n    *x*\n}\n```\n> citato\n> ancora\n\n---\n***\n\n    rientrato\n    codice");
    assert_eq!(b[0], Block::Code { lang: "rust".into(), text: "fn main() {\n    *x*\n}".into() });
    let Block::Quote(q) = &b[1] else { panic!("{:?}", b[1]) };
    assert_eq!(para_text(&q[0].block), "citato ancora");
    assert_eq!(b[2], Block::Rule);
    assert_eq!(b[3], Block::Rule);
    assert_eq!(b[4], Block::Code { lang: String::new(), text: "rientrato\ncodice".into() });
}

#[test]
fn longer_fences_and_unterminated() {
    let b = blocks_of("````md\n```\ndentro\n```\n````");
    assert_eq!(b, vec![Block::Code { lang: "md".into(), text: "```\ndentro\n```".into() }]);
    assert_eq!(blocks_of("```\nabc\n"), vec![Block::Code { lang: String::new(), text: "abc".into() }]);
}

#[test]
fn nested_quotes_with_lists_and_code() {
    let b = blocks_of("> titolo\n>\n> - a\n> - b\n>\n> > dentro\n> ```\n> x\n> ```");
    let Block::Quote(q) = &b[0] else { panic!() };
    assert_eq!(para_text(&q[0].block), "titolo");
    assert!(matches!(q[1].block, Block::List { .. }));
    assert!(matches!(q[2].block, Block::Quote(_)));
}

#[test]
fn github_alerts() {
    let b = blocks_of("> [!NOTE]\n> Da sapere.\n\n> [!warning]\n> Attento\n> **molto**\n\n> [!NUOVO]\n> no");
    assert!(matches!(&b[0], Block::Alert { kind: AlertKind::Note, body } if para_text(&body[0].block) == "Da sapere."));
    assert!(matches!(&b[1], Block::Alert { kind: AlertKind::Warning, body } if para_text(&body[0].block) == "Attento molto"));
    assert!(matches!(&b[2], Block::Quote(_)), "tipo sconosciuto = citazione");
    for (k, kind) in [("TIP", AlertKind::Tip), ("IMPORTANT", AlertKind::Important), ("CAUTION", AlertKind::Caution)] {
        assert!(matches!(&blocks_of(&format!("> [!{k}]\n> x"))[0], Block::Alert { kind: kk, .. } if *kk == kind));
    }
}

#[test]
fn tables_with_alignment() {
    let b = blocks_of("| Nome | Valore | Note |\n|:-----|:------:|-----:|\n| a | `x|y` | **b** |\n| c \\| d | 2 |\n\ndopo");
    let Block::Table(t) = &b[0] else { panic!("{:?}", b[0]) };
    assert_eq!(t.align, vec![Align::Left, Align::Center, Align::Right]);
    assert_eq!(t.head.iter().map(|c| plain(c)).collect::<Vec<_>>(), vec!["Nome", "Valore", "Note"]);
    assert_eq!(t.rows.len(), 2);
    assert_eq!(plain(&t.rows[0][1]), "x|y", "| dentro il codice non separa");
    assert!(t.rows[0][2][0].bold);
    assert_eq!(plain(&t.rows[1][0]), "c | d");
    assert_eq!(plain(&t.rows[1][2]), "", "celle mancanti aggiunte vuote");
    assert_eq!(para_text(&b[1]), "dopo");
}

#[test]
fn table_without_outer_pipes_and_non_tables() {
    let b = blocks_of("a | b\n--|--\n1 | 2");
    let Block::Table(t) = &b[0] else { panic!("{:?}", b[0]) };
    assert_eq!(t.align, vec![Align::None, Align::None]);
    assert_eq!(t.rows.len(), 1);
    // Numero di colonne diverso: non è una tabella.
    assert!(matches!(blocks_of("| a | b |\n|---|\n")[0], Block::Paragraph(_)));
}

#[test]
fn footnotes_are_numbered_and_collected() {
    let b = blocks_of("Testo[^uno] e altro[^due].\n\n[^due]: Seconda.\n[^uno]: Prima\n    continua.\n\nFine.");
    assert_eq!(b.len(), 3, "{b:?}");
    let Block::Paragraph(p) = &b[0] else { panic!() };
    let refs: Vec<(&str, Option<&str>)> = p.iter().filter(|i| i.link.is_some()).map(|i| (i.text.as_str(), i.link.as_deref())).collect();
    assert_eq!(refs, vec![("[2]", Some("^uno")), ("[1]", Some("^due"))], "numeri nell'ordine delle definizioni");
    assert_eq!(para_text(&b[1]), "Fine.");
    let Block::Footnotes(notes) = &b[2] else { panic!() };
    assert_eq!(notes.len(), 2);
    assert_eq!((notes[0].number, notes[0].label.as_str()), (1, "due"));
    assert_eq!(para_text(&notes[1].body[0].block), "Prima continua.");
}

#[test]
fn details_summary() {
    let b = blocks_of("<details>\n<summary>Apri <b>qui</b></summary>\n\nCorpo **forte**.\n\n- a\n</details>\n\n<details open><summary>Due</summary>X</details>");
    let Block::Details { summary, open, body } = &b[0] else { panic!("{:?}", b[0]) };
    assert_eq!(plain(summary), "Apri qui");
    assert!(summary.iter().any(|i| i.bold && i.text == "qui"));
    assert!(!open);
    assert_eq!(para_text(&body[0].block), "Corpo forte.");
    assert!(matches!(body[1].block, Block::List { .. }));
    assert!(matches!(&b[1], Block::Details { open: true, body, .. } if para_text(&body[0].block) == "X"));
}

#[test]
fn reference_links() {
    let b = blocks_of("Vedi [la guida][g], [g][] e [g].\n\n[g]: https://esempio.it \"Titolo\"");
    assert_eq!(b.len(), 1);
    let Block::Paragraph(p) = &b[0] else { panic!() };
    let links: Vec<&str> = p.iter().filter_map(|i| i.link.as_deref()).collect();
    assert_eq!(links, vec!["https://esempio.it"; 3]);
    assert_eq!(plain(p), "Vedi la guida, g e g.");
}

#[test]
fn inline_styles() {
    let v = inline("a **b** *c* `d*e` [f](http://x) _g_ snake_case_name ~~h~~");
    let find = |t: &str| v.iter().find(|i| i.text == t).cloned().unwrap_or_else(|| panic!("{t} in {v:?}"));
    assert!(find("b").bold);
    assert!(find("c").italic);
    let d = find("d*e");
    assert!(d.code && !d.italic);
    assert_eq!(find("f").link.as_deref(), Some("http://x"));
    assert!(find("g").italic);
    assert!(find("h").strike);
    assert_eq!(plain(&v), "a b c d*e f g snake_case_name h");
}

#[test]
fn inline_nested_and_unmatched() {
    let v = inline("***tutto*** e 2 * 3 e **aperto");
    assert!(v.iter().any(|i| i.text == "tutto" && i.bold && i.italic));
    assert_eq!(plain(&v), "tutto e 2 * 3 e **aperto");
    let v = inline("\\*letterale\\* ![alt](img.png)");
    assert_eq!(plain(&v), "*letterale* alt");
    assert_eq!(v.last().unwrap().link.as_deref(), Some("img.png"));
}

#[test]
fn inline_html_entities_autolinks_and_breaks() {
    let v = inline("<b>forte</b> <kbd>Ctrl</kbd>+<kbd>C</kbd> &amp; &copy; <https://a.it> www.b.com. riga  \nnuova<br>ancora\\\nfine");
    assert!(v.iter().any(|i| i.text == "forte" && i.bold));
    assert!(v.iter().any(|i| i.text == "Ctrl" && i.code));
    assert_eq!(v.iter().find(|i| i.text == "https://a.it").and_then(|i| i.link.as_deref()), Some("https://a.it"));
    assert_eq!(v.iter().find(|i| i.text == "www.b.com").and_then(|i| i.link.as_deref()), Some("https://www.b.com"));
    assert_eq!(plain(&v), "forte Ctrl+C & © https://a.it www.b.com. riga\nnuova\nancora\nfine");
    // Tag sconosciuti e confronti restano testo.
    assert_eq!(plain(&inline("a < b e Vec<T>")), "a < b e Vec<T>");
}

#[test]
fn internal_links_keep_anchor() {
    let v = inline("[vai](#sezione-due)");
    assert_eq!(v[0].link.as_deref(), Some("#sezione-due"));
}

fn images(b: &Block) -> (&[Img], bool) {
    match b {
        Block::Images { items, center } => (items, *center),
        other => panic!("atteso Images, trovato {other:?}"),
    }
}

#[test]
fn badge_row_with_linked_images() {
    let b = blocks_of("[![CI](https://github.com/o/r/actions/workflows/ci.yml/badge.svg)](https://github.com/o/r/actions) [![crates](https://img.shields.io/crates/v/x.svg)](https://crates.io/crates/x)\n![licenza](https://img.shields.io/badge/l-MIT-blue.svg)");
    assert_eq!(b.len(), 1);
    let (items, center) = images(&b[0]);
    assert!(!center);
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].alt, "CI");
    assert_eq!(items[0].src, "https://github.com/o/r/actions/workflows/ci.yml/badge.svg");
    assert_eq!(items[0].link.as_deref(), Some("https://github.com/o/r/actions"));
    assert_eq!(items[1].link.as_deref(), Some("https://crates.io/crates/x"));
    assert_eq!(items[2].link, None);
}

#[test]
fn single_image_with_title_and_spaces() {
    let b = blocks_of("![logo](img/a.png \"Titolo\")\n\n![due](<img/con spazi.png>)");
    assert_eq!(b.len(), 2);
    let (items, _) = images(&b[0]);
    assert_eq!(items, &[Img { src: "img/a.png".into(), alt: "logo".into(), ..Img::default() }]);
    assert_eq!(images(&b[1]).0[0].src, "img/con spazi.png");
}

#[test]
fn html_centered_image() {
    let b = blocks_of("<p align=\"center\">\n  <img src=\"docs/a.svg\" width=\"680\" alt=\"Diagramma\">\n</p>\n\nDopo");
    assert_eq!(b.len(), 2);
    let (items, center) = images(&b[0]);
    assert!(center);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].src, "docs/a.svg");
    assert_eq!(items[0].alt, "Diagramma");
    assert_eq!(items[0].width, Some(680.0));
    assert_eq!(items[0].height, None);
    assert_eq!(para_text(&b[1]), "Dopo");
}

#[test]
fn html_linked_image_attributes() {
    let b = blocks_of("<a href='https://x.io/?a=1&amp;b=2'><IMG SRC=pic.png Width=\"120px\" height=50% alt='a &quot;b&quot;'></a>");
    let (items, center) = images(&b[0]);
    assert!(!center);
    assert_eq!(items[0].src, "pic.png");
    assert_eq!(items[0].alt, "a \"b\"");
    assert_eq!(items[0].width, Some(120.0));
    assert_eq!(items[0].height, None);
    assert_eq!(items[0].link.as_deref(), Some("https://x.io/?a=1&b=2"));
}

#[test]
fn paragraph_mixing_text_and_image_stays_paragraph() {
    let b = blocks_of("Ecco ![alt](a.png) nel testo");
    assert_eq!(b.len(), 1);
    assert_eq!(para_text(&b[0]), "Ecco alt nel testo");
}

#[test]
fn html_without_images_keeps_text_only() {
    let b = blocks_of("<div>\n<p align=\"center\">\n</p>\n<br>\n</div>\n\n<p>Ciao <b>mondo</b> &amp; co</p>");
    assert_eq!(b.len(), 1);
    assert_eq!(para_text(&b[0]), "Ciao mondo & co");
}

#[test]
fn mermaid_fence_stays_code() {
    let b = blocks_of("```mermaid\ngraph TD\n  A[<img src=\"x\">] --> B\n```");
    assert_eq!(b, vec![Block::Code { lang: "mermaid".into(), text: "graph TD\n  A[<img src=\"x\">] --> B".into() }]);
}
