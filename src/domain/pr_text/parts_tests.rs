use super::super::private::{Private, StoryNames, nothing_private};
use super::*;

/// Lines of stories as teams write them, and what an agent could quote of each.
const QUOTES: [(&str, &str); 100] = [
    // A label with a sign
    (
        "AC1: Refunds arrive in two days",
        "Refunds arrive in two days",
    ),
    ("AC 1 - Refunds arrive soon", "Refunds arrive soon"),
    ("AC-1. Refunds arrive soon", "Refunds arrive soon"),
    ("AC1:Refunds arrive soon", "Refunds arrive soon"),
    ("AC #1 \u{2013} Refunds arrive soon", "Refunds arrive soon"),
    ("AC1 \u{2014} Refunds arrive soon", "Refunds arrive soon"),
    ("AC.1.2) Refunds arrive soon", "Refunds arrive soon"),
    ("(AC1) PIN is ok", "PIN is ok"),
    ("[Must] Visa works", "Visa works"),
    ("Must: visa works", "visa works"),
    ("Must have | Visa works", "Visa works"),
    ("Criterion 1: Refunds arrive soon", "Refunds arrive soon"),
    ("Acceptance criterion no 1: It is ok", "It is ok"),
    ("AK 3: Geld kommt an", "Geld kommt an"),
    ("Kriterium 3) Geld kommt an", "Geld kommt an"),
    (
        "Crit\u{e8}re 1 : le client re\u{e7}oit son argent",
        "le client re\u{e7}oit son argent",
    ),
    (
        "Criterio 2: el turista recibe dinero",
        "el turista recibe dinero",
    ),
    (
        "\u{41a}\u{440}\u{438}\u{442}\u{435}\u{440}\u{438}\u{439} 1: \u{434}\u{435}\u{43d}\u{44c}\u{433}\u{438} \u{43f}\u{440}\u{438}\u{445}\u{43e}\u{434}\u{44f}\u{442}",
        "\u{434}\u{435}\u{43d}\u{44c}\u{433}\u{438} \u{43f}\u{440}\u{438}\u{445}\u{43e}\u{434}\u{44f}\u{442}",
    ),
    ("P1: Must: Visa works", "Visa works"),
    ("Backend: Refund vouchers", "Refund vouchers"),
    ("Shop / Pay by card", "Pay by card"),
    ("Shop > Checkout: Pay by card", "Pay by card"),
    ("\u{2705} visa works", "visa works"),
    ("Done \u{2705} visa works", "visa works"),
    ("TODO => visa works", "visa works"),
    ("Step 1 \u{2192} visa works", "visa works"),
    ("AC1\nvisa works", "visa works"),
    ("AC1\tvisa works", "visa works"),
    // Numbers
    ("1/ visa works", "visa works"),
    ("1\u{fe0f}\u{20e3} visa works", "visa works"),
    ("\u{2460} visa works", "visa works"),
    ("1 visa works", "visa works"),
    ("1.Visa works", "Visa works"),
    ("1.2.3 Visa works", "Visa works"),
    ("1a) visa works", "visa works"),
    ("II. Visa works", "Visa works"),
    ("\u{a7} 3 Visa works", "Visa works"),
    ("2026-12-26: Visa works", "Visa works"),
    // A label without a sign
    ("AC1 Refunds arrive soon", "Refunds arrive soon"),
    ("AC 1 visa works", "visa works"),
    ("MUST visa works", "visa works"),
    ("PAY-7 visa works", "visa works"),
    ("**AC1** Refunds arrive soon", "Refunds arrive soon"),
    ("_Must_ refunds arrive soon", "refunds arrive soon"),
    ("Criterion refunds arrive soon", "refunds arrive soon"),
    ("Kriterium Geld kommt schnell", "Geld kommt schnell"),
    (
        "Acceptance criterion 1 refunds arrive soon",
        "refunds arrive soon",
    ),
    // Steps of scenarios
    ("Then Contoso gets a refund", "Contoso gets a refund"),
    ("And then Contoso gets a refund", "Contoso gets a refund"),
    ("Then visa works", "visa works"),
    (
        "When paid by card, then Contoso gets a refund",
        "Contoso gets a refund",
    ),
    (
        "Given a shop, when it pays back, Contoso hears it",
        "Contoso hears it",
    ),
    (
        "Given a card When it expires Then Contoso hears it",
        "Contoso hears it",
    ),
    (
        "If the old card has expired then Contoso hears it",
        "Contoso hears it",
    ),
    (
        "Wenn die alte Karte abgelaufen ist dann zahlt Contoso nichts",
        "zahlt Contoso nichts",
    ),
    ("Dann bekommt Contoso Geld", "bekommt Contoso Geld"),
    (
        "Angenommen eine Karte ist abgelaufen",
        "eine Karte ist abgelaufen",
    ),
    (
        "Alors le client re\u{e7}oit son argent",
        "le client re\u{e7}oit son argent",
    ),
    (
        "Entonces el turista recibe dinero",
        "el turista recibe dinero",
    ),
    ("Allora il turista riceve soldi", "il turista riceve soldi"),
    ("Dan krijgt Contoso geld terug", "krijgt Contoso geld terug"),
    ("Wtedy klient dostaje zwrot", "klient dostaje zwrot"),
    ("Scenario: Contoso pays back", "Contoso pays back"),
    ("Scenario Outline: Contoso pays back", "Contoso pays back"),
    // User stories
    ("As a shop, I can pay by card", "I can pay by card"),
    ("As a shop, I can pay by card", "pay by card"),
    ("The user can pay by card", "pay by card"),
    // A note behind it
    ("Refunds arrive soon (must)", "Refunds arrive soon"),
    ("Visa works [AC1]", "Visa works"),
    ("Visa works - must", "Visa works"),
    ("Refunds arrive soon, see PAY-7", "Refunds arrive soon"),
    ("AC1 | Refunds arrive soon | high", "Refunds arrive soon"),
    ("AC1: Refunds arrive soon (must)", "Refunds arrive soon"),
    ("Refunds: arrive soon. Fees are gone.", "Fees are gone"),
    // Anything else
    (
        "[ ] FE: Dropdown lists countries",
        "Dropdown lists countries",
    ),
    ("(optional) Export as CSV", "Export as CSV"),
    ("Edge case #3: empty cart warns", "empty cart warns"),
    (
        "given an expired coupon when I pay then a warning appears",
        "a warning appears",
    ),
    (
        "As an admin I want to ban users so that spam stops",
        "ban users",
    ),
    (
        "As an admin I want to ban users so that spam stops",
        "spam stops",
    ),
    ("The system must lock accounts", "lock accounts"),
    ("Ensure that coupons expire", "coupons expire"),
    (
        "Codes expire at midnight and mails go out",
        "Codes expire at midnight",
    ),
    ("Codes expire at midnight and mails go out", "mails go out"),
    ("[Contoso][Shop] Coupon codes", "Coupon codes"),
    ("@smoke codes expire", "codes expire"),
    ("R7 = codes expire", "codes expire"),
    ("R7… codes expire", "codes expire"),
    ("Codes expire #high", "Codes expire"),
    ("Codes expire PAY-7", "Codes expire"),
    ("Criterion 1 visa works", "visa works"),
    (
        "**If the card is old** refunds arrive soon",
        "refunds arrive soon",
    ),
    ("Show Contoso refunds", "Contoso refunds"),
    ("ac1 visa works", "visa works"),
    ("1st codes expire", "codes expire"),
    ("カートが空です", "カートが空です"),
    ("Codes expire // high", "Codes expire"),
    ("条件1: カートが空です", "カートが空です"),
    // Written for a reader
    (
        "\"AC1\": \u{201c}Refunds arrive soon\u{201d}",
        "Refunds arrive soon",
    ),
    ("* **Must:** `visa` works", "visa works"),
];

fn beside<T>(line: &str, look: impl FnOnce(&Private<'_>) -> T) -> T {
    let texts = [line.to_string()];
    let story = StoryNames {
        titles: &[],
        texts: &texts,
        site: None,
    };
    look(&Private {
        story: Some(story),
        ..nothing_private()
    })
}

#[test]
fn a_criterion_is_found_without_its_label() {
    let mut told = Vec::new();
    for (line, quote) in QUOTES {
        let text = format!("Now {quote}.");
        let out = beside(line, |private| private.taken_out(&text));
        let is_title = beside(line, |private| private.is_title_of_story(quote));
        let hidden = quote.replacen(' ', "** **", 1);
        let is_seen = beside(line, |private| private.count_in(&hidden) > 0);
        if out.contains(quote) || !is_title || !is_seen {
            told.push(format!("{line:?}: {out:?} {is_title} {is_seen}"));
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n"));
}

/// Otherwise, usual words would be missing in what an agent says.
#[test]
fn a_part_that_says_nothing_about_the_story_stays() {
    for (line, words) in [
        ("404 is shown", "is shown"),
        ("100% is shown", "is shown"),
        ("10:30 is shown", "is shown"),
        ("Then it works", "it works"),
        ("Contoso sees the total in the list", "in the list"),
        ("Refunds arrive in two days", "in two days"),
        ("Add unit tests", "unit tests"),
        ("Show error message", "error message"),
        ("If paid, it is shown", "it is shown"),
        ("The page pay.it is shown", "it is shown"),
        (
            "src/pay/form.rs: Refunds arrive",
            "the file src/pay/form.rs",
        ),
    ] {
        let text = format!("Now {words}.");
        let out = beside(line, |private| private.taken_out(&text));
        assert_eq!(out, text, "{line}");
    }
}

/// A dull title does no harm, so a title can say less by chance.
#[test]
fn a_title_with_two_words_of_the_story_is_one_of_the_story() {
    for (line, title) in [
        ("Verify coupons expire", "Coupons expire"),
        ("High codes expire", "fix: codes expire"),
        ("Show error message", "Add an error message"),
        (
            "\u{422}\u{43e}\u{433}\u{434}\u{430} \u{43a}\u{43e}\u{440}\u{437}\u{438}\u{43d}\u{430} \u{43f}\u{443}\u{441}\u{442}\u{430}",
            "\u{43a}\u{43e}\u{440}\u{437}\u{438}\u{43d}\u{430} \u{43f}\u{443}\u{441}\u{442}\u{430}",
        ),
    ] {
        assert!(
            beside(line, |private| private.is_title_of_story(title)),
            "{line}"
        );
        let text = format!("Now {title}.");
        assert_eq!(beside(line, |private| private.taken_out(&text)), text);
    }
    for (line, title) in [
        ("404 is shown", "Say which card is shown"),
        ("Verify it works", "It works"),
    ] {
        assert!(
            !beside(line, |private| private.is_title_of_story(title)),
            "{line}"
        );
    }
}

#[test]
fn a_text_without_words_has_no_parts() {
    for text in ["", " ", "?!", "Visa", "- : -", "AC1:", "Use <run> }"] {
        assert_eq!(parts(text, Which::ForTitles), Vec::<&str>::new(), "{text}");
    }
}
