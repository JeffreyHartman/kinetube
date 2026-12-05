use kinetube::look::{Layout, Look, Theme};

#[test]
fn a_saved_look_reads_back_the_same() {
    let look = Look { theme: Theme::Amber, layout: Layout::Ticker };
    assert_eq!(Look::parse(&look.to_text()), look);
}

#[test]
fn a_missing_or_empty_file_gives_the_default_look() {
    assert_eq!(Look::parse(""), Look::default());
    assert_eq!(Look::default(), Look { theme: Theme::Classic, layout: Layout::Classic });
}

#[test]
fn an_unknown_name_keeps_the_default_for_that_line_only() {
    let look = Look::parse("theme = Plaid\nlayout = TopBand\n");
    assert_eq!(look, Look { theme: Theme::Classic, layout: Layout::TopBand });
}

#[test]
fn next_wraps_around() {
    assert_eq!(Theme::Classic.next(), Theme::Phosphor);
    assert_eq!(*Theme::ALL.last().unwrap(), Theme::Cyberpunk);
    assert_eq!(Theme::Cyberpunk.next(), Theme::Classic);
    assert_eq!(Layout::Ticker.next(), Layout::Classic);
}
