//! Test delle schede: che cosa si legge, quando si può rispondere e con che cosa.

use super::*;
use crate::boundary::ui::chat::popup::{Popup, Row};
use crate::entity::chat::{Attachment, ChatEvent, Choice, FileDiff, SlashCommand, PlanRequest, Question, QuestionRequest, UserMessage};
use std::time::Duration;

const WIDTH: f32 = 700.0;

struct Test {
    r: Renderer,
    cards: Cards,
    conv: Conversation,
    start: Instant,
    /// Altezza data alla scheda; `None` = quella che chiede.
    room: Option<f32>,
}

impl Test {
    fn new(events: Vec<ChatEvent>) -> Self {
        let mut conv = Conversation::default();
        conv.send(UserMessage::text("vai"), 0);
        for e in events {
            conv.apply(e, 1);
        }
        Self { r: Renderer::new(96.0, "Consolas", 11.0).unwrap(), cards: Cards::default(), conv, start: Instant::now(), room: None }
    }

    fn at(&self, ms: u64) -> Instant {
        self.start + Duration::from_millis(ms)
    }

    fn see(&mut self, ms: u64, typing: bool) {
        let (full, _) = self.cards.layout(&self.r, WIDTH, 1.0, &self.conv);
        let now = self.at(ms);
        self.cards.place(Rect::new(10.0, 50.0, WIDTH, self.room.unwrap_or(full)), typing, false, now);
    }

    fn key(&mut self, c: char, ms: u64) -> Taken {
        let now = self.at(ms);
        self.cards.digit(c).map_or(Taken::No, |act| self.cards.press(act, By::Key, &self.conv, now))
    }

    fn press(&mut self, act: Act, by: By, ms: u64) -> Taken {
        let now = self.at(ms);
        self.cards.press(act, by, &self.conv, now)
    }

    fn say(&mut self, words: &str, ms: u64) -> Taken {
        let now = self.at(ms);
        self.cards.say(words, &self.conv, now)
    }

    /// Tutto ciò che si legge nella scheda, titolo e pulsanti esclusi.
    fn text(&self) -> String {
        self.cards.body.blocks.iter().flat_map(|(_, b)| &b.doc.pieces).map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    fn counts(&self) -> String {
        self.cards.counts(&self.conv)
    }

    fn acts(&self) -> Vec<Act> {
        self.cards.buttons.iter().map(|b| b.act).collect()
    }
}

fn request(id: &str, what: PermissionKind) -> ChatEvent {
    ChatEvent::Permission { request: PermissionRequest { id: id.into(), what, cwd: Some("C:\\prova".into()), ..Default::default() } }
}

fn command(id: &str, command: &str) -> ChatEvent {
    request(id, PermissionKind::Command { command: command.into() })
}

fn questions(multi: &[bool]) -> ChatEvent {
    let choice = |l: &str| Choice { label: l.into(), ..Default::default() };
    let q = |m: &bool| Question { text: "Quale?".into(), options: vec![choice("Uno"), choice("Due")], multi: *m, ..Default::default() };
    ChatEvent::Question { request: QuestionRequest { id: "q".into(), questions: multi.iter().map(q).collect() } }
}

fn plan_event(text: &str) -> ChatEvent {
    ChatEvent::Plan { request: PlanRequest { id: "p".into(), text: text.into() } }
}

fn decided(id: &str, reply: Reply, always: Option<Rule>) -> Taken {
    Taken::Decided(Decision { id: id.into(), reply, always })
}

#[test]
fn no_answer_is_taken_in_the_first_half_second() {
    let mut t = Test::new(vec![command("a", "npm test")]);
    t.see(0, false);
    for act in [Act::Allow, Act::Always, Act::AllowAll, Act::Deny] {
        assert_eq!(t.press(act, By::Key, 499), Taken::No, "{act:?}");
        assert_eq!(t.press(act, By::Mouse, 499), Taken::No, "{act:?}");
    }
    assert_eq!(t.say("no", 499), Taken::No);
    assert_eq!(t.key('1', 500), decided("a", Reply::Allow, None));
}

#[test]
fn the_next_card_waits_again() {
    let mut t = Test::new(vec![command("a", "npm test"), command("b", "rm x")]);
    t.see(0, false);
    assert!(matches!(t.key('1', 600), Taken::Decided(_)));
    t.conv.answer("a", Reply::Allow, None, 2);
    // La vista mostra ancora quella di prima: non risponde alla nuova al suo posto.
    assert_eq!(t.key('1', 601), Taken::No);
    t.see(602, false);
    assert_eq!((t.key('1', 1101), t.press(Act::Deny, By::Key, 1101)), (Taken::No, Taken::No));
    assert_eq!(t.key('1', 1102), decided("b", Reply::Allow, None));
}

#[test]
fn a_request_that_changes_under_the_same_name_waits_again() {
    let mut t = Test::new(vec![command("a", "npm test")]);
    t.see(0, false);
    let mut other = Test::new(vec![command("a", "rm -r x")]);
    std::mem::swap(&mut t.conv, &mut other.conv);
    assert_eq!(t.key('1', 900), Taken::No, "si leggeva un altro comando");
}

#[test]
fn keys_work_only_with_an_empty_field() {
    let mut t = Test::new(vec![command("a", "npm test")]);
    t.see(0, true);
    assert_eq!(t.key('1', 900), Taken::No);
    assert!(matches!(t.press(Act::Allow, By::Mouse, 900), Taken::Decided(_)), "il mouse sì");
    t.see(1000, false);
    assert_eq!(t.key('1', 1400), Taken::No, "campo appena svuotato");
    assert!(matches!(t.key('1', 1500), Taken::Decided(_)));
}

#[test]
fn a_card_that_was_out_of_sight_waits_again() {
    let mut t = Test::new(vec![command("a", "npm test")]);
    t.see(0, false);
    t.cards.rearm();
    assert_eq!(t.key('1', 5000), Taken::No);
    t.see(5000, false);
    assert_eq!(t.key('1', 5400), Taken::No);
    assert!(matches!(t.key('1', 5500), Taken::Decided(_)));
}

#[test]
fn without_room_nothing_can_be_answered() {
    let mut t = Test::new(vec![command("a", "npm test")]);
    t.room = Some(0.0);
    t.see(0, false);
    assert!(!t.cards.is_visible());
    assert_eq!((t.key('1', 9000), t.press(Act::Deny, By::Mouse, 9000), t.say("x", 9000)), (Taken::No, Taken::No, Taken::No));
    assert_eq!(height(100.0, (300.0, 150.0)), 0.0);
    assert_eq!(height(160.0, (300.0, 150.0)), 150.0);
    assert_eq!(height(1000.0, (300.0, 150.0)), 300.0);
    assert_eq!(height(310.0, (300.0, 150.0)), 300.0, "intera, se ci sta");
    assert_eq!(height(1000.0, (3000.0, 150.0)), 750.0);
}

#[test]
fn always_says_what_it_covers() {
    let mut t = Test::new(vec![command("a", "npm test -- cart")]);
    t.see(0, false);
    assert_eq!(t.acts(), [Act::Allow, Act::Always, Act::AllowAll, Act::Deny]);
    assert_eq!(t.cards.buttons[1].label, fill("Consenti sempre «{}»", &["npm test"]));
    let Taken::Decided(d) = t.key('2', 600) else { panic!() };
    let rule = d.always.unwrap();
    assert_eq!(rule.label(), "npm test");
    let text = t.text();
    assert!(text.contains("npm test -- cart") && text.contains(&scope_for(&rule, false)) && text.contains("C:\\prova"), "{text}");
    assert_eq!(t.cards.tip(Act::Always), Some(scope_for(&rule, false)));
    assert_eq!(t.cards.tip(Act::Allow), None);
    assert!(t.cards.tip(Act::AllowAll).is_some_and(|tip| tip.contains("domande e piani")));
}

#[test]
fn allow_all_has_key_3_click_and_fits_the_card() {
    let mut t = Test::new(vec![command("a", "npm test -- cart")]);
    t.see(0, false);
    assert_eq!(t.acts(), [Act::Allow, Act::Always, Act::AllowAll, Act::Deny]);
    let all = t.cards.buttons.iter().find(|b| b.act == Act::AllowAll).unwrap();
    assert_eq!((all.label.as_str(), all.key), (tr("Consenti tutto"), "3"));
    assert_eq!(t.cards.tip(Act::AllowAll), Some(tr("«Consenti tutto» vale per tutte le richieste di permesso di questa conversazione, finché resta aperta; domande e piani restano da rispondere").to_string()));
    let want = decided("a", Reply::AllowAll, None);
    assert_eq!(t.key('3', 600), want);
    assert_eq!(t.press(Act::AllowAll, By::Mouse, 600), want);

    // Il tasto 3 c'è anche quando «Consenti sempre» non è proposto.
    let mut t = Test::new(vec![command("b", "npm test && calc")]);
    t.see(0, false);
    assert_eq!(t.acts(), [Act::Allow, Act::AllowAll, Act::Deny]);
    assert_eq!(t.key('3', 600), decided("b", Reply::AllowAll, None));

    // In un pane stretto i quattro pulsanti vanno a capo restando dentro la scheda.
    let mut t = Test::new(vec![command("a", "npm test -- cart")]);
    let (full, _) = t.cards.layout(&t.r, 240.0, 1.0, &t.conv);
    assert!(t.cards.buttons_h > BUTTON_H, "andati a capo");
    for b in &t.cards.buttons {
        assert!(b.at.x >= 0.0 && b.at.x + b.at.w <= 240.0 + 0.01, "{:?}", b.at);
        assert!(b.at.y + b.at.h <= t.cards.buttons_h + 0.01, "{:?}", b.at);
    }
    assert!(full > 0.0);
}

#[test]
fn chained_commands_have_no_always() {
    for c in ["npm test && calc", "npm test; calc", "npm test | calc", "npm test\ncalc", "npm test $(calc)", "npm test > x", "npm test %x%"] {
        let mut t = Test::new(vec![command("a", c)]);
        t.see(0, false);
        assert_eq!(t.acts(), [Act::Allow, Act::AllowAll, Act::Deny], "{c}");
        assert_eq!(t.key('2', 900), Taken::No, "{c}");
        assert_eq!(t.press(Act::Always, By::Mouse, 900), Taken::No, "{c}");
        assert!(matches!(t.key('3', 901), Taken::Decided(d) if d.reply == Reply::AllowAll), "{c}");
    }
}

#[test]
fn hidden_characters_are_shown() {
    let mut t = Test::new(vec![command("a", "npm test\u{202e} \u{1b}[2Kx\u{200b}")]);
    t.see(0, false);
    let text = t.text();
    assert!(text.contains("npm test⟨U+202E⟩ ⟨U+001B⟩[2Kx⟨U+200B⟩"), "{text}");

    let diff = FileDiff::from_texts("", "let a = 1;\u{2066}\n");
    let change = FileChange { path: "a\u{202e}.rs".into(), diff, ..Default::default() };
    let mut t = Test::new(vec![request("b", PermissionKind::Edit { changes: vec![change], files: Vec::new() })]);
    t.see(0, false);
    let text = t.text();
    assert!(text.contains("a⟨U+202E⟩.rs") && text.contains("let a = 1;⟨U+2066⟩"), "{text}");
}

#[test]
fn a_long_change_is_shown_whole() {
    let new: String = (1..=1500).map(|i| format!("riga {i}\n")).collect();
    let change = FileChange { path: "a.rs".into(), diff: FileDiff::from_texts("", &new), ..Default::default() };
    let mut t = Test::new(vec![request("a", PermissionKind::Edit { changes: vec![change.clone()], files: Vec::new() })]);
    t.see(0, false);
    assert!(t.text().contains("riga 1500"));
    assert!(!file_card::is_cut(&change));
    assert!(t.cards.body.blocks.iter().all(|(_, b)| b.hots.is_empty()), "niente da aprire o chiudere");
    let longer = FileChange { diff: FileDiff::from_texts("", &"x".repeat(6000)), ..change };
    assert!(file_card::is_cut(&longer));
}

#[test]
fn files_without_a_diff_are_listed() {
    let files = vec![crate::entity::chat::FileRef { path: "src/x.rs".into(), ..Default::default() }];
    let mut t = Test::new(vec![request("a", PermissionKind::Edit { changes: Vec::new(), files })]);
    t.see(0, false);
    assert!(t.text().contains("src/x.rs") && t.text().contains(tr("L'agente non ha detto che cosa cambia in questi file")));
}

#[test]
fn long_text_scrolls_and_the_buttons_stay() {
    let long = (0..200).map(|i| format!("riga{i}")).collect::<Vec<_>>().join("\n");
    let mut t = Test::new(vec![command("a", &long)]);
    t.room = Some(300.0);
    t.see(0, false);
    let last = t.cards.button_rect(t.cards.buttons.last().unwrap());
    assert!(last.y + last.h <= t.cards.area.y + t.cards.area.h && t.cards.view.y + t.cards.view.h <= last.y);
    assert!(t.cards.scroll_by(40.0) && t.cards.scroll_page(false));
    assert!(t.cards.scroll > 40.0);
    t.cards.scroll_by(1e9);
    assert_eq!(t.cards.scroll, t.cards.max_scroll());
    let mut short = Test::new(vec![command("a", "ls")]);
    short.see(0, false);
    assert!(!short.cards.scroll_by(40.0), "ci sta tutto");
}

#[test]
fn clicks_find_buttons_and_options() {
    let mut t = Test::new(vec![questions(&[false])]);
    t.see(0, false);
    let r = t.cards.option_rect(t.cards.body.options[1]);
    assert_eq!(t.cards.act_at(r.x + 5.0, r.y + 5.0), Some((Act::Pick(1), r)));
    let deny = t.cards.button_rect(&t.cards.buttons[0]);
    assert_eq!(t.cards.act_at(deny.x + 5.0, deny.y + 5.0), Some((Act::Deny, deny)));
    assert_eq!(t.cards.act_at(t.cards.area.x + 1.0, t.cards.area.y + 1.0), None);
}

#[test]
fn single_questions_are_answered_by_a_digit() {
    let mut t = Test::new(vec![questions(&[false, false])]);
    t.see(0, false);
    assert_eq!(t.counts(), fill("Domanda {} di {}", &["1", "2"]));
    assert_eq!((t.key('3', 600), t.key('0', 600)), (Taken::No, Taken::No), "non ci sono");
    assert_eq!(t.key('2', 600), Taken::Kept);
    assert_eq!(t.key('1', 601), Taken::No, "la domanda dopo aspetta");
    t.see(610, false);
    assert_eq!(t.key('1', 1000), Taken::No);
    let pick = |l: &str| Answer { choices: vec![l.into()], text: None };
    assert_eq!(t.key('1', 1200), decided("q", Reply::Answers { answers: vec![pick("Due"), pick("Uno")] }, None));
}

#[test]
fn multiple_choices_are_confirmed() {
    let mut t = Test::new(vec![questions(&[true])]);
    t.see(0, false);
    assert_eq!(t.press(Act::Next, By::Key, 600), Taken::No, "senza risposta");
    assert_eq!((t.key('1', 600), t.key('2', 610)), (Taken::Kept, Taken::Kept));
    t.see(620, false);
    let choices = vec!["Uno".to_string(), "Due".into()];
    assert_eq!(t.press(Act::Next, By::Key, 630), decided("q", Reply::Answers { answers: vec![Answer { choices, text: None }] }, None));
}

#[test]
fn own_words_answer_a_question_and_deny_the_rest() {
    let mut t = Test::new(vec![questions(&[false])]);
    t.see(0, true);
    assert_eq!(t.say("  ", 600), Taken::No);
    let words = Answer { choices: Vec::new(), text: Some("Tre".into()) };
    assert_eq!(t.say(" Tre ", 600), decided("q", Reply::Answers { answers: vec![words] }, None));

    for (e, id) in [(command("a", "rm x"), "a"), (plan_event("Un piano"), "p")] {
        let mut t = Test::new(vec![e]);
        t.see(0, true);
        assert_eq!(t.say(" fai altro ", 600), decided(id, Reply::Deny { message: Some("fai altro".into()) }, None));
    }
}

#[test]
fn a_plan_is_approved_in_two_ways() {
    let mut t = Test::new(vec![plan_event("# Titolo\n\n1. primo\n2. secondo")]);
    t.see(0, false);
    assert_eq!(t.acts(), [Act::ApproveEdits, Act::ApproveAsking, Act::Deny]);
    assert_eq!(t.key('1', 600), decided("p", Reply::Approve { mode: PermissionMode::AcceptEdits }, None));
    assert_eq!(t.key('2', 600), decided("p", Reply::Approve { mode: PermissionMode::Ask }, None));
    assert_eq!(t.press(Act::Deny, By::Key, 600), decided("p", Reply::Deny { message: None }, None));
    assert_eq!(t.press(Act::Allow, By::Mouse, 600), Taken::No, "non è un permesso");
    assert_eq!(t.press(Act::AllowAll, By::Mouse, 600), Taken::No, "non è un permesso");
}

#[test]
fn a_plan_hides_nothing() {
    for plain in [
        "# Titolo\n\nTesto **forte** e `codice`.\n\n- uno\n- due\n\n1. a\n2. b",
        "- [ ] fare\n- [x] fatto\n\n```rust\nlet a = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |",
        "> citazione\n\nfra apici: `Vec<u8>`",
    ] {
        assert!(whole_markdown(plain).is_some(), "{plain}");
    }
    for hiding in [
        "Testo\n\n<!-- rm -r x -->\n\nvisibile",
        "Testo <span title=\"rm\">x</span>",
        "Testo\n\n[x]: https://example.com \"rm -r x\"",
        "Testo\n\n<details><summary>s</summary>rm x</details>",
        "![alt](https://example.com/x.png)",
    ] {
        assert!(whole_markdown(hiding).is_none(), "{hiding}");
        let mut t = Test::new(vec![plan_event(hiding)]);
        t.see(0, false);
        assert!(t.text().contains(hiding), "si legge com'è scritto: {}", t.text());
    }
    // In mezzo al testo un commento si legge com'è scritto.
    let mut t = Test::new(vec![plan_event("Testo <!-- rm -r x --> visibile")]);
    t.see(0, false);
    assert!(t.text().contains("rm -r x"), "{}", t.text());
    let mut t = Test::new(vec![plan_event("Vedi [qui](https://example.com/a)")]);
    t.see(0, false);
    assert!(t.text().contains("https://example.com/a"), "{}", t.text());
}

#[test]
fn titles_and_counts() {
    let t = Test::new(vec![command("a", "ls"), command("b", "ls"), plan_event("x")]);
    let titles: Vec<String> = t.conv.pending().iter().map(|p| title(p, "Claude")).collect();
    assert_eq!(titles[0], fill("{} vuole eseguire un comando", &["Claude"]));
    assert_eq!(titles[2], fill("{} propone un piano", &["Claude"]));
    assert_eq!(t.counts(), fill("Richiesta 1 di {}", &["3"]));
    assert_eq!(Test::new(vec![command("a", "ls")]).counts(), "");
}

#[test]
fn a_delegate_request_says_who_asks_and_keeps_always_for_its_delegation() {
    let event = ChatEvent::Permission {
        request: PermissionRequest {
            id: "delegate-d1-p1".into(),
            what: PermissionKind::Command { command: "npm test".into() },
            cwd: Some("C:\\prova".into()),
            asker: Some("documentatore (GitHub Copilot)".into()),
            delegate: Some("d1".into()),
            ..Default::default()
        },
    };
    let mut t = Test::new(vec![event]);
    t.see(0, false);
    assert!(t.cards.delegated);
    let shown = t.cards.shown.clone().unwrap();
    assert_eq!(title(&shown, "Claude"), fill("{} vuole eseguire un comando", &["documentatore (GitHub Copilot)"]));
    let scope_text = scope_for(&Rule::for_request(match &shown {
        Pending::Permission(r) => r,
        _ => panic!(),
    }).unwrap(), true);
    assert!(scope_text.contains("per questo delegato fino alla fine della delega"), "{scope_text}");
    assert!(t.text().contains(&scope_text), "{}", t.text());
    let _ = t.key('2', 600);
}

#[test]
fn the_card_goes_away_with_its_request() {
    let mut t = Test::new(vec![command("a", "npm test")]);
    t.see(0, false);
    t.conv.answer("a", Reply::Allow, None, 2);
    t.see(600, false);
    assert!(!t.cards.is_visible() && t.cards.shown.is_none() && t.cards.buttons.is_empty());
}

// ---------- la scheda insieme a campo, menu e ricerca ----------

/// Vista intera con una richiesta aperta, disposta adesso.
struct Whole {
    r: Renderer,
    view: View,
    conv: Conversation,
}

impl Whole {
    fn new(e: ChatEvent) -> Self {
        let t = Test::new(vec![e]);
        let mut w = Self { r: t.r, view: View::default(), conv: t.conv };
        w.layout();
        w
    }

    fn layout(&mut self) {
        self.view.layout(&self.r, Rect::new(0.0, 0.0, 740.0, 700.0), &self.conv, None);
    }

    /// Adesso più `ms`: la disposizione usa l'orologio vero.
    fn key(&mut self, act: Act, ms: u64) -> Taken {
        self.view.card_key(act, &self.conv, Instant::now() + Duration::from_millis(ms))
    }

    fn say(&mut self, ms: u64) -> Taken {
        self.view.card_say(&self.conv, Instant::now() + Duration::from_millis(ms))
    }

    fn attach(&mut self) {
        self.view.composer.attached.add(Attachment { path: "C:\\non-esiste\\a.png".into(), mime: "image/png".into() });
    }
}

const ALL: [Act; 4] = [Act::Allow, Act::Always, Act::AllowAll, Act::Deny];

#[test]
fn attachments_alone_keep_the_keys_away_from_the_card() {
    let mut w = Whole::new(command("a", "npm test"));
    assert!(matches!(w.key(Act::Allow, 1000), Taken::Decided(_)));
    w.attach();
    for act in ALL {
        assert_eq!(w.key(act, 1000), Taken::No, "{act:?}, prima ancora del disegno");
    }
    w.layout();
    assert_eq!(w.key(Act::Allow, 1000), Taken::No);
    assert_eq!(w.say(1000), Taken::No, "solo immagini: non è una risposta");
    assert_eq!(w.view.composer.attached.len(), 1);
}

#[test]
fn an_answer_in_words_leaves_the_attachments_in_the_field() {
    for (e, id) in [(command("a", "npm test"), "a"), (questions(&[false]), "q")] {
        let mut w = Whole::new(e);
        w.attach();
        w.view.composer.insert("così");
        w.layout();
        assert!(matches!(w.say(1000), Taken::Decided(d) if d.id == id));
        assert!(!w.view.composer.has_text());
        assert_eq!(w.view.composer.attached.len(), 1);
    }
}

#[test]
fn words_refused_by_the_card_stay_in_the_field() {
    let mut w = Whole::new(command("a", "npm test"));
    w.view.composer.insert("così");
    w.layout();
    assert_eq!(w.say(0), Taken::No, "primo mezzo secondo");
    assert_eq!(w.view.composer.text(), "così");
}

#[test]
fn the_field_menu_comes_before_the_card() {
    let mut w = Whole::new(command("a", "npm test"));
    let row = Row { name: "a.rs".into(), detail: String::new(), tag: "", insert: "@a.rs ".into() };
    w.view.menu.show(Popup::new(vec![row], "", 1));
    for act in ALL {
        assert_eq!(w.key(act, 5000), Taken::No, "{act:?}");
    }
    w.view.composer.insert("@a");
    assert_eq!(w.say(5000), Taken::No);
    w.layout();
    w.view.menu.popup = None;
    w.view.composer.set_text("");
    assert_eq!(w.key(Act::Allow, 5000), Taken::No, "chiuso, ma non ancora ridisegnato");
    w.layout();
    assert_eq!(w.key(Act::Allow, 300), Taken::No, "riparte il mezzo secondo");
    assert!(matches!(w.key(Act::Allow, 1000), Taken::Decided(_)));
}

#[test]
fn the_terminal_notice_takes_esc() {
    let mut w = Whole::new(command("a", "npm test"));
    w.view.menu.notice = Some("login".into());
    assert_eq!(w.key(Act::Deny, 5000), Taken::No);
    w.view.menu.dismissed = true;
    w.layout();
    assert!(matches!(w.key(Act::Deny, 1000), Taken::Decided(_)));
}

#[test]
fn dropdowns_and_search_come_before_the_card() {
    let mut w = Whole::new(command("a", "npm test"));
    w.view.covered = true;
    for act in ALL {
        assert_eq!(w.key(act, 5000), Taken::No, "{act:?}");
    }
    w.view.composer.insert("no");
    assert_eq!(w.say(5000), Taken::No);
    w.view.composer.set_text("");
    w.layout();
    assert!(w.view.cards.typing, "i tasti non si mostrano sui pulsanti");
    w.view.covered = false;
    w.layout();
    assert_eq!(w.key(Act::Allow, 300), Taken::No);
    assert!(matches!(w.key(Act::Allow, 1000), Taken::Decided(_)));
}

#[test]
fn agent_commands_are_not_answers() {
    let mut w = Whole::new(command("a", "npm test"));
    let commands = vec![SlashCommand { name: "review".into(), ..Default::default() }];
    w.conv.apply(ChatEvent::Commands { commands }, 2);
    w.view.composer.insert("/review src");
    w.layout();
    assert_eq!(w.say(1000), Taken::No, "va in coda");
    w.view.composer.set_text("/altro no");
    w.layout();
    assert!(matches!(w.say(1000), Taken::Decided(_)));
}

/// Un testo messo nel campo da un'azione dell'app non risponde, e il tasto dopo neanche.
#[test]
fn pasted_text_answers_nothing_by_itself() {
    let mut w = Whole::new(command("a", "npm test"));
    w.view.composer.set_text("1");
    w.view.cards.hold();
    assert_eq!(w.key(Act::Allow, 5000), Taken::No);
    assert_eq!(w.say(5000), Taken::No, "Invio subito dopo");
    assert_eq!((w.conv.pending().len(), w.view.composer.text().as_str()), (1, "1"));
}

#[test]
fn in_a_low_pane_everything_else_gives_way_to_the_card() {
    use crate::entity::chat::{Todo, TodoStatus};
    let mut w = Whole::new(command("a", "npm test"));
    let items = (0..6).map(|i| Todo { text: format!("voce {i}"), status: TodoStatus::Pending }).collect();
    w.conv.apply(ChatEvent::Todos { items }, 2);
    for i in 0..4 {
        w.conv.send(UserMessage::text(format!("coda {i}")), 3);
    }
    w.layout();
    w.view.toggle_todos(&w.conv);
    let (full, min) = w.view.cards.layout(&w.r, 700.0, 1.0, &w.conv);
    let mut seen = (false, false);
    for h in (60..700).step_by(5) {
        w.view.layout(&w.r, Rect::new(0.0, 0.0, 740.0, h as f32), &w.conv, None);
        let p = w.view.parts();
        let above = p.composer.y;
        if p.card.h == 0.0 {
            seen.0 = true;
            assert!(above < min, "{h}: ci sarebbe stata");
            assert_eq!(w.key(Act::Allow, 5000), Taken::No, "{h}");
        } else {
            assert!(p.card.h >= full || above < full, "{h}: {p:?}");
            if p.todos.h + p.queue.h > 0.0 {
                seen.1 = true;
                assert!(p.card.h >= full, "{h}: cede prima il resto");
            }
        }
        let bands = [p.log, p.todos, p.status, p.queue, p.card, p.composer];
        assert!(bands.windows(2).all(|b| (b[0].y + b[0].h - b[1].y).abs() < 0.01), "{h}: {p:?}");
    }
    assert_eq!(seen, (true, true));
}
