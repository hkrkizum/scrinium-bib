use reference_application::{
    advanced::{parse, year_range},
    identifiers::{author, number},
};

#[test]
fn pure_grammar_preserves_groups_and_quoted_terms() -> Result<(), &'static str> {
    let query = parse(r#"NOT Title:"A B" OR AUTHOR:x"#).map_err(|_| "grammar")?;
    let flat = query.flat.ok_or("flat")?;
    assert_eq!(flat.to_string(), r#"NOT title:"A B" OR author:"x""#);
    assert!(
        parse("title:x AND (title:y OR author:z)")
            .map_err(|_| "group")?
            .flat
            .is_none()
    );
    for invalid in [
        "title:x OR",
        "(title:x",
        "year:2025..2020",
        "NOT pdf:/main/",
        r#"any:"""#,
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
    assert_eq!(year_range("2021..2025"), Some((2021, 2025)));
    assert_eq!(number("https://orcid.org/0000-0123"), "00000123");
    assert_eq!(author(" Name \n Example "), "name example");
    Ok(())
}
