use super::split_value;
use crate::commands::step_words::split_steps;

fn split(line: &str) -> (Vec<String>, String) {
    let steps = split_steps(line).unwrap();
    let (aim, value) = split_value(&steps[0]).unwrap();
    (aim.iter().map(|word| word.text.clone()).collect(), value)
}

#[test]
fn an_unquoted_value_with_spaces_is_the_rest_of_the_step() {
    assert_eq!(
        split(r#"fill "Title" 401 bad gateway"#),
        (vec!["Title".to_owned()], "401 bad gateway".to_owned())
    );
    assert_eq!(
        split(r#"select "Assignee" Zofia Xu (@zxu)"#),
        (vec!["Assignee".to_owned()], "Zofia Xu (@zxu)".to_owned())
    );
}

#[test]
fn a_scoped_target_keeps_its_scope_and_a_quoted_value_stays_whole() {
    assert_eq!(
        split(r#"fill "Price" in "Hoodie-S" 62.00"#),
        (
            vec!["Price".to_owned(), "in".to_owned(), "Hoodie-S".to_owned()],
            "62.00".to_owned()
        )
    );
    assert_eq!(
        split(r#"fill e4 "Ada Lovelace""#),
        (vec!["e4".to_owned()], "Ada Lovelace".to_owned())
    );
}

#[test]
fn a_step_with_no_value_is_refused() {
    let steps = split_steps(r#"fill "Title""#).unwrap();
    assert!(split_value(&steps[0]).is_err());
}

#[test]
fn bare_words_and_scopes_without_a_value_are_never_taken_as_values() {
    let refused = |line: &str| {
        let steps = split_steps(line).unwrap();
        split_value(&steps[0]).err().map(|error| error.message)
    };
    assert_eq!(
        split("fill Email address ada@x.com"),
        (
            vec!["Email".to_owned(), "address".to_owned()],
            "ada@x.com".to_owned()
        )
    );
    assert!(refused(r#"fill "Price" in "Hoodie-S""#).is_some());
    assert!(refused(r#"fill "Qty" nth 2"#).is_some());
    assert!(refused(r#"fill "Notes" in review since Monday"#).is_some());
    assert_eq!(
        split(r#"fill "Edit" nth 2 Ada Lovelace"#),
        (
            vec!["Edit".to_owned(), "nth".to_owned(), "2".to_owned()],
            "Ada Lovelace".to_owned()
        )
    );
    assert_eq!(
        split("fill e4 Ada Lovelace"),
        (vec!["e4".to_owned()], "Ada Lovelace".to_owned())
    );
}

fn hidden(line: &str) -> String {
    let step = split_steps(line).unwrap().remove(0);
    super::with_hidden_text(step).source
}

#[test]
fn a_fill_or_type_step_echoes_its_target_and_never_its_text() {
    assert_eq!(hidden("fill Password hunter2"), "fill Password ••••••••");
    assert_eq!(
        hidden(r#"fill "Password" in "Login" hunter two"#),
        r#"fill "Password" in "Login" ••••••••"#
    );
    assert_eq!(hidden("TYPE e4 \"hunter 2\""), "TYPE e4 ••••••••");
    assert_eq!(hidden("fill hunter2"), "fill ••••••••");
}

#[test]
fn a_hidden_step_still_runs_with_its_text() {
    let step = super::with_hidden_text(split_steps("fill Password hunter2").unwrap().remove(0));
    let (aim, value) = split_value(&step).unwrap();
    assert_eq!(
        (aim[0].text.as_str(), value.as_str()),
        ("Password", "hunter2")
    );
}

#[test]
fn other_steps_keep_their_source() {
    assert_eq!(hidden(r#"click "Sign in""#), r#"click "Sign in""#);
    assert_eq!(hidden("select Plan Pro"), "select Plan Pro");
}

#[test]
fn a_refused_value_wait_echoes_no_wanted_value() {
    let step = split_steps(r#"expect "Password" is "value=hunter 2""#)
        .unwrap()
        .remove(0);
    assert_eq!(
        super::without_wanted_value(&step),
        r#"expect "Password" is value=••••••••"#
    );
}
